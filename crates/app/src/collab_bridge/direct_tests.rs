//! Sala direta sem servidor no Desktop: Host e convidado reais pela ponte, sobre loopback UDP, sem
//! WebSocket nem relay (só os atores `collab-rtc`; STUN desligado com `[]`).

use std::time::{Duration, Instant};

use collab::{CollabError, InviteLink, PeerRole, SidecarLayoutSnapshot};
use collab_rtc::CollabRtcError;

use super::direct::{direct_error_kind, verify_invite};
use super::{CollabBridge, CollabEvent, DirectErrorKind, TransportStatus};

const WAIT_MS: u64 = 20_000;
const SEED: &str = "Table users {\n  id int [pk]\n}";

/// Ponte + todos os eventos já drenados (a ponte só atualiza o estado ao fazer `poll_events`).
struct Watched {
    bridge: CollabBridge,
    seen: Vec<CollabEvent>,
}

impl Watched {
    fn new() -> Self {
        Self {
            bridge: CollabBridge::new(),
            seen: Vec::new(),
        }
    }

    /// Drena e espera até algum evento (novo ou antigo ainda não consumido) casar com `pred`.
    fn wait<T>(&mut self, mut pred: impl FnMut(&CollabEvent) -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_millis(WAIT_MS);
        let mut cursor = 0;
        loop {
            self.seen.extend(self.bridge.poll_events());
            while cursor < self.seen.len() {
                let found = pred(&self.seen[cursor]);
                cursor += 1;
                if let Some(value) = found {
                    self.seen.drain(..cursor);
                    return value;
                }
            }
            assert!(
                Instant::now() < deadline,
                "timeout esperando evento da sala direta; vistos: {:?}",
                self.seen
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn pump_for(&mut self, ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            self.seen.extend(self.bridge.poll_events());
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

fn start_host() -> Watched {
    let mut host = Watched::new();
    host.bridge
        .start_direct_host(
            SEED,
            &SidecarLayoutSnapshot::default(),
            "Anfitrião",
            Vec::new(),
        )
        .expect("host direto sobe");
    host.wait(|ev| matches!(ev, CollabEvent::Connected { .. }).then_some(()));
    host
}

fn host_invite(host: &mut Watched, role: PeerRole) -> String {
    host.bridge.create_direct_invite(role);
    host.wait(|ev| match ev {
        CollabEvent::DirectInvite { link, role: r, .. } if *r == role => Some(link.clone()),
        _ => None,
    })
}

fn guest_answer(guest: &mut Watched) -> String {
    guest.wait(|ev| match ev {
        CollabEvent::DirectAnswer { code } => Some(code.clone()),
        _ => None,
    })
}

#[test]
fn direct_room_connects_syncs_both_ways_and_marks_the_direct_link() {
    let mut host = start_host();
    assert!(host.bridge.is_direct_room() && host.bridge.is_direct_host());
    // sem relay: nada a alternar, e o status nasce "Conectando"
    assert!(!host.bridge.can_toggle_p2p());
    assert_eq!(host.bridge.transport_status(), TransportStatus::Connecting);

    let link = host_invite(&mut host, PeerRole::Editor);
    // o convite não aponta para servidor algum: só o fragmento `#room=...&o=...&os=...`
    assert!(link.starts_with("#room="));
    let parsed = InviteLink::parse(&link).expect("link de convite válido");
    assert!(parsed.offer.is_some() && parsed.offer_sig.is_some() && parsed.relay.is_none());

    let mut guest = Watched::new();
    guest
        .bridge
        .join_direct(&link, "Ana", Vec::new())
        .expect("convite verificado");
    assert!(guest.bridge.is_direct_room());
    let code = guest_answer(&mut guest);
    assert!(code.starts_with(collab::constants::DIRECT_ANSWER_PREFIX));

    host.bridge.accept_direct_answer(&format!("  {code}\n"));
    host.wait(|ev| matches!(ev, CollabEvent::DirectAccepted).then_some(()));

    guest.wait(|ev| {
        matches!(ev, CollabEvent::Connected { role, .. } if *role == PeerRole::Editor).then_some(())
    });
    let text = guest.wait(|ev| match ev {
        CollabEvent::RemoteDbml { text, .. } => Some(text.clone()),
        _ => None,
    });
    assert_eq!(text, SEED);
    assert_eq!(guest.bridge.transport_status(), TransportStatus::Rtc);
    assert!(guest.bridge.can_publish());

    // o Host enxerga o convidado com link direto
    let peers = host.wait(|ev| match ev {
        CollabEvent::PeersUpdated(p) if p.iter().any(|v| v.info.display_name == "Ana") => {
            Some(p.clone())
        }
        _ => None,
    });
    assert!(peers.iter().all(|p| p.direct_link));
    assert_eq!(host.bridge.transport_status(), TransportStatus::Rtc);

    // edição do Host chega ao convidado e a do convidado volta ao Host
    let from_host = format!("{SEED}\nTable orders {{\n  id int [pk]\n}}");
    host.bridge.push_local_source(&from_host);
    guest.wait(|ev| match ev {
        CollabEvent::RemoteDbml { text, .. } if text.contains("orders") => Some(()),
        _ => None,
    });
    let from_guest = format!("{from_host}\nTable items {{\n  id int [pk]\n}}");
    guest.bridge.push_local_source(&from_guest);
    host.wait(|ev| match ev {
        CollabEvent::RemoteDbml { text, .. } if text.contains("items") => Some(()),
        _ => None,
    });

    // o convidado sai: o Host o remove da lista
    guest.bridge.stop_or_leave();
    host.wait(|ev| match ev {
        CollabEvent::PeersUpdated(p) if p.is_empty() => Some(()),
        _ => None,
    });
    host.bridge.stop_or_leave();
}

#[test]
fn an_answer_can_only_be_used_once() {
    let mut host = start_host();
    let link = host_invite(&mut host, PeerRole::Viewer);
    let mut guest = Watched::new();
    guest
        .bridge
        .join_direct(&link, "Bia", Vec::new())
        .expect("convite verificado");
    let code = guest_answer(&mut guest);

    host.bridge.accept_direct_answer(&code);
    host.wait(|ev| matches!(ev, CollabEvent::DirectAccepted).then_some(()));
    // segunda resposta ao mesmo convite: "Convite já usado", nenhuma conexão nova
    host.bridge.accept_direct_answer(&code);
    let kind = host.wait(|ev| match ev {
        CollabEvent::DirectFailed(kind) => Some(kind.clone()),
        _ => None,
    });
    assert_eq!(kind, DirectErrorKind::InviteUsed);
    host.bridge.stop_or_leave();
    guest.bridge.stop_or_leave();
}

#[test]
fn a_garbled_answer_is_refused_as_invalid() {
    let mut host = start_host();
    host.bridge
        .accept_direct_answer("dbml-answer:isto-nao-e-uma-resposta");
    let kind = host.wait(|ev| match ev {
        CollabEvent::DirectFailed(kind) => Some(kind.clone()),
        _ => None,
    });
    assert_eq!(kind, DirectErrorKind::InviteInvalid);
    host.pump_for(50);
    assert!(host.bridge.is_active(), "a sala continua de pé");
    host.bridge.stop_or_leave();
}

#[test]
fn a_tampered_invite_is_refused_before_any_connection() {
    let mut host = start_host();
    let link = host_invite(&mut host, PeerRole::Editor);
    let mut parsed = InviteLink::parse(&link).unwrap();
    let offer = parsed.offer.clone().unwrap();
    // troca um caractere do offer: a assinatura do Host sobre ele deixa de valer
    let flipped = if offer.starts_with('A') { 'B' } else { 'A' };
    parsed.offer = Some(format!("{flipped}{}", &offer[1..]));

    let mut guest = Watched::new();
    let err = guest
        .bridge
        .join_direct(&parsed.to_url(), "Eva", Vec::new())
        .unwrap_err();
    assert_eq!(err, DirectErrorKind::InviteInvalid);
    assert!(
        !guest.bridge.is_active(),
        "nenhuma sessão nem socket foram criados"
    );
    host.bridge.stop_or_leave();
}

#[test]
fn a_link_without_offer_is_not_a_direct_invite() {
    let key = collab::RoomKey::generate().unwrap().to_base64url();
    let plain = InviteLink::parse(&format!("#room=r1&t=tok&k={key}")).unwrap();
    assert_eq!(
        verify_invite(&plain),
        Err(DirectErrorKind::InviteInvalid),
        "convite sem #o=/#os=/#h= não vira sala direta"
    );
}

#[test]
fn transport_errors_map_to_the_contract_kinds() {
    assert_eq!(
        direct_error_kind(&CollabRtcError::DirectInviteAlreadyUsed),
        DirectErrorKind::InviteUsed
    );
    assert_eq!(
        direct_error_kind(&CollabRtcError::DirectInviteExpired),
        DirectErrorKind::InviteExpired
    );
    assert_eq!(
        direct_error_kind(&CollabRtcError::DirectInviteUnknown),
        DirectErrorKind::InviteInvalid
    );
    assert_eq!(
        direct_error_kind(&CollabRtcError::InvalidDirectInvite("missing #o")),
        DirectErrorKind::InviteInvalid
    );
    assert_eq!(
        direct_error_kind(&CollabRtcError::Collab(CollabError::InvalidInviteLink(
            "x".into()
        ))),
        DirectErrorKind::InviteInvalid
    );
    assert_eq!(
        direct_error_kind(&CollabRtcError::ChannelClosed),
        DirectErrorKind::ConnectionLost
    );
    assert_eq!(
        direct_error_kind(&CollabRtcError::CapacityExceeded),
        DirectErrorKind::RoomFull
    );
}

#[test]
fn plain_local_room_never_exposes_direct_room_state() {
    // modos LAN/túnel/relay: nenhuma sala direta, nenhum convite, nenhum toggle de P2P
    let mut host = Watched::new();
    host.bridge
        .start_local_host(
            SEED,
            &SidecarLayoutSnapshot::default(),
            super::CollabHostMode::Localhost,
            "Host",
        )
        .unwrap();
    host.wait(|ev| matches!(ev, CollabEvent::Connected { .. }).then_some(()));
    assert!(!host.bridge.is_direct_room() && !host.bridge.is_direct_host());
    assert!(!host.bridge.p2p_enabled() && !host.bridge.can_toggle_p2p());
    assert_eq!(host.bridge.transport_status(), TransportStatus::Ws);
    host.bridge.create_direct_invite(PeerRole::Editor);
    host.pump_for(100);
    assert!(
        host.seen
            .iter()
            .all(|ev| !matches!(ev, CollabEvent::DirectInvite { .. })),
        "sala comum não gera convite direto"
    );
    host.bridge.stop_or_leave();
}
