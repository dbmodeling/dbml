//! Gramática do SDP reconstruído (D14): SDPs reais de Chrome, Firefox e Safari passam pelo
//! formato compacto e o resultado precisa ser aceito pelo `str0m` (offer e answer).

use std::time::Instant;

use collab::compact_sdp::{CompactSdp, SdpKind};
use str0m::change::{SdpAnswer, SdpOffer};

use crate::rtc_util::build_rtc_config;

const CHROME_OFFER: &str = include_str!("../../../collab/fixtures/browser-sdp/chrome-offer.sdp");
const CHROME_ANSWER: &str = include_str!("../../../collab/fixtures/browser-sdp/chrome-answer.sdp");
const FIREFOX_OFFER: &str = include_str!("../../../collab/fixtures/browser-sdp/firefox-offer.sdp");
const FIREFOX_ANSWER: &str =
    include_str!("../../../collab/fixtures/browser-sdp/firefox-answer.sdp");
const SAFARI_OFFER: &str = include_str!("../../../collab/fixtures/browser-sdp/safari-offer.sdp");
const SAFARI_ANSWER: &str = include_str!("../../../collab/fixtures/browser-sdp/safari-answer.sdp");

fn crlf(raw: &str) -> String {
    raw.replace("\r\n", "\n").replace('\n', "\r\n")
}

fn assert_template_grammar(sdp: &str, kind: SdpKind) {
    assert!(sdp.ends_with("\r\n"), "SDP termina em CRLF");
    assert!(!sdp.replace("\r\n", "").contains('\n'), "nenhum LF solto");
    assert!(sdp.contains("m=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\n"));
    assert!(sdp.contains("c=IN IP4 0.0.0.0\r\n"));
    assert!(sdp.contains("a=sctp-port:5000\r\n"));
    assert!(sdp.contains("a=end-of-candidates\r\n"));
    assert!(sdp.contains("a=group:BUNDLE 0\r\n") && sdp.contains("a=mid:0\r\n"));
    match kind {
        SdpKind::Offer => assert!(sdp.contains("a=setup:actpass\r\n")),
        SdpKind::Answer => {
            assert!(!sdp.contains("actpass"));
            assert!(sdp.contains("a=setup:active\r\n") || sdp.contains("a=setup:passive\r\n"));
        }
    }
    assert!(!sdp.contains(".local"), "candidatos mDNS nunca entram");
}

#[test]
fn rebuilt_browser_offers_are_accepted_by_str0m() {
    for (name, raw) in [
        ("chrome", CHROME_OFFER),
        ("firefox", FIREFOX_OFFER),
        ("safari", SAFARI_OFFER),
    ] {
        let compact = CompactSdp::from_sdp(&crlf(raw)).unwrap_or_else(|e| panic!("{name}: {e}"));
        let rebuilt = compact.to_sdp(SdpKind::Offer).expect("offer");
        assert_template_grammar(&rebuilt, SdpKind::Offer);

        let offer = SdpOffer::from_sdp_string(&rebuilt)
            .unwrap_or_else(|e| panic!("{name}: str0m recusou o offer reconstruído: {e}"));
        // Um `Rtc` completo também aceita o offer e produz uma answer coerente.
        let mut rtc = build_rtc_config().build(Instant::now());
        let answer = rtc
            .sdp_api()
            .accept_offer(offer)
            .unwrap_or_else(|e| panic!("{name}: accept_offer falhou: {e}"));
        let answer_compact =
            CompactSdp::from_sdp(&answer.to_sdp_string()).expect("answer compacta");
        assert_ne!(
            answer_compact.setup,
            collab::compact_sdp::CompactSetup::Actpass
        );
    }
}

#[test]
fn rebuilt_browser_answers_are_accepted_by_str0m() {
    for (name, raw) in [
        ("chrome", CHROME_ANSWER),
        ("firefox", FIREFOX_ANSWER),
        ("safari", SAFARI_ANSWER),
    ] {
        let compact = CompactSdp::from_sdp(&crlf(raw)).unwrap_or_else(|e| panic!("{name}: {e}"));
        let rebuilt = compact.to_sdp(SdpKind::Answer).expect("answer");
        assert_template_grammar(&rebuilt, SdpKind::Answer);
        SdpAnswer::from_sdp_string(&rebuilt)
            .unwrap_or_else(|e| panic!("{name}: str0m recusou a answer reconstruída: {e}"));
    }
}

#[test]
fn browser_candidates_survive_the_compact_roundtrip_without_mdns_or_tcp() {
    let chrome = CompactSdp::from_sdp(&crlf(CHROME_OFFER)).expect("chrome");
    assert_eq!(chrome.candidates.len(), 2, "só os srflx UDP (IPv4 e IPv6)");
    let rebuilt = chrome.to_sdp(SdpKind::Offer).expect("rebuilt");
    assert_eq!(rebuilt.matches("a=candidate:").count(), 2);
    assert!(rebuilt.contains("typ srflx raddr 0.0.0.0 rport 0"));
    assert!(rebuilt.contains("typ srflx raddr :: rport 0"));

    let firefox = CompactSdp::from_sdp(&crlf(FIREFOX_OFFER)).expect("firefox");
    assert_eq!(firefox.ice_ufrag, "3c9a41e7");
    assert_eq!(firefox.candidates.len(), 2, "TCP descartado");
}
