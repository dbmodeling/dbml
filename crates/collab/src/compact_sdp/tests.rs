use proptest::prelude::*;

use super::*;
use crate::constants::{DIRECT_ANSWER_PREFIX, MAX_COMPACT_CANDIDATES, MAX_COMPACT_SDP_B64_CHARS};
use crate::crypto::{NonceGenerator, RoomKey};
use crate::signal::HostIdentity;

const ROOM: &str = "room_compact_01";

const CHROME_OFFER: &str = include_str!("../../fixtures/browser-sdp/chrome-offer.sdp");
const FIREFOX_OFFER: &str = include_str!("../../fixtures/browser-sdp/firefox-offer.sdp");
const SAFARI_OFFER: &str = include_str!("../../fixtures/browser-sdp/safari-offer.sdp");
const CHROME_ANSWER: &str = include_str!("../../fixtures/browser-sdp/chrome-answer.sdp");
const FIREFOX_ANSWER: &str = include_str!("../../fixtures/browser-sdp/firefox-answer.sdp");
const SAFARI_ANSWER: &str = include_str!("../../fixtures/browser-sdp/safari-answer.sdp");

fn crlf(sdp: &str) -> String {
    sdp.replace("\r\n", "\n").replace('\n', "\r\n")
}

fn key() -> RoomKey {
    RoomKey::from_bytes([7u8; 32])
}

fn nonces() -> NonceGenerator {
    NonceGenerator::new().expect("nonces")
}

fn cand(kind: CandidateKind, ip: IpAddr, port: u16, priority: u32) -> CompactCandidate {
    CompactCandidate {
        kind,
        ip: ip.into(),
        port,
        priority,
    }
}

/// Offer no formato do `str0m` (ufrag de 16 caracteres, `mid` aleatório) com 6 candidatos:
/// 3 host IPv4, 1 srflx IPv4, 1 host IPv6 e 1 srflx IPv6.
fn realistic_offer() -> CompactSdp {
    CompactSdp {
        version: COMPACT_SDP_VERSION,
        ice_ufrag: "5suy8X00bGOjhUkd".into(),
        ice_pwd: "ioSo72OJ3m5ptTY0uH3mE1".into(),
        mid: "Lgn".into(),
        fingerprint: [0xAB; 32],
        setup: CompactSetup::Actpass,
        candidates: vec![
            cand(
                CandidateKind::Host,
                "192.168.1.20".parse().unwrap(),
                40001,
                2_130_706_431,
            ),
            cand(
                CandidateKind::Host,
                "10.8.0.4".parse().unwrap(),
                40001,
                2_130_706_175,
            ),
            cand(
                CandidateKind::Host,
                "172.17.0.1".parse().unwrap(),
                40001,
                2_130_705_919,
            ),
            cand(
                CandidateKind::Srflx,
                "203.0.113.5".parse().unwrap(),
                51234,
                1_686_109_951,
            ),
            cand(
                CandidateKind::Host,
                "2001:db8::20".parse().unwrap(),
                40001,
                2_130_706_687,
            ),
            cand(
                CandidateKind::Srflx,
                "2001:db8:85a3::8a2e:370:7334".parse().unwrap(),
                51234,
                1_686_110_207,
            ),
        ],
    }
}

#[test]
fn postcard_roundtrip_and_rejects_trailing_bytes() {
    let offer = realistic_offer();
    let bytes = offer.to_postcard().expect("encode");
    assert_eq!(CompactSdp::from_postcard(&bytes).expect("decode"), offer);

    let mut with_tail = bytes;
    with_tail.push(0);
    assert!(CompactSdp::from_postcard(&with_tail).is_err());
}

#[test]
fn offer_with_six_candidates_fits_qr_budget() {
    let offer = realistic_offer();
    assert_eq!(offer.candidates.len(), MAX_COMPACT_CANDIDATES);
    let direct = DirectOffer::seal(
        &offer,
        &HostIdentity::generate().expect("id"),
        ROOM,
        &key(),
        &nonces(),
    )
    .expect("seal");
    assert!(
        direct.sealed_b64.len() <= MAX_COMPACT_SDP_B64_CHARS,
        "offer cifrado com {} caracteres excede {MAX_COMPACT_SDP_B64_CHARS}",
        direct.sealed_b64.len()
    );
    let plain = offer.to_postcard().expect("encode").len();
    assert_eq!(direct.sealed_b64.len(), sealed_b64_len(plain));
}

#[test]
fn trim_candidates_drops_lowest_priority_until_budget_fits() {
    let mut offer = realistic_offer();
    offer.candidates = (0..MAX_COMPACT_CANDIDATES)
        .map(|i| {
            let octet = u8::try_from(i).expect("octet");
            cand(
                CandidateKind::Host,
                IpAddr::V6(Ipv6Addr::new(
                    0x2001,
                    0xdb8,
                    0,
                    0,
                    0,
                    0,
                    0,
                    u16::from(octet),
                )),
                40000,
                2_000_000_000 - u32::from(octet),
            )
        })
        .collect();
    let before = offer.candidates.len();
    offer.trim_candidates_to_budget(0);
    assert!(
        offer.candidates.len() < before,
        "seis IPv6 estouram o orçamento"
    );
    let plain = offer.to_postcard().expect("encode").len();
    assert!(sealed_b64_len(plain) <= MAX_COMPACT_SDP_B64_CHARS);
    assert_eq!(
        offer.candidates[0].priority, 2_000_000_000,
        "mantém os melhores"
    );
}

#[test]
fn reconstructed_sdp_uses_crlf_template_and_matching_setup() {
    let offer = realistic_offer();
    let sdp = offer.to_sdp(SdpKind::Offer).expect("offer sdp");
    assert!(sdp.ends_with("\r\n"));
    assert!(!sdp.replace("\r\n", "").contains('\n'), "só CRLF");
    for needle in [
        "v=0\r\n",
        "a=group:BUNDLE Lgn\r\n",
        "m=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\n",
        "c=IN IP4 0.0.0.0\r\n",
        "a=setup:actpass\r\n",
        "a=mid:Lgn\r\n",
        "a=sctp-port:5000\r\n",
        "a=max-message-size:262144\r\n",
        "a=end-of-candidates\r\n",
        "typ srflx raddr 0.0.0.0 rport 0\r\n",
        "typ srflx raddr :: rport 0\r\n",
    ] {
        assert!(sdp.contains(needle), "faltou {needle:?} em {sdp}");
    }
    assert_eq!(sdp.matches("a=candidate:").count(), 6);
    assert_eq!(CompactSdp::from_sdp(&sdp).expect("reparse"), {
        let mut sorted = offer.clone();
        sorted
            .candidates
            .sort_by_key(|c| std::cmp::Reverse(c.priority));
        sorted
    });

    let mut answer = offer;
    answer.setup = CompactSetup::Passive;
    assert!(answer.to_sdp(SdpKind::Offer).is_err());
    assert!(
        answer
            .to_sdp(SdpKind::Answer)
            .expect("answer")
            .contains("a=setup:passive\r\n")
    );
    answer.setup = CompactSetup::Actpass;
    assert!(answer.to_sdp(SdpKind::Answer).is_err());
}

#[test]
fn parses_browser_sdps_discarding_mdns_tcp_and_unknown_candidates() {
    let chrome = CompactSdp::from_sdp(&crlf(CHROME_OFFER)).expect("chrome");
    assert_eq!(chrome.mid, "0");
    assert_eq!(chrome.ice_ufrag, "Xf7b");
    assert_eq!(chrome.setup, CompactSetup::Actpass);
    assert_eq!(chrome.candidates.len(), 2, "mDNS e TCP descartados");
    assert!(
        chrome
            .candidates
            .iter()
            .all(|c| c.kind == CandidateKind::Srflx)
    );

    let firefox = CompactSdp::from_sdp(&crlf(FIREFOX_OFFER)).expect("firefox");
    assert_eq!(firefox.ice_ufrag, "3c9a41e7");
    assert_eq!(firefox.candidates.len(), 2, "TCP descartado");

    let safari = CompactSdp::from_sdp(&crlf(SAFARI_OFFER)).expect("safari");
    assert_eq!(safari.candidates.len(), 2, "mDNS descartado");

    for answer in [CHROME_ANSWER, FIREFOX_ANSWER, SAFARI_ANSWER] {
        let parsed = CompactSdp::from_sdp(&crlf(answer)).expect("answer");
        parsed.to_sdp(SdpKind::Answer).expect("rebuild answer");
        assert!(parsed.to_sdp(SdpKind::Offer).is_err());
    }
}

#[test]
fn from_sdp_rejects_unsupported_profiles() {
    let audio = crlf(CHROME_OFFER).replace(
        "m=application 9 UDP/DTLS/SCTP webrtc-datachannel",
        "m=audio 9 UDP/TLS/RTP/SAVPF 111",
    );
    assert!(CompactSdp::from_sdp(&audio).is_err());
    let sha1 = crlf(CHROME_OFFER).replace("sha-256", "sha-1");
    assert!(CompactSdp::from_sdp(&sha1).is_err());
    let no_pwd = crlf(CHROME_OFFER).replace("a=ice-pwd", "a=x-pwd");
    assert!(CompactSdp::from_sdp(&no_pwd).is_err());
    let two_media = format!(
        "{}m=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\n",
        crlf(CHROME_OFFER)
    );
    assert!(CompactSdp::from_sdp(&two_media).is_err());
    assert!(CompactSdp::from_sdp("").is_err());
}

#[test]
fn from_sdp_keeps_best_six_candidates_when_more_are_gathered() {
    let mut sdp = crlf(CHROME_OFFER);
    for i in 0..8u32 {
        let _ = write!(
            sdp,
            "a=candidate:{i} 1 udp {} 198.51.100.{} 5000{i} typ host\r\n",
            1_000 + i,
            i + 1
        );
    }
    let compact = CompactSdp::from_sdp(&sdp).expect("many");
    assert_eq!(compact.candidates.len(), MAX_COMPACT_CANDIDATES);
    let priorities: Vec<u32> = compact.candidates.iter().map(|c| c.priority).collect();
    let mut sorted = priorities.clone();
    sorted.sort_by_key(|p| std::cmp::Reverse(*p));
    assert_eq!(priorities, sorted);
}

#[test]
fn direct_offer_roundtrip_verifies_signature_before_returning() {
    let identity = HostIdentity::generate().expect("id");
    let offer = realistic_offer();
    let direct = DirectOffer::seal(&offer, &identity, ROOM, &key(), &nonces()).expect("seal");

    let (upgrade_id, opened) = DirectOffer::open_verified(
        &direct.sealed_b64,
        &direct.sig_b64,
        ROOM,
        &key(),
        &identity.public_key(),
    )
    .expect("open");
    assert_eq!(upgrade_id, direct.upgrade_id);
    assert_eq!(opened, offer);

    // Assinatura de outro Host, sala errada, chave errada e blob adulterado são recusados.
    let other = HostIdentity::generate().expect("other");
    assert!(
        DirectOffer::open_verified(
            &direct.sealed_b64,
            &direct.sig_b64,
            ROOM,
            &key(),
            &other.public_key()
        )
        .is_err()
    );
    assert!(
        DirectOffer::open_verified(
            &direct.sealed_b64,
            &direct.sig_b64,
            "outra-sala",
            &key(),
            &identity.public_key()
        )
        .is_err()
    );
    assert!(
        DirectOffer::open_verified(
            &direct.sealed_b64,
            &direct.sig_b64,
            ROOM,
            &RoomKey::from_bytes([9; 32]),
            &identity.public_key()
        )
        .is_err()
    );
    let mut tampered: Vec<char> = direct.sealed_b64.chars().collect();
    let mid = tampered.len() / 2;
    tampered[mid] = if tampered[mid] == 'A' { 'B' } else { 'A' };
    let tampered: String = tampered.into_iter().collect();
    assert!(
        DirectOffer::open_verified(
            &tampered,
            &direct.sig_b64,
            ROOM,
            &key(),
            &identity.public_key()
        )
        .is_err()
    );
}

#[test]
fn direct_offer_signed_by_room_member_without_host_key_is_rejected() {
    // Quem conhece só `k` consegue cifrar, mas não assinar como Host.
    let host = HostIdentity::generate().expect("host");
    let impostor = HostIdentity::generate().expect("impostor");
    let forged =
        DirectOffer::seal(&realistic_offer(), &impostor, ROOM, &key(), &nonces()).expect("seal");
    assert!(
        DirectOffer::open_verified(
            &forged.sealed_b64,
            &forged.sig_b64,
            ROOM,
            &key(),
            &host.public_key()
        )
        .is_err()
    );
}

#[test]
fn direct_answer_code_roundtrip_and_prefix_required() {
    let mut sdp = realistic_offer();
    sdp.setup = CompactSetup::Passive;
    let answer = DirectAnswer {
        upgrade_id: derive_direct_upgrade_id(b"convite"),
        sdp,
    };
    let code = answer.seal_code(ROOM, &key(), &nonces()).expect("seal");
    assert!(code.starts_with(DIRECT_ANSWER_PREFIX));
    let opened = DirectAnswer::open_code(&format!("  {code}\n"), ROOM, &key()).expect("open");
    assert_eq!(opened, answer);

    assert!(DirectAnswer::open_code(&code[DIRECT_ANSWER_PREFIX.len()..], ROOM, &key()).is_err());
    assert!(DirectAnswer::open_code(&code, "outra", &key()).is_err());

    let mut as_offer = answer.clone();
    as_offer.sdp.setup = CompactSetup::Actpass;
    assert!(as_offer.seal_code(ROOM, &key(), &nonces()).is_err());
}

#[test]
fn oversized_sealed_payload_is_rejected_without_decoding() {
    let huge = "A".repeat(MAX_COMPACT_SDP_HARD_B64_CHARS + 1);
    assert!(open_bytes(&huge, ROOM, &key()).is_err());
}

fn arb_candidate() -> impl Strategy<Value = CompactCandidate> {
    (
        prop_oneof![
            Just(CandidateKind::Host),
            Just(CandidateKind::Srflx),
            Just(CandidateKind::Prflx)
        ],
        prop_oneof![
            any::<[u8; 4]>().prop_map(CompactIp::V4),
            any::<[u8; 16]>().prop_map(CompactIp::V6)
        ],
        1u16..=u16::MAX,
        any::<u32>(),
    )
        .prop_map(|(kind, ip, port, priority)| CompactCandidate {
            kind,
            ip,
            port,
            priority,
        })
}

fn arb_compact() -> impl Strategy<Value = CompactSdp> {
    (
        "[A-Za-z0-9+/]{4,32}",
        "[A-Za-z0-9+/]{22,40}",
        "[A-Za-z0-9]{1,8}",
        any::<[u8; 32]>(),
        prop_oneof![
            Just(CompactSetup::Actpass),
            Just(CompactSetup::Active),
            Just(CompactSetup::Passive)
        ],
        prop::collection::vec(arb_candidate(), 0..=MAX_COMPACT_CANDIDATES),
    )
        .prop_map(
            |(ice_ufrag, ice_pwd, mid, fingerprint, setup, candidates)| CompactSdp {
                version: COMPACT_SDP_VERSION,
                ice_ufrag,
                ice_pwd,
                mid,
                fingerprint,
                setup,
                candidates,
            },
        )
}

proptest! {
    #[test]
    fn postcard_and_seal_roundtrip(compact in arb_compact()) {
        let bytes = compact.to_postcard().expect("encode");
        prop_assert_eq!(CompactSdp::from_postcard(&bytes).expect("decode"), compact.clone());
        let sealed = seal_bytes(&bytes, ROOM, &key(), &nonces()).expect("seal");
        prop_assert_eq!(open_bytes(&sealed, ROOM, &key()).expect("open"), bytes);
        let kind = if compact.setup == CompactSetup::Actpass { SdpKind::Offer } else { SdpKind::Answer };
        let sdp = compact.to_sdp(kind).expect("sdp");
        let mut expected = compact;
        expected.candidates.sort_by_key(|c| std::cmp::Reverse(c.priority));
        let mut unique: Vec<CompactCandidate> = Vec::new();
        for c in expected.candidates {
            if !unique.iter().any(|u| u.ip == c.ip && u.port == c.port) {
                unique.push(c);
            }
        }
        expected.candidates = unique;
        prop_assert_eq!(CompactSdp::from_sdp(&sdp).expect("reparse"), expected);
    }

    #[test]
    fn mutated_or_random_input_never_panics(
        compact in arb_compact(),
        flips in prop::collection::vec((any::<usize>(), any::<u8>()), 0..8),
        junk in prop::collection::vec(any::<u8>(), 0..400),
        text in ".{0,400}",
    ) {
        let mut bytes = compact.to_postcard().expect("encode");
        for (idx, val) in flips {
            if !bytes.is_empty() {
                let at = idx % bytes.len();
                bytes[at] ^= val;
            }
        }
        let _ = CompactSdp::from_postcard(&bytes);
        let _ = CompactSdp::from_postcard(&junk);
        let _ = CompactSdp::from_sdp(&text);
        let _ = open_bytes(&text, ROOM, &key());
        let _ = DirectAnswer::open_code(&text, ROOM, &key());
    }
}
