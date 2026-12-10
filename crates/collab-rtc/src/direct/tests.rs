//! Testes em memória do núcleo da sala direta, com relógio sintético (`Instant` + deslocamentos).

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use collab::constants::{
    AUTH_HANDSHAKE_TIMEOUT_MS, DIRECT_INVITE_TTL_MS, PROTOCOL_VERSION,
    REASON_DIRECT_RECONNECT_EXHAUSTED, REASON_RTC_AUTH_TIMEOUT, RTC_MAX_UPGRADE_ATTEMPTS,
    RTC_UPGRADE_TIMEOUT_MS, STUN_KEEPALIVE_MS,
};
use collab::hub::FrameReliability;
use collab::signal::HostIdentity;
use collab::{CollabError, ControlMessage, InviteLink, PeerRole, RoomKey, encode_control_frame};

use super::*;

const ROOM: &str = "direct-room-test";
const HOST_ADDR: &str = "10.0.0.2:40002";
const GUEST_ADDR: &str = "10.0.0.1:40001";
const SRFLX_ADDR: &str = "203.0.113.7:51000";
const STEP: Duration = Duration::from_millis(20);
/// Passos de relógio de um `run_until` (200 s): cobre uma queda pós-abertura (~37 s até o
/// teardown) seguida das 3 retentativas com espera e janela.
const MAX_STEPS: usize = 10_000;
/// Tempo realista de troca manual (chat/QR) entre convite e resposta; acima dos 40 s do DTLS.
const SLOW_MANUAL_EXCHANGE: Duration = Duration::from_secs(90);

fn addr(raw: &str) -> SocketAddr {
    raw.parse().expect("addr")
}

fn key() -> RoomKey {
    RoomKey::from_bytes([11; 32])
}

fn host_local() -> LocalCandidates {
    LocalCandidates {
        host: vec![addr(HOST_ADDR)],
        srflx: vec![(addr(SRFLX_ADDR), addr(HOST_ADDR))],
    }
}

fn guest_local() -> LocalCandidates {
    LocalCandidates {
        host: vec![addr(GUEST_ADDR)],
        srflx: Vec::new(),
    }
}

fn new_host(identity: &HostIdentity) -> DirectHostCore {
    DirectHostCore::new(DirectHostConfig::new(ROOM, key(), identity.clone())).expect("host")
}

fn invite_link(identity: &HostIdentity, invite: &DirectInvite) -> InviteLink {
    let mut link = InviteLink {
        base_url: String::new(),
        room_id: ROOM.into(),
        token: "edit-secret".into(),
        key: Some(key().to_base64url()),
        relay: None,
        host_key: Some(identity.public_key().to_base64url()),
        offer: None,
        offer_sig: None,
    };
    invite.apply_to(&mut link);
    // O link passa pelo mesmo caminho de texto que o usuário usaria (copiar e colar).
    InviteLink::parse(&link.to_url()).expect("link roundtrip")
}

fn hello_frame() -> Vec<u8> {
    encode_control_frame(&ControlMessage::ClientHello {
        protocol_version: PROTOCOL_VERSION,
        token: "edit-secret".into(),
        display_name: "Ana".into(),
        capabilities: Vec::new(),
    })
    .expect("hello")
}

/// Par Host ↔ Convidado ligado por uma "rede" em memória com relógio sintético.
struct Pair {
    host: DirectHostCore,
    guest: DirectGuestCore,
    now: Instant,
    drop_network: bool,
    /// Endereço atual do convidado (muda quando ele troca de rede).
    guest_addr: SocketAddr,
    host_events: Vec<DirectEvent>,
    guest_events: Vec<DirectEvent>,
}

impl Pair {
    fn new(host: DirectHostCore, guest: DirectGuestCore, now: Instant) -> Self {
        Self {
            host,
            guest,
            now,
            drop_network: false,
            guest_addr: addr(GUEST_ADDR),
            host_events: Vec::new(),
            guest_events: Vec::new(),
        }
    }

    fn deliver(&mut self) -> bool {
        let mut moved = false;
        for tx in self.host.drain_transmits() {
            moved = true;
            if !self.drop_network && tx.destination == self.guest_addr {
                self.guest
                    .receive(self.now, addr(HOST_ADDR), self.guest_addr, &tx.contents);
            }
        }
        for tx in self.guest.drain_transmits() {
            moved = true;
            // só sai pela interface atual: a antiga deixou de existir
            if !self.drop_network
                && tx.source == self.guest_addr
                && tx.destination == addr(HOST_ADDR)
            {
                self.host
                    .receive(self.now, self.guest_addr, addr(HOST_ADDR), &tx.contents);
            }
        }
        self.host_events.extend(self.host.drain_events());
        self.guest_events.extend(self.guest.drain_events());
        moved
    }

    /// Roda a rede até `done` ser verdadeiro ou estourar `MAX_STEPS` passos de relógio.
    fn run_until(&mut self, done: impl Fn(&Self) -> bool) {
        for _ in 0..MAX_STEPS {
            while self.deliver() {}
            if done(self) {
                return;
            }
            self.now += STEP;
            self.host.handle_timeout(self.now);
            self.guest.handle_timeout(self.now);
        }
        panic!(
            "condição não atingida; host={:?} guest={:?}",
            self.host_events, self.guest_events
        );
    }

    fn advance(&mut self, by: Duration) {
        let end = self.now + by;
        while self.now < end {
            while self.deliver() {}
            self.now += STEP;
            self.host.handle_timeout(self.now);
            self.guest.handle_timeout(self.now);
        }
        while self.deliver() {}
    }

    fn host_saw(&self, pred: impl Fn(&DirectEvent) -> bool) -> bool {
        self.host_events.iter().any(pred)
    }

    fn guest_saw(&self, pred: impl Fn(&DirectEvent) -> bool) -> bool {
        self.guest_events.iter().any(pred)
    }
}

fn is_open(ev: &DirectEvent) -> bool {
    matches!(ev, DirectEvent::LinkOpen { .. })
}

/// Convite → resposta → aceitação → `DataChannel`s abertos nos dois lados.
fn connect() -> (Pair, String, HostIdentity) {
    let identity = HostIdentity::generate().expect("identity");
    let mut host = new_host(&identity);
    let mut now = Instant::now();
    let invite = host.create_invite(&host_local(), now).expect("invite");
    let link = invite_link(&identity, &invite);
    let mut guest = DirectGuestCore::new(&link).expect("guest");
    let answer = guest.accept_invite(&guest_local(), now).expect("answer");
    assert!(
        answer
            .code
            .starts_with(collab::constants::DIRECT_ANSWER_PREFIX)
    );
    let link_id = host.accept_answer(&answer.code, now).expect("accept");
    assert_eq!(link_id, invite.upgrade_id);
    now += STEP;
    let mut pair = Pair::new(host, guest, now);
    pair.run_until(|p| p.host_saw(is_open) && p.guest_saw(is_open));
    (pair, link_id, identity)
}

fn frames_for(events: &[DirectEvent]) -> Vec<Vec<u8>> {
    events
        .iter()
        .filter_map(|e| match e {
            DirectEvent::Frame { bytes, .. } => Some(bytes.clone()),
            _ => None,
        })
        .collect()
}

/// Troca manual entre computadores leva bem mais que o timeout de handshake DTLS (40 s no
/// dimpl): o `Rtc` guardado com o convite não pode chegar à aceitação com o relógio parado na
/// criação, senão o DTLS arma o prazo no passado e falha com `timeout: connect` na hora.
#[test]
fn answer_accepted_long_after_the_invite_still_connects() {
    let identity = HostIdentity::generate().expect("identity");
    let mut host = new_host(&identity);
    let t0 = Instant::now();
    let invite = host.create_invite(&host_local(), t0).expect("invite");
    let link = invite_link(&identity, &invite);
    let later = t0 + SLOW_MANUAL_EXCHANGE;
    let mut guest = DirectGuestCore::new(&link).expect("guest");
    let answer = guest.accept_invite(&guest_local(), later).expect("answer");
    host.accept_answer(&answer.code, later).expect("accept");
    let mut pair = Pair::new(host, guest, later + STEP);
    pair.run_until(|p| p.host_saw(is_open) && p.guest_saw(is_open));
}

/// O convidado responde na hora e espera o Host colar a resposta muito depois.
#[test]
fn guest_waiting_long_for_the_host_still_connects() {
    let identity = HostIdentity::generate().expect("identity");
    let mut host = new_host(&identity);
    let t0 = Instant::now();
    let invite = host.create_invite(&host_local(), t0).expect("invite");
    let link = invite_link(&identity, &invite);
    let mut guest = DirectGuestCore::new(&link).expect("guest");
    let answer = guest.accept_invite(&guest_local(), t0).expect("answer");
    let mut now = t0;
    let later = t0 + SLOW_MANUAL_EXCHANGE;
    while now < later {
        now += STEP;
        guest.handle_timeout(now);
        let _ = guest.drain_transmits();
    }
    host.accept_answer(&answer.code, later).expect("accept");
    let mut pair = Pair::new(host, guest, later + STEP);
    pair.run_until(|p| p.host_saw(is_open) && p.guest_saw(is_open));
}

#[test]
fn direct_room_connects_without_any_server_and_exchanges_frames() {
    let (mut pair, link_id, _) = connect();

    // Convidado manda o ClientHello como primeiro frame do canal `sync`.
    let hello = hello_frame();
    pair.guest
        .send_frame(&hello, FrameReliability::Reliable, pair.now)
        .expect("hello");
    pair.run_until(|p| !frames_for(&p.host_events).is_empty());
    assert_eq!(frames_for(&pair.host_events), vec![hello]);

    // Host responde (Welcome simulado) e manda um frame grande fragmentado em 16 KiB.
    pair.host.set_role(&link_id, PeerRole::Editor);
    let welcome = vec![0x02, 1, 2, 3];
    pair.host
        .send_frame(&link_id, &welcome, FrameReliability::Reliable, pair.now)
        .expect("welcome");
    let big: Vec<u8> = std::iter::once(0x83)
        .chain((0..120_000u32).map(|i| u8::try_from(i % 251).expect("byte")))
        .collect();
    pair.host
        .send_frame(&link_id, &big, FrameReliability::Reliable, pair.now)
        .expect("big");
    pair.run_until(|p| frames_for(&p.guest_events).len() >= 2);
    assert_eq!(frames_for(&pair.guest_events), vec![welcome, big]);
}

#[test]
fn reused_invite_is_refused_with_already_used_and_creates_no_link() {
    let (mut pair, _, identity) = connect();
    let invite_code = {
        // Segunda resposta ao mesmo convite: o convidado legítimo reenvia o código.
        let mut host2 = new_host(&identity);
        let now = Instant::now();
        let invite = host2.create_invite(&host_local(), now).expect("invite");
        let mut g1 = DirectGuestCore::new(&invite_link(&identity, &invite)).expect("g1");
        let a1 = g1.accept_invite(&guest_local(), now).expect("a1");
        host2.accept_answer(&a1.code, now).expect("first accept");
        let err = host2.accept_answer(&a1.code, now).expect_err("reuse");
        assert!(matches!(err, CollabRtcError::DirectInviteAlreadyUsed));
        assert_eq!(err.to_string(), "convite já usado");
        assert_eq!(host2.link_ids().len(), 1, "nenhuma conexão extra");
        a1.code
    };
    // O código de outra sala/Host não vale para este Host (convite desconhecido).
    let err = pair
        .host
        .accept_answer(&invite_code, pair.now)
        .expect_err("outro host");
    assert!(matches!(err, CollabRtcError::DirectInviteUnknown));
    assert_eq!(pair.host.link_ids().len(), 1);
}

#[test]
fn expired_invite_is_refused_with_distinct_error_and_pending_rtc_is_dropped() {
    let identity = HostIdentity::generate().expect("identity");
    let mut host = new_host(&identity);
    let t0 = Instant::now();
    let invite = host.create_invite(&host_local(), t0).expect("invite");
    let mut guest = DirectGuestCore::new(&invite_link(&identity, &invite)).expect("guest");
    let answer = guest.accept_invite(&guest_local(), t0).expect("answer");
    assert_eq!(host.pending_invites(), 1);

    // Exatamente no TTL ainda vale; um milissegundo depois, não.
    let ttl = Duration::from_millis(DIRECT_INVITE_TTL_MS);
    let mut host_late = new_host(&identity);
    let invite2 = host_late.create_invite(&host_local(), t0).expect("invite2");
    let mut guest2 = DirectGuestCore::new(&invite_link(&identity, &invite2)).expect("guest2");
    let answer2 = guest2.accept_invite(&guest_local(), t0).expect("answer2");
    host_late
        .accept_answer(&answer2.code, t0 + ttl)
        .expect("no limite do TTL ainda vale");

    let err = host
        .accept_answer(&answer.code, t0 + ttl + Duration::from_millis(1))
        .expect_err("expirado");
    assert!(matches!(err, CollabRtcError::DirectInviteExpired));
    assert!(err.to_string().contains("gere um convite novo"));
    assert!(host.link_ids().is_empty(), "nenhuma conexão criada");

    // A varredura de timers descarta o `Rtc` pendente e avisa o adaptador.
    let mut sweeper = new_host(&identity);
    sweeper.create_invite(&host_local(), t0).expect("pending");
    sweeper.handle_timeout(t0 + ttl + Duration::from_secs(1));
    assert_eq!(sweeper.pending_invites(), 0);
    assert!(
        sweeper
            .drain_events()
            .iter()
            .any(|e| matches!(e, DirectEvent::InviteExpired { .. }))
    );
}

#[test]
fn tampered_or_forged_offer_is_refused_before_building_an_answer() {
    let identity = HostIdentity::generate().expect("identity");
    let mut host = new_host(&identity);
    let now = Instant::now();
    let invite = host.create_invite(&host_local(), now).expect("invite");
    let good = invite_link(&identity, &invite);

    // 1) bytes do offer cifrado adulterados.
    let mut tampered = good.clone();
    let mut chars: Vec<char> = invite.offer_b64.chars().collect();
    let mid = chars.len() / 2;
    chars[mid] = if chars[mid] == 'A' { 'B' } else { 'A' };
    tampered.offer = Some(chars.into_iter().collect());
    let mut guest = DirectGuestCore::new(&tampered).expect("guest");
    let err = guest
        .accept_invite(&guest_local(), now)
        .expect_err("adulterado");
    assert!(matches!(err, CollabRtcError::Collab(_)), "{err:?}");
    assert!(guest.link_id().is_none());
    assert!(guest.drain_transmits().is_empty(), "nenhum Rtc criado");

    // 2) assinatura de outro Host (quem só conhece `k` consegue cifrar, mas não assinar).
    let impostor = HostIdentity::generate().expect("impostor");
    let mut impostor_host = new_host(&impostor);
    let forged = impostor_host
        .create_invite(&host_local(), now)
        .expect("forged");
    let mut forged_link = invite_link(&impostor, &forged);
    forged_link.host_key = Some(identity.public_key().to_base64url());
    let mut guest = DirectGuestCore::new(&forged_link).expect("guest");
    assert!(matches!(
        guest.accept_invite(&guest_local(), now),
        Err(CollabRtcError::Collab(CollabError::InvalidSignature))
    ));
    assert!(guest.link_id().is_none());

    // 3) link sem `#h=` / `#o=` / `#os=` é recusado de saída.
    for strip in ["h", "o", "os"] {
        let mut link = good.clone();
        match strip {
            "h" => link.host_key = None,
            "o" => link.offer = None,
            _ => link.offer_sig = None,
        }
        assert!(matches!(
            DirectGuestCore::new(&link),
            Err(CollabRtcError::InvalidDirectInvite(_))
        ));
    }
}

#[test]
fn tampered_answer_code_is_refused_and_does_not_consume_the_invite() {
    let identity = HostIdentity::generate().expect("identity");
    let mut host = new_host(&identity);
    let now = Instant::now();
    let invite = host.create_invite(&host_local(), now).expect("invite");
    let mut guest = DirectGuestCore::new(&invite_link(&identity, &invite)).expect("guest");
    let answer = guest.accept_invite(&guest_local(), now).expect("answer");

    let mut bad = answer.code.clone();
    bad.pop();
    bad.push(if answer.code.ends_with('A') { 'B' } else { 'A' });
    assert!(matches!(
        host.accept_answer(&bad, now),
        Err(CollabRtcError::Collab(_))
    ));
    assert_eq!(host.pending_invites(), 1, "o convite continua utilizável");
    host.accept_answer(&answer.code, now).expect("legítima");
}

#[test]
fn pending_invites_are_capped_and_capacity_returns_after_consumption() {
    let identity = HostIdentity::generate().expect("identity");
    let mut config = DirectHostConfig::new(ROOM, key(), identity.clone());
    config.max_pending_invites = 2;
    let mut host = DirectHostCore::new(config).expect("host");
    let now = Instant::now();
    let first = host.create_invite(&host_local(), now).expect("1");
    host.create_invite(&host_local(), now).expect("2");
    assert!(matches!(
        host.create_invite(&host_local(), now),
        Err(CollabRtcError::CapacityExceeded)
    ));

    let mut guest = DirectGuestCore::new(&invite_link(&identity, &first)).expect("guest");
    let answer = guest.accept_invite(&guest_local(), now).expect("answer");
    host.accept_answer(&answer.code, now).expect("accept");
    host.create_invite(&host_local(), now)
        .expect("a vaga voltou depois de consumir um convite");
}

#[test]
fn stun_keepalive_fires_every_interval_while_an_invite_is_pending() {
    let identity = HostIdentity::generate().expect("identity");
    let mut host = new_host(&identity);
    let t0 = Instant::now();
    assert!(!host.keepalive_due(t0), "sem convite não há keepalive");
    let invite = host.create_invite(&host_local(), t0).expect("invite");
    let every = Duration::from_millis(STUN_KEEPALIVE_MS);

    assert!(!host.keepalive_due(t0 + Duration::from_millis(STUN_KEEPALIVE_MS - 1)));
    assert!(host.keepalive_due(t0 + every));
    assert!(!host.keepalive_due(t0 + every + Duration::from_millis(1)));
    assert!(host.keepalive_due(t0 + 2 * every));
    assert!(
        host.next_deadline().is_some_and(|d| d > t0 + 2 * every),
        "o prazo avança junto do keepalive"
    );

    // Convite consumido: sem pendentes, o keepalive para.
    let mut guest = DirectGuestCore::new(&invite_link(&identity, &invite)).expect("guest");
    let answer = guest.accept_invite(&guest_local(), t0).expect("answer");
    host.accept_answer(&answer.code, t0 + 2 * every)
        .expect("accept");
    assert!(!host.keepalive_due(t0 + 10 * every));
}

#[test]
fn link_without_first_frame_is_closed_after_the_auth_handshake_timeout() {
    let (mut pair, link_id, _) = connect();
    pair.advance(Duration::from_millis(AUTH_HANDSHAKE_TIMEOUT_MS + 500));
    assert!(pair.host_saw(|e| matches!(
        e,
        DirectEvent::LinkClosed { link_id: id, reason }
            if id == &link_id && *reason == REASON_RTC_AUTH_TIMEOUT
    )));
    assert_eq!(pair.host.link_ids().len(), 0);
}

#[test]
fn ice_restart_is_signaled_inside_the_data_channel_and_the_session_continues() {
    let (mut pair, link_id, _) = connect();
    let hello = hello_frame();
    pair.guest
        .send_frame(&hello, FrameReliability::Reliable, pair.now)
        .expect("hello");
    pair.run_until(|p| !frames_for(&p.host_events).is_empty());
    pair.host_events.clear();
    pair.guest_events.clear();

    // Troca de rede do convidado: novo endereço anunciado e restart pelo canal `sync`.
    pair.guest.refresh_local_candidates(&LocalCandidates {
        host: vec![addr("10.0.0.9:40009")],
        srflx: Vec::new(),
    });
    pair.guest.restart_ice(pair.now).expect("restart");
    pair.run_until(|p| {
        p.guest_saw(|e| matches!(e, DirectEvent::IceRestarted { .. }))
            && p.host_saw(|e| matches!(e, DirectEvent::IceRestarted { .. }))
    });
    // A sinalização de restart nunca vaza como frame de aplicação.
    assert_eq!(frames_for(&pair.host_events).len(), 0);
    assert_eq!(frames_for(&pair.guest_events).len(), 0);

    // O link segue vivo nos dois sentidos.
    pair.guest
        .send_frame(&[0x00, 7, 7], FrameReliability::Reliable, pair.now)
        .expect("guest frame");
    pair.host
        .send_frame(
            &link_id,
            &[0x00, 9, 9],
            FrameReliability::Reliable,
            pair.now,
        )
        .expect("host frame");
    pair.run_until(|p| {
        !frames_for(&p.host_events).is_empty() && !frames_for(&p.guest_events).is_empty()
    });
    assert_eq!(frames_for(&pair.host_events), vec![vec![0x00, 7, 7]]);
    assert_eq!(frames_for(&pair.guest_events), vec![vec![0x00, 9, 9]]);
    assert!(!pair.host_saw(|e| matches!(e, DirectEvent::LinkClosed { .. })));
}

#[test]
fn ice_restart_attempts_are_limited_and_unanswered_restart_times_out() {
    let (mut pair, _, _) = connect();
    pair.guest
        .send_frame(&hello_frame(), FrameReliability::Reliable, pair.now)
        .expect("hello");
    pair.run_until(|p| !frames_for(&p.host_events).is_empty());

    // Restart sem resposta (DataChannel mudo): expira em `RTC_UPGRADE_TIMEOUT_MS`.
    pair.drop_network = true;
    pair.guest.restart_ice(pair.now).expect("restart 1");
    assert!(matches!(
        pair.guest.restart_ice(pair.now),
        Err(CollabRtcError::Aborted(collab::AbortReason::Busy))
    ));
    pair.advance(Duration::from_millis(RTC_UPGRADE_TIMEOUT_MS + 100));
    assert!(pair.guest_saw(|e| matches!(e, DirectEvent::RestartFailed { .. })));

    // O limite por sessão vale mesmo com restarts concluídos ou falhos.
    pair.drop_network = false;
    let mut attempts = 1;
    while attempts < RTC_MAX_UPGRADE_ATTEMPTS {
        pair.guest_events.clear();
        match pair.guest.restart_ice(pair.now) {
            Ok(()) => {
                attempts += 1;
                pair.run_until(|p| p.guest_saw(|e| matches!(e, DirectEvent::IceRestarted { .. })));
            }
            Err(other) => panic!("restart {attempts} falhou: {other:?}"),
        }
    }
    assert!(matches!(
        pair.guest.restart_ice(pair.now),
        Err(CollabRtcError::CapacityExceeded)
    ));
}

#[test]
fn host_refuses_ice_restarts_beyond_the_per_link_limit() {
    let (mut pair, link_id, _) = connect();
    pair.guest
        .send_frame(&hello_frame(), FrameReliability::Reliable, pair.now)
        .expect("hello");
    pair.run_until(|p| !frames_for(&p.host_events).is_empty());

    for _ in 0..MAX_DIRECT_ICE_RESTARTS_PER_LINK {
        pair.guest_events.clear();
        pair.guest.restart_ice(pair.now).expect("restart");
        pair.run_until(|p| p.guest_saw(|e| matches!(e, DirectEvent::IceRestarted { .. })));
    }

    // Convidado malicioso zera o próprio contador: o Host mantém a conta e recusa.
    pair.guest
        .engine
        .links
        .get_mut(&link_id)
        .expect("link")
        .restart_attempts = 0;
    pair.host_events.clear();
    pair.guest_events.clear();
    pair.guest.restart_ice(pair.now).expect("restart extra");
    pair.run_until(|p| p.guest_saw(|e| matches!(e, DirectEvent::RestartFailed { .. })));
    assert!(!pair.host_saw(|e| matches!(e, DirectEvent::IceRestarted { .. })));
}

#[test]
fn restart_answer_with_bad_signature_is_rejected_by_the_guest() {
    let (mut pair, link_id, _) = connect();
    pair.guest
        .send_frame(&hello_frame(), FrameReliability::Reliable, pair.now)
        .expect("hello");
    pair.run_until(|p| !frames_for(&p.host_events).is_empty());
    pair.guest_events.clear();

    pair.drop_network = true;
    pair.guest.restart_ice(pair.now).expect("restart");
    let answer_sdp = {
        // SDP válido de answer (o do próprio Host) com assinatura de outra identidade.
        let other = HostIdentity::generate().expect("other");
        let sdp = "v=0\r\n";
        let sig = other.sign_answer(ROOM, &link_id, &link_id, sdp);
        (sdp.to_string(), sig)
    };
    let dirty = pair.guest.engine.guest_applies_restart_answer(
        &link_id,
        &answer_sdp.0,
        &answer_sdp.1,
        pair.now,
    );
    assert!(!dirty);
    assert!(
        pair.guest
            .drain_events()
            .iter()
            .any(|e| matches!(e, DirectEvent::RestartFailed { .. }))
    );
}

#[test]
fn network_loss_raises_ice_disconnected_and_a_restart_recovers_the_link() {
    let (mut pair, _, _) = connect();
    pair.guest
        .send_frame(&hello_frame(), FrameReliability::Reliable, pair.now)
        .expect("hello");
    pair.run_until(|p| !frames_for(&p.host_events).is_empty());
    pair.guest_events.clear();
    pair.host_events.clear();

    pair.drop_network = true;
    let started = pair.now;
    pair.run_until(|p| p.guest_saw(|e| matches!(e, DirectEvent::IceDisconnected { .. })));
    // O `str0m` só declara o ICE `Disconnected` depois de ~24 s de silêncio.
    assert!(pair.now - started < Duration::from_secs(60));

    // A rede volta (agora por outro caminho): o restart pelo `DataChannel` recupera o link.
    pair.drop_network = false;
    pair.host_events.clear();
    pair.guest_events.clear();
    pair.guest.restart_ice(pair.now).expect("restart");
    pair.run_until(|p| p.guest_saw(|e| matches!(e, DirectEvent::IceRestarted { .. })));
    assert!(!pair.host_saw(|e| matches!(e, DirectEvent::LinkClosed { .. })));
}

// ---- Retentativas automáticas (sem nova troca manual) ----

const GUEST_NEW_ADDR: &str = "10.0.0.77:40077";

fn is_reconnecting(ev: &DirectEvent) -> bool {
    matches!(ev, DirectEvent::Reconnecting { .. })
}

fn is_exhausted(ev: &DirectEvent) -> bool {
    matches!(ev, DirectEvent::LinkClosed { reason, .. } if *reason == REASON_DIRECT_RECONNECT_EXHAUSTED)
}

fn count(events: &[DirectEvent], pred: impl Fn(&DirectEvent) -> bool) -> usize {
    events.iter().filter(|e| pred(e)).count()
}

/// Convite aceito pelo Host com a rede já fora do ar (o par ainda não abriu).
fn accepted_with_network_down() -> (Pair, String, HostIdentity) {
    let identity = HostIdentity::generate().expect("identity");
    let mut host = new_host(&identity);
    let now = Instant::now();
    let invite = host.create_invite(&host_local(), now).expect("invite");
    let mut guest = DirectGuestCore::new(&invite_link(&identity, &invite)).expect("guest");
    let answer = guest.accept_invite(&guest_local(), now).expect("answer");
    let link_id = host.accept_answer(&answer.code, now).expect("accept");
    let mut pair = Pair::new(host, guest, now + STEP);
    pair.drop_network = true;
    (pair, link_id, identity)
}

/// Link aberto e autenticado (`ClientHello` entregue) e depois a rede cai.
fn open_then_network_down() -> (Pair, String) {
    let (mut pair, link_id, _) = connect();
    pair.guest
        .send_frame(&hello_frame(), FrameReliability::Reliable, pair.now)
        .expect("hello");
    pair.run_until(|p| !frames_for(&p.host_events).is_empty());
    pair.host_events.clear();
    pair.guest_events.clear();
    pair.drop_network = true;
    (pair, link_id)
}

/// Depois de reabrir, o convidado manda um `ClientHello` novo e os dois lados trocam frames.
fn assert_session_resumes(pair: &mut Pair, link_id: &str) {
    pair.host_events.clear();
    pair.guest_events.clear();
    let hello = hello_frame();
    pair.guest
        .send_frame(&hello, FrameReliability::Reliable, pair.now)
        .expect("hello de novo");
    pair.run_until(|p| !frames_for(&p.host_events).is_empty());
    assert_eq!(frames_for(&pair.host_events), vec![hello]);
    pair.host
        .send_frame(link_id, &[0x00, 4, 2], FrameReliability::Reliable, pair.now)
        .expect("host frame");
    pair.run_until(|p| !frames_for(&p.guest_events).is_empty());
    assert_eq!(frames_for(&pair.guest_events), vec![vec![0x00, 4, 2]]);
}

#[test]
fn network_down_before_open_recovers_on_an_automatic_retry() {
    let (mut pair, link_id, _) = accepted_with_network_down();
    pair.run_until(|p| p.host_saw(is_reconnecting));
    assert!(pair.host_saw(|e| matches!(
        e,
        DirectEvent::Reconnecting { attempt: 1, max, .. } if *max == DIRECT_MAX_RECONNECT_ATTEMPTS
    )));
    assert!(!pair.host_saw(is_open));

    pair.drop_network = false;
    pair.run_until(|p| p.host_saw(is_open) && p.guest_saw(is_open));
    assert!(!pair.host_saw(|e| matches!(e, DirectEvent::LinkClosed { .. })));
    assert!(!pair.guest_saw(|e| matches!(e, DirectEvent::LinkClosed { .. })));
    assert_session_resumes(&mut pair, &link_id);
}

#[test]
fn outage_after_open_longer_than_in_band_restart_reconnects_by_itself() {
    let (mut pair, link_id) = open_then_network_down();
    pair.run_until(|p| p.host_saw(is_reconnecting) && p.guest_saw(is_reconnecting));
    pair.drop_network = false;
    pair.host_events.clear();
    pair.guest_events.clear();
    pair.run_until(|p| p.host_saw(is_open) && p.guest_saw(is_open));
    assert!(!pair.host_saw(|e| matches!(e, DirectEvent::LinkClosed { .. })));
    assert!(!pair.guest_saw(|e| matches!(e, DirectEvent::LinkClosed { .. })));
    assert_session_resumes(&mut pair, &link_id);
}

#[test]
fn network_that_never_returns_ends_after_three_attempts_with_a_distinct_reason() {
    let (mut pair, link_id) = open_then_network_down();
    pair.run_until(|p| p.host_saw(is_exhausted) && p.guest_saw(is_exhausted));
    let max = usize::try_from(DIRECT_MAX_RECONNECT_ATTEMPTS).expect("max");
    assert_eq!(count(&pair.host_events, is_reconnecting), max);
    assert_eq!(count(&pair.guest_events, is_reconnecting), max);
    for attempt in 1..=DIRECT_MAX_RECONNECT_ATTEMPTS {
        assert!(pair.guest_saw(|e| matches!(
            e,
            DirectEvent::Reconnecting { attempt: a, .. } if *a == attempt
        )));
    }
    assert_eq!(pair.host.link_ids(), Vec::<String>::new());
    assert_eq!(pair.guest.engine.all_link_ids(), Vec::<String>::new());
    assert!(!pair.host_saw(|e| matches!(
        e,
        DirectEvent::LinkClosed { link_id: id, reason } if id == &link_id && *reason != REASON_DIRECT_RECONNECT_EXHAUSTED
    )));
}

#[test]
fn guest_address_change_between_attempts_still_reconnects() {
    let (mut pair, link_id) = open_then_network_down();
    pair.run_until(|p| p.guest_saw(is_reconnecting));
    // O convidado trocou de rede durante a espera: endereço novo, que o Host nunca viu.
    pair.guest_addr = addr(GUEST_NEW_ADDR);
    pair.guest.refresh_local_candidates(&LocalCandidates {
        host: vec![addr(GUEST_NEW_ADDR)],
        srflx: Vec::new(),
    });
    pair.drop_network = false;
    pair.host_events.clear();
    pair.guest_events.clear();
    pair.run_until(|p| p.host_saw(is_open) && p.guest_saw(is_open));
    assert_session_resumes(&mut pair, &link_id);
}

#[test]
fn pre_open_retries_stop_at_the_invite_ttl() {
    let identity = HostIdentity::generate().expect("identity");
    let mut host = new_host(&identity);
    let t0 = Instant::now();
    let invite = host.create_invite(&host_local(), t0).expect("invite");
    let mut guest = DirectGuestCore::new(&invite_link(&identity, &invite)).expect("guest");
    let answer = guest.accept_invite(&guest_local(), t0).expect("answer");
    // O Host cola a resposta a segundos do fim do TTL: não cabe nenhuma retentativa.
    let late = t0 + Duration::from_millis(DIRECT_INVITE_TTL_MS - 1_000);
    host.accept_answer(&answer.code, late).expect("accept");
    let mut pair = Pair::new(host, guest, late + STEP);
    pair.drop_network = true;
    pair.run_until(|p| p.host_saw(is_exhausted));
    assert!(!pair.host_saw(is_reconnecting));
}

/// Host com 2 convites pendentes de outros convidados + 1 link em retentativa: as tentativas
/// (com sucesso ou esgotadas) não consomem, não expiram nem invalidam os outros convites, e um
/// convite novo criado durante a retentativa não afeta o link.
#[test]
fn retries_never_touch_other_pending_invites() {
    for recover in [true, false] {
        let (mut pair, link_id, identity) = accepted_with_network_down();
        let other_a = pair
            .host
            .create_invite(&host_local(), pair.now)
            .expect("convite A");
        let other_b = pair
            .host
            .create_invite(&host_local(), pair.now)
            .expect("convite B");
        assert_eq!(pair.host.pending_invites(), 2);

        pair.run_until(|p| p.host_saw(is_reconnecting));
        // Convite novo durante a retentativa.
        let during = pair
            .host
            .create_invite(&host_local(), pair.now)
            .expect("convite durante a retentativa");
        assert_eq!(pair.host.pending_invites(), 3);

        if recover {
            pair.drop_network = false;
            pair.run_until(|p| p.host_saw(is_open) && p.guest_saw(is_open));
            assert_session_resumes(&mut pair, &link_id);
        } else {
            pair.run_until(|p| p.host_saw(is_exhausted));
        }
        assert_eq!(pair.host.pending_invites(), 3, "recover={recover}");

        for invite in [&other_a, &other_b, &during] {
            let mut other = DirectGuestCore::new(&invite_link(&identity, invite)).expect("guest");
            let answer = other
                .accept_invite(&guest_local(), pair.now)
                .expect("answer");
            let id = pair
                .host
                .accept_answer(&answer.code, pair.now)
                .expect("o outro convite continua válido");
            assert_eq!(id, invite.upgrade_id);
        }
        assert_eq!(pair.host.pending_invites(), 0);
    }
}
