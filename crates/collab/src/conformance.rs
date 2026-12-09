//! Shared Host conformance test suite executed identically against both the CLI Host
//! and the Desktop embedded Host.
//!
//! Ensures 1:1 behavioral parity for `ClientHello` authentication, role permissions (`Host`,
//! `Editor`, `Viewer`), split-tag `0x83` blocking, rate limits, `FRAME_ROUTED` envelopes,
//! awareness anti-spoofing/anti-replay, peer join/leave notifications, slow-consumer `4008`
//! eviction, and `RoomClosed` `4410` shutdown.

use std::time::Duration;

use crate::constants::{
    FRAME_AWARENESS, FRAME_ROUTED, FRAME_SYNC_STEP1, FRAME_SYNC_UPDATE, MAX_AWARENESS_FRAME_BYTES,
    MAX_AWARENESS_PER_SEC, MAX_SYNC_PER_SEC, ORIGIN_LOCAL, PEER_COLORS, PROTOCOL_VERSION,
    WS_CLOSE_ROOM_CLOSED, WS_CLOSE_SLOW_CONSUMER, WS_CLOSE_UNAUTHORIZED,
};
use crate::crypto::{NonceGenerator, RoomKey};
use crate::doc::{CollabDoc, SidecarLayoutSnapshot};
use crate::hub::{JoinReply, OutboundFrame};
use crate::protocol::{
    ControlMessage, DecodedFrame, PeerAwareness, PeerRole, decode_frame, decode_routed_frame,
    encode_awareness_frame, encode_control_frame, encode_data_frame, encode_routed_frame,
};

const RECV_WAIT: Duration = Duration::from_secs(2);
const QUIET_WAIT: Duration = Duration::from_millis(120);
const BURST_EXTRA: u32 = 20;
const ACTOR_NORMAL_QUEUE: usize = 128;
const SLOW_BROADCAST_QUEUE: usize = 2;
const SLOW_BROADCAST_COUNT: usize = 5;
const SLOW_STEP2_QUEUE: usize = 1;

/// Driver implemented by each Host target (`dbml-cli` and `app`) to run [`run_all`].
pub trait ConformanceDriver {
    /// Starts a live WebSocket Host room seeded with `initial_dbml` and `initial_layout`.
    ///
    /// # Errors
    ///
    /// Returns an error string if the Host failed to bind or initialize.
    fn start_ws_host(
        &self,
        initial_dbml: &str,
        initial_layout: &SidecarLayoutSnapshot,
    ) -> Result<Box<dyn ConformanceWsHost>, String>;

    /// Starts an actor-level Host room for deterministic rate-limit and slow-consumer checks.
    ///
    /// # Errors
    ///
    /// Returns an error string if the Host actor failed to initialize.
    fn start_actor_host(
        &self,
        room_id: &str,
        initial_dbml: &str,
        room_key: RoomKey,
    ) -> Result<Box<dyn ConformanceActorHost>, String>;
}

/// Running WebSocket Host server under conformance verification.
pub trait ConformanceWsHost {
    /// Room identifier.
    fn room_id(&self) -> &str;
    /// Plaintext Host bearer token.
    fn host_token(&self) -> &str;
    /// Plaintext Editor bearer token.
    fn editor_token(&self) -> &str;
    /// Plaintext Viewer bearer token.
    fn viewer_token(&self) -> &str;
    /// Active E2EE room key.
    fn room_key(&self) -> &RoomKey;
    /// Opens a fresh unauthenticated WebSocket client connection to the room endpoint.
    ///
    /// # Errors
    ///
    /// Returns an error string if the WebSocket handshake failed.
    fn connect(&self) -> Result<Box<dyn ConformanceWsConn>, String>;
    /// Stops the active room with `reason`, broadcasting `RoomClosed` and closing with `4410`.
    fn stop_room(&self, reason: &str);
}

/// Single WebSocket client connection to a [`ConformanceWsHost`].
pub trait ConformanceWsConn {
    /// Sends a raw binary WebSocket message.
    ///
    /// # Errors
    ///
    /// Returns an error string if sending failed.
    fn send_binary(&mut self, bytes: Vec<u8>) -> Result<(), String>;
    /// Sends a WebSocket text message.
    ///
    /// # Errors
    ///
    /// Returns an error string if sending failed.
    fn send_text(&mut self, text: &str) -> Result<(), String>;
    /// Waits up to `timeout` for the next binary message.
    fn recv_binary(&mut self, timeout: Duration) -> Option<Vec<u8>>;
    /// Waits up to `timeout` for a WebSocket Close frame and returns its status code.
    fn recv_close_code(&mut self, timeout: Duration) -> Option<u16>;
}

/// Actor-level Host instance under deterministic conformance verification.
pub trait ConformanceActorHost {
    /// Registers a peer with a bounded outbound queue of `queue_cap` frames.
    ///
    /// # Errors
    ///
    /// Returns an error string if joining failed or was rejected.
    fn join(
        &mut self,
        role: PeerRole,
        display_name: &str,
        queue_cap: usize,
    ) -> Result<(JoinReply, Box<dyn ConformanceActorPeer>), String>;
    /// Delivers a raw inbound frame from `peer_id` into the Host actor.
    fn inbound(&mut self, peer_id: &str, bytes: Vec<u8>);
    /// Disconnects `peer_id` from the Host actor.
    fn leave(&mut self, peer_id: &str);
    /// Closes the entire room with `reason`.
    fn close_room(&mut self, reason: &str);
    /// Returns the number of currently connected guest peers.
    fn peer_count(&self) -> usize;
    /// Returns `true` if `peer_id` is currently registered in the Host's peer table.
    fn contains_peer(&self, peer_id: &str) -> bool;
    /// Returns the Host document's current canonical DBML text.
    fn doc_text(&self) -> String;
}

/// Peer mailbox handle returned by [`ConformanceActorHost::join`].
pub trait ConformanceActorPeer {
    /// Non-blocking drain of all currently queued outbound frames.
    fn drain_frames(&mut self) -> Vec<OutboundFrame>;
    /// Waits up to `timeout` for the next outbound frame.
    fn recv_frame(&mut self, timeout: Duration) -> Option<OutboundFrame>;
    /// Enqueues a single frame directly onto this peer's bounded queue (used to simulate congestion).
    ///
    /// # Errors
    ///
    /// Returns an error string if the queue is already full or closed.
    fn try_fill_one(&self, frame: OutboundFrame) -> Result<(), String>;
}

type ConformanceCase = (
    &'static str,
    fn(&dyn ConformanceDriver) -> Result<(), String>,
);

struct WelcomedClient {
    conn: Box<dyn ConformanceWsConn>,
    peer_id: String,
    role: PeerRole,
    peers: Vec<crate::PeerInfo>,
}

/// Runs the complete shared conformance suite against `driver`.
///
/// # Panics
///
/// Panics with the failing case name and diagnostic message if any conformance assertion fails.
pub fn run_all(driver: &dyn ConformanceDriver) {
    let cases: [ConformanceCase; 14] = [
        (
            "ws_auth_rejects_bad_token_wrong_protocol_version_and_non_hello_with_4401",
            ws_auth_rejects_bad_token_wrong_protocol_version_and_non_hello_with_4401,
        ),
        (
            "ws_auth_grants_host_editor_and_viewer_roles_in_welcome",
            ws_auth_grants_host_editor_and_viewer_roles_in_welcome,
        ),
        (
            "ws_sync_hydrates_editor_and_viewer_and_propagates_editor_and_host_edits",
            ws_sync_hydrates_editor_and_viewer_and_propagates_editor_and_host_edits,
        ),
        (
            "ws_viewer_is_blocked_on_sync_update_0x83_plaintext_0x03_and_routed_0x04",
            ws_viewer_is_blocked_on_sync_update_0x83_plaintext_0x03_and_routed_0x04,
        ),
        (
            "actor_viewer_blocked_0x83_does_not_exhaust_sync_step1_rate_limit",
            actor_viewer_blocked_0x83_does_not_exhaust_sync_step1_rate_limit,
        ),
        (
            "ws_control_unknown_oversized_and_plaintext_frames_are_dropped_safely",
            ws_control_unknown_oversized_and_plaintext_frames_are_dropped_safely,
        ),
        (
            "ws_text_and_ping_frames_keep_session_alive",
            ws_text_and_ping_frames_keep_session_alive,
        ),
        (
            "ws_peer_join_and_leave_emit_control_notifications",
            ws_peer_join_and_leave_emit_control_notifications,
        ),
        (
            "ws_room_close_notifies_peers_and_closes_with_4410",
            ws_room_close_notifies_peers_and_closes_with_4410,
        ),
        (
            "actor_awareness_wraps_with_origin_and_drops_spoofed_or_replayed_seq",
            actor_awareness_wraps_with_origin_and_drops_spoofed_or_replayed_seq,
        ),
        (
            "actor_routed_sync_step1_and_update_are_unwrapped_for_valid_roles",
            actor_routed_sync_step1_and_update_are_unwrapped_for_valid_roles,
        ),
        (
            "actor_rate_limits_cap_awareness_and_sync_bursts_per_peer",
            actor_rate_limits_cap_awareness_and_sync_bursts_per_peer,
        ),
        (
            "actor_slow_peer_on_broadcast_is_dropped_with_4008_and_peer_left",
            actor_slow_peer_on_broadcast_is_dropped_with_4008_and_peer_left,
        ),
        (
            "actor_slow_peer_on_sync_step2_is_dropped_with_4008_and_peer_left",
            actor_slow_peer_on_sync_step2_is_dropped_with_4008_and_peer_left,
        ),
    ];

    for (name, case) in cases {
        let outcome = case(driver);
        assert!(
            outcome.is_ok(),
            "conformance case '{name}' failed: {outcome:?}"
        );
    }
}

fn send_hello_and_expect_welcome(
    host: &dyn ConformanceWsHost,
    token: &str,
    name: &str,
) -> Result<WelcomedClient, String> {
    let mut conn = host.connect()?;
    let hello = encode_control_frame(&ControlMessage::ClientHello {
        protocol_version: PROTOCOL_VERSION,
        token: token.to_string(),
        display_name: name.to_string(),
        capabilities: Vec::new(),
    })
    .map_err(|e| format!("encode hello: {e}"))?;
    conn.send_binary(hello)?;
    let frame = conn
        .recv_binary(RECV_WAIT)
        .ok_or_else(|| "timed out waiting for Welcome".to_string())?;
    let DecodedFrame::Control(ControlMessage::Welcome {
        peer_id,
        role,
        color,
        room_id,
        peers,
        host_connected,
    }) = decode_frame(&frame, host.room_id(), None).map_err(|e| format!("decode welcome: {e}"))?
    else {
        return Err("expected ControlMessage::Welcome".to_string());
    };
    if room_id != host.room_id() {
        return Err(format!("Welcome room_id mismatch: {room_id}"));
    }
    if !host_connected {
        return Err("expected host_connected=true".to_string());
    }
    if !PEER_COLORS.contains(&color.as_str()) {
        return Err(format!("unexpected color: {color}"));
    }
    Ok(WelcomedClient {
        conn,
        peer_id,
        role,
        peers,
    })
}

fn hydrate_ws_peer(
    conn: &mut dyn ConformanceWsConn,
    room_id: &str,
    room_key: &RoomKey,
    nonces: &NonceGenerator,
    client_id: u32,
) -> Result<CollabDoc, String> {
    let doc = CollabDoc::with_client_id(client_id);
    let step1 = encode_data_frame(
        FRAME_SYNC_STEP1,
        room_id,
        &doc.encode_sync_step1(),
        Some(room_key),
        nonces,
    )
    .map_err(|e| format!("encode step1: {e}"))?;
    conn.send_binary(step1)?;

    for _ in 0..8 {
        let bytes = conn
            .recv_binary(RECV_WAIT)
            .ok_or_else(|| "timed out waiting for SyncStep2".to_string())?;
        if let Ok(DecodedFrame::SyncUpdate(step2)) = decode_frame(&bytes, room_id, Some(room_key)) {
            doc.apply_sync_update(&step2)
                .map_err(|e| format!("apply step2: {e}"))?;
            return Ok(doc);
        }
    }
    Err("did not receive SyncStep2 within 8 frames".to_string())
}

fn recv_matching_sync_text(
    conn: &mut dyn ConformanceWsConn,
    doc: &CollabDoc,
    room_id: &str,
    room_key: &RoomKey,
    expected_substr: &str,
) -> Result<(), String> {
    for _ in 0..16 {
        let Some(bytes) = conn.recv_binary(RECV_WAIT) else {
            break;
        };
        if let Ok(DecodedFrame::SyncUpdate(update)) = decode_frame(&bytes, room_id, Some(room_key))
        {
            let _ = doc.apply_sync_update(&update);
            if doc.dbml_text().contains(expected_substr) {
                return Ok(());
            }
        }
    }
    Err(format!(
        "peer doc never received '{expected_substr}', current: {:?}",
        doc.dbml_text()
    ))
}

fn expect_no_sync_update(
    conn: &mut dyn ConformanceWsConn,
    room_id: &str,
    room_key: &RoomKey,
) -> Result<(), String> {
    while let Some(bytes) = conn.recv_binary(QUIET_WAIT) {
        if matches!(
            decode_frame(&bytes, room_id, Some(room_key)),
            Ok(DecodedFrame::SyncUpdate(_))
        ) {
            return Err("unexpected SyncUpdate received".to_string());
        }
    }
    Ok(())
}

fn ws_auth_rejects_bad_token_wrong_protocol_version_and_non_hello_with_4401(
    driver: &dyn ConformanceDriver,
) -> Result<(), String> {
    let host = driver.start_ws_host("Table t { id int }\n", &SidecarLayoutSnapshot::default())?;

    // 1. Invalid token
    let mut c1 = host.connect()?;
    let bad_tok = encode_control_frame(&ControlMessage::ClientHello {
        protocol_version: PROTOCOL_VERSION,
        token: "invalid-token".into(),
        display_name: "Mallory".into(),
        capabilities: Vec::new(),
    })
    .map_err(|e| e.to_string())?;
    c1.send_binary(bad_tok)?;
    if c1.recv_close_code(RECV_WAIT) != Some(WS_CLOSE_UNAUTHORIZED) {
        return Err("wrong token did not close with 4401".to_string());
    }

    // 2. Wrong protocol version
    let mut c2 = host.connect()?;
    let bad_ver = encode_control_frame(&ControlMessage::ClientHello {
        protocol_version: PROTOCOL_VERSION + 1,
        token: host.editor_token().to_string(),
        display_name: "OldClient".into(),
        capabilities: Vec::new(),
    })
    .map_err(|e| e.to_string())?;
    c2.send_binary(bad_ver)?;
    if c2.recv_close_code(RECV_WAIT) != Some(WS_CLOSE_UNAUTHORIZED) {
        return Err("wrong protocol_version did not close with 4401".to_string());
    }

    // 3. Non-ClientHello control message
    let mut c3 = host.connect()?;
    let non_hello =
        encode_control_frame(&ControlMessage::HostDisconnected).map_err(|e| e.to_string())?;
    c3.send_binary(non_hello)?;
    if c3.recv_close_code(RECV_WAIT) != Some(WS_CLOSE_UNAUTHORIZED) {
        return Err("non-ClientHello control did not close with 4401".to_string());
    }

    // 4. Text WS frame instead of binary ClientHello
    let mut c4 = host.connect()?;
    c4.send_text("hello")?;
    if c4.recv_close_code(RECV_WAIT) != Some(WS_CLOSE_UNAUTHORIZED) {
        return Err("text handshake did not close with 4401".to_string());
    }

    host.stop_room("done");
    Ok(())
}

fn ws_auth_grants_host_editor_and_viewer_roles_in_welcome(
    driver: &dyn ConformanceDriver,
) -> Result<(), String> {
    let host = driver.start_ws_host("Table t { id int }\n", &SidecarLayoutSnapshot::default())?;

    let c_host = send_hello_and_expect_welcome(host.as_ref(), host.host_token(), "HostPeer")?;
    let c_ed = send_hello_and_expect_welcome(host.as_ref(), host.editor_token(), "Alice")?;
    let c_vw = send_hello_and_expect_welcome(host.as_ref(), host.viewer_token(), "Bob")?;

    if c_host.role != PeerRole::Host
        || c_ed.role != PeerRole::Editor
        || c_vw.role != PeerRole::Viewer
    {
        return Err("granted role mismatch".to_string());
    }
    if c_host.peer_id == c_ed.peer_id
        || c_ed.peer_id == c_vw.peer_id
        || c_host.peer_id == c_vw.peer_id
    {
        return Err("peer_ids are not unique".to_string());
    }
    if !c_ed.peers.iter().any(|p| p.peer_id == c_host.peer_id) {
        return Err("editor Welcome missing earlier host peer".to_string());
    }
    if !c_vw.peers.iter().any(|p| p.peer_id == c_ed.peer_id) {
        return Err("viewer Welcome missing earlier editor peer".to_string());
    }

    host.stop_room("done");
    Ok(())
}

fn ws_sync_hydrates_editor_and_viewer_and_propagates_editor_and_host_edits(
    driver: &dyn ConformanceDriver,
) -> Result<(), String> {
    let initial = "Table users {\n  id int [pk]\n}\n";
    let host = driver.start_ws_host(initial, &SidecarLayoutSnapshot::default())?;
    let nonces = NonceGenerator::new().map_err(|e| e.to_string())?;

    let mut c_host =
        send_hello_and_expect_welcome(host.as_ref(), host.host_token(), "HostPeer")?.conn;
    let mut c_ed = send_hello_and_expect_welcome(host.as_ref(), host.editor_token(), "Alice")?.conn;
    let mut c_vw = send_hello_and_expect_welcome(host.as_ref(), host.viewer_token(), "Bob")?.conn;

    let doc_host = hydrate_ws_peer(
        c_host.as_mut(),
        host.room_id(),
        host.room_key(),
        &nonces,
        10,
    )?;
    let doc_ed = hydrate_ws_peer(c_ed.as_mut(), host.room_id(), host.room_key(), &nonces, 11)?;
    let doc_vw = hydrate_ws_peer(c_vw.as_mut(), host.room_id(), host.room_key(), &nonces, 12)?;

    if doc_ed.dbml_text() != initial || doc_vw.dbml_text() != initial {
        return Err("initial hydration text mismatch".to_string());
    }

    // Editor edit propagates to Viewer and Host peer
    let ed_update = doc_ed.apply_text_patch(0, 0, "// from-editor\n", ORIGIN_LOCAL);
    let ed_frame = encode_data_frame(
        FRAME_SYNC_UPDATE,
        host.room_id(),
        &ed_update,
        Some(host.room_key()),
        &nonces,
    )
    .map_err(|e| e.to_string())?;
    c_ed.send_binary(ed_frame)?;
    recv_matching_sync_text(
        c_vw.as_mut(),
        &doc_vw,
        host.room_id(),
        host.room_key(),
        "// from-editor",
    )?;
    recv_matching_sync_text(
        c_host.as_mut(),
        &doc_host,
        host.room_id(),
        host.room_key(),
        "// from-editor",
    )?;

    // Host-role peer edit propagates to Editor and Viewer
    let host_update = doc_host.apply_text_patch(0, 0, "// from-host\n", ORIGIN_LOCAL);
    let host_frame = encode_data_frame(
        FRAME_SYNC_UPDATE,
        host.room_id(),
        &host_update,
        Some(host.room_key()),
        &nonces,
    )
    .map_err(|e| e.to_string())?;
    c_host.send_binary(host_frame)?;
    recv_matching_sync_text(
        c_ed.as_mut(),
        &doc_ed,
        host.room_id(),
        host.room_key(),
        "// from-host",
    )?;
    recv_matching_sync_text(
        c_vw.as_mut(),
        &doc_vw,
        host.room_id(),
        host.room_key(),
        "// from-host",
    )?;

    host.stop_room("done");
    Ok(())
}

fn ws_viewer_is_blocked_on_sync_update_0x83_plaintext_0x03_and_routed_0x04(
    driver: &dyn ConformanceDriver,
) -> Result<(), String> {
    let initial = "Table users {\n  id int [pk]\n}\n";
    let host = driver.start_ws_host(initial, &SidecarLayoutSnapshot::default())?;
    let nonces = NonceGenerator::new().map_err(|e| e.to_string())?;

    let ed = send_hello_and_expect_welcome(host.as_ref(), host.editor_token(), "Alice")?;
    let mut c_ed = ed.conn;
    let ed_id = ed.peer_id;
    let mut c_vw = send_hello_and_expect_welcome(host.as_ref(), host.viewer_token(), "Bob")?.conn;

    let doc_ed = hydrate_ws_peer(c_ed.as_mut(), host.room_id(), host.room_key(), &nonces, 21)?;
    let doc_vw = hydrate_ws_peer(c_vw.as_mut(), host.room_id(), host.room_key(), &nonces, 22)?;
    // Drain PeerJoined from c_ed
    while c_ed.recv_binary(QUIET_WAIT).is_some() {}

    let hack = doc_vw.apply_text_patch(0, 0, "// VIEWER_HACK\n", ORIGIN_LOCAL);
    let enc_0x83 = encode_data_frame(
        FRAME_SYNC_UPDATE,
        host.room_id(),
        &hack,
        Some(host.room_key()),
        &nonces,
    )
    .map_err(|e| e.to_string())?;
    let plain_0x03 = encode_data_frame(FRAME_SYNC_UPDATE, host.room_id(), &hack, None, &nonces)
        .map_err(|e| e.to_string())?;
    let routed_0x83 = encode_routed_frame(&ed_id, &enc_0x83).map_err(|e| e.to_string())?;

    c_vw.send_binary(enc_0x83)?;
    c_vw.send_binary(plain_0x03)?;
    c_vw.send_binary(routed_0x83)?;

    expect_no_sync_update(c_ed.as_mut(), host.room_id(), host.room_key())?;

    // Verify Host doc remains untouched by hydrating a third peer
    let mut c_check =
        send_hello_and_expect_welcome(host.as_ref(), host.viewer_token(), "Check")?.conn;
    let doc_check = hydrate_ws_peer(
        c_check.as_mut(),
        host.room_id(),
        host.room_key(),
        &nonces,
        23,
    )?;
    if doc_check.dbml_text() != initial || doc_ed.dbml_text().contains("VIEWER_HACK") {
        return Err("Viewer mutation leaked into Host state".to_string());
    }

    host.stop_room("done");
    Ok(())
}

fn actor_viewer_blocked_0x83_does_not_exhaust_sync_step1_rate_limit(
    driver: &dyn ConformanceDriver,
) -> Result<(), String> {
    let key = RoomKey::from_bytes([7; 32]);
    let nonces = NonceGenerator::new().map_err(|e| e.to_string())?;
    let room_id = "conf-viewer-budget";
    let mut host = driver.start_actor_host(room_id, "Table a {}\n", key.clone())?;

    let (vw, mut vw_peer) = host.join(PeerRole::Viewer, "Bob", ACTOR_NORMAL_QUEUE)?;
    vw_peer.drain_frames();

    let doc = CollabDoc::with_client_id(31);
    let hack = doc.apply_text_patch(0, 0, "// HACK\n", ORIGIN_LOCAL);
    for _ in 0..(MAX_SYNC_PER_SEC + BURST_EXTRA) {
        let frame = encode_data_frame(FRAME_SYNC_UPDATE, room_id, &hack, Some(&key), &nonces)
            .map_err(|e| e.to_string())?;
        host.inbound(&vw.peer_info.peer_id, frame);
    }

    let step1 = encode_data_frame(
        FRAME_SYNC_STEP1,
        room_id,
        &doc.encode_sync_step1(),
        Some(&key),
        &nonces,
    )
    .map_err(|e| e.to_string())?;
    host.inbound(&vw.peer_info.peer_id, step1);

    let Some(OutboundFrame::Binary { bytes, .. }) = vw_peer.recv_frame(RECV_WAIT) else {
        return Err("Viewer SyncStep1 failed after blocked 0x83 frames".to_string());
    };
    if !matches!(
        decode_frame(&bytes, room_id, Some(&key)),
        Ok(DecodedFrame::SyncUpdate(_))
    ) {
        return Err("expected SyncStep2 response for Viewer".to_string());
    }
    Ok(())
}

fn ws_control_unknown_oversized_and_plaintext_frames_are_dropped_safely(
    driver: &dyn ConformanceDriver,
) -> Result<(), String> {
    let host = driver.start_ws_host("Table t { id int }\n", &SidecarLayoutSnapshot::default())?;
    let nonces = NonceGenerator::new().map_err(|e| e.to_string())?;

    let mut c_ed = send_hello_and_expect_welcome(host.as_ref(), host.editor_token(), "Alice")?.conn;
    let mut c_vw = send_hello_and_expect_welcome(host.as_ref(), host.viewer_token(), "Bob")?.conn;
    while c_vw.recv_binary(QUIET_WAIT).is_some() {}

    // Post-hello Control frame
    let ctrl =
        encode_control_frame(&ControlMessage::HostDisconnected).map_err(|e| e.to_string())?;
    c_ed.send_binary(ctrl)?;
    // Unknown tag
    c_ed.send_binary(vec![0x7f, 0x01, 0x02])?;
    // Oversized awareness
    let mut big_aw = vec![FRAME_AWARENESS];
    big_aw.resize(MAX_AWARENESS_FRAME_BYTES + 1, 0);
    c_ed.send_binary(big_aw)?;
    // Plaintext SyncUpdate while E2EE active
    let plain_upd = encode_data_frame(
        FRAME_SYNC_UPDATE,
        host.room_id(),
        &CollabDoc::with_client_id(1).apply_text_patch(0, 0, "x", ORIGIN_LOCAL),
        None,
        &nonces,
    )
    .map_err(|e| e.to_string())?;
    c_ed.send_binary(plain_upd)?;

    if c_vw.recv_binary(QUIET_WAIT).is_some() {
        return Err("invalid frame leaked to other peer".to_string());
    }

    // Session stays alive and responds to valid SyncStep1
    let _ = hydrate_ws_peer(c_ed.as_mut(), host.room_id(), host.room_key(), &nonces, 40)?;
    host.stop_room("done");
    Ok(())
}

fn ws_text_and_ping_frames_keep_session_alive(
    driver: &dyn ConformanceDriver,
) -> Result<(), String> {
    let host = driver.start_ws_host("Table t {}\n", &SidecarLayoutSnapshot::default())?;
    let nonces = NonceGenerator::new().map_err(|e| e.to_string())?;
    let mut c_ed = send_hello_and_expect_welcome(host.as_ref(), host.editor_token(), "Alice")?.conn;

    c_ed.send_text("ignore me")?;
    let _ = hydrate_ws_peer(c_ed.as_mut(), host.room_id(), host.room_key(), &nonces, 41)?;
    host.stop_room("done");
    Ok(())
}

fn ws_peer_join_and_leave_emit_control_notifications(
    driver: &dyn ConformanceDriver,
) -> Result<(), String> {
    let host = driver.start_ws_host("Table t {}\n", &SidecarLayoutSnapshot::default())?;

    let alice = send_hello_and_expect_welcome(host.as_ref(), host.editor_token(), "Alice")?;
    let mut c_alice = alice.conn;
    let alice_id = alice.peer_id;
    let bob = send_hello_and_expect_welcome(host.as_ref(), host.viewer_token(), "Bob")?;
    let c_bob = bob.conn;
    let bob_id = bob.peer_id;
    let bob_peers = bob.peers;

    if !bob_peers.iter().any(|p| p.peer_id == alice_id) {
        return Err("Bob Welcome missing Alice".to_string());
    }

    let joined_frame = c_alice
        .recv_binary(RECV_WAIT)
        .ok_or_else(|| "Alice missed PeerJoined".to_string())?;
    if !matches!(
        decode_frame(&joined_frame, host.room_id(), None),
        Ok(DecodedFrame::Control(ControlMessage::PeerJoined { peer })) if peer.peer_id == bob_id
    ) {
        return Err("expected PeerJoined for Bob".to_string());
    }

    drop(c_bob);
    let left_frame = c_alice
        .recv_binary(RECV_WAIT)
        .ok_or_else(|| "Alice missed PeerLeft".to_string())?;
    if !matches!(
        decode_frame(&left_frame, host.room_id(), None),
        Ok(DecodedFrame::Control(ControlMessage::PeerLeft { peer_id })) if peer_id == bob_id
    ) {
        return Err("expected PeerLeft for Bob".to_string());
    }

    host.stop_room("done");
    Ok(())
}

fn ws_room_close_notifies_peers_and_closes_with_4410(
    driver: &dyn ConformanceDriver,
) -> Result<(), String> {
    let host = driver.start_ws_host("Table t {}\n", &SidecarLayoutSnapshot::default())?;
    let mut c_alice =
        send_hello_and_expect_welcome(host.as_ref(), host.editor_token(), "Alice")?.conn;

    host.stop_room("session complete");

    let mut saw_room_closed = false;
    while let Some(frame) = c_alice.recv_binary(RECV_WAIT) {
        if matches!(
            decode_frame(&frame, host.room_id(), None),
            Ok(DecodedFrame::Control(ControlMessage::RoomClosed { .. }))
        ) {
            saw_room_closed = true;
            break;
        }
    }
    if !saw_room_closed {
        return Err("did not receive ControlMessage::RoomClosed".to_string());
    }
    if c_alice.recv_close_code(RECV_WAIT) != Some(WS_CLOSE_ROOM_CLOSED) {
        return Err("did not receive close code 4410".to_string());
    }
    Ok(())
}

fn make_awareness_frame(
    room_id: &str,
    key: &RoomKey,
    nonces: &NonceGenerator,
    peer_id: &str,
    seq: u64,
) -> Result<Vec<u8>, String> {
    let aw = PeerAwareness {
        peer_id: peer_id.to_string(),
        display_name: "Alice".into(),
        color: PEER_COLORS[0].into(),
        role: PeerRole::Editor,
        seq,
        cursor: None,
        selected_table: None,
        dragging_table: None,
        viewport: None,
    };
    encode_awareness_frame(&aw, room_id, Some(key), nonces).map_err(|e| e.to_string())
}

fn actor_awareness_wraps_with_origin_and_drops_spoofed_or_replayed_seq(
    driver: &dyn ConformanceDriver,
) -> Result<(), String> {
    let key = RoomKey::from_bytes([8; 32]);
    let nonces = NonceGenerator::new().map_err(|e| e.to_string())?;
    let room_id = "conf-awareness";
    let mut host = driver.start_actor_host(room_id, "Table a {}\n", key.clone())?;

    let (alice, _alice_peer) = host.join(PeerRole::Editor, "Alice", ACTOR_NORMAL_QUEUE)?;
    let (bob, mut bob_peer) = host.join(PeerRole::Viewer, "Bob", ACTOR_NORMAL_QUEUE)?;
    bob_peer.drain_frames();

    // Spoofed peer_id dropped
    let spoof = make_awareness_frame(room_id, &key, &nonces, &bob.peer_info.peer_id, 1)?;
    host.inbound(&alice.peer_info.peer_id, spoof);
    if bob_peer.recv_frame(QUIET_WAIT).is_some() {
        return Err("spoofed awareness was forwarded".to_string());
    }

    // Genuine seq 1 accepted and wrapped with Alice's origin
    let seq1 = make_awareness_frame(room_id, &key, &nonces, &alice.peer_info.peer_id, 1)?;
    host.inbound(&alice.peer_info.peer_id, seq1.clone());
    let Some(OutboundFrame::Binary { bytes, .. }) = bob_peer.recv_frame(RECV_WAIT) else {
        return Err("genuine awareness seq 1 not forwarded".to_string());
    };
    let (origin, inner) = decode_routed_frame(&bytes).map_err(|e| e.to_string())?;
    if origin != alice.peer_info.peer_id || inner != seq1.as_slice() {
        return Err("awareness routed origin/payload mismatch".to_string());
    }

    // Replayed seq 1 and stale seq 0 dropped
    host.inbound(
        &alice.peer_info.peer_id,
        make_awareness_frame(room_id, &key, &nonces, &alice.peer_info.peer_id, 1)?,
    );
    host.inbound(
        &alice.peer_info.peer_id,
        make_awareness_frame(room_id, &key, &nonces, &alice.peer_info.peer_id, 0)?,
    );
    if bob_peer.recv_frame(QUIET_WAIT).is_some() {
        return Err("replayed awareness seq was forwarded".to_string());
    }

    // Strictly higher seq 2 accepted
    let seq2 = make_awareness_frame(room_id, &key, &nonces, &alice.peer_info.peer_id, 2)?;
    host.inbound(&alice.peer_info.peer_id, seq2.clone());
    let Some(OutboundFrame::Binary { bytes, .. }) = bob_peer.recv_frame(RECV_WAIT) else {
        return Err("awareness seq 2 not forwarded".to_string());
    };
    let (origin2, inner2) = decode_routed_frame(&bytes).map_err(|e| e.to_string())?;
    if origin2 != alice.peer_info.peer_id || inner2 != seq2.as_slice() {
        return Err("awareness seq 2 routed origin/payload mismatch".to_string());
    }

    Ok(())
}

fn actor_routed_sync_step1_and_update_are_unwrapped_for_valid_roles(
    driver: &dyn ConformanceDriver,
) -> Result<(), String> {
    let key = RoomKey::from_bytes([9; 32]);
    let nonces = NonceGenerator::new().map_err(|e| e.to_string())?;
    let room_id = "conf-routed";
    let mut host = driver.start_actor_host(room_id, "Table a {}\n", key.clone())?;

    let (alice, mut alice_peer) = host.join(PeerRole::Editor, "Alice", ACTOR_NORMAL_QUEUE)?;
    let (bob, mut bob_peer) = host.join(PeerRole::Viewer, "Bob", ACTOR_NORMAL_QUEUE)?;
    alice_peer.drain_frames();
    bob_peer.drain_frames();

    // Viewer sends routed SyncStep1 -> Host unwraps and replies with SyncStep2
    let vw_doc = CollabDoc::with_client_id(51);
    let step1 = encode_data_frame(
        FRAME_SYNC_STEP1,
        room_id,
        &vw_doc.encode_sync_step1(),
        Some(&key),
        &nonces,
    )
    .map_err(|e| e.to_string())?;
    let routed_step1 =
        encode_routed_frame(&alice.peer_info.peer_id, &step1).map_err(|e| e.to_string())?;
    host.inbound(&bob.peer_info.peer_id, routed_step1);
    let Some(OutboundFrame::Binary { bytes, .. }) = bob_peer.recv_frame(RECV_WAIT) else {
        return Err("Viewer routed SyncStep1 did not yield SyncStep2".to_string());
    };
    if !matches!(
        decode_frame(&bytes, room_id, Some(&key)),
        Ok(DecodedFrame::SyncUpdate(_))
    ) {
        return Err("expected SyncStep2 response".to_string());
    }

    // Viewer sends routed SyncUpdate -> blocked!
    let bad_upd = vw_doc.apply_text_patch(0, 0, "// BAD\n", ORIGIN_LOCAL);
    let bad_frame = encode_data_frame(FRAME_SYNC_UPDATE, room_id, &bad_upd, Some(&key), &nonces)
        .map_err(|e| e.to_string())?;
    let routed_bad =
        encode_routed_frame(&alice.peer_info.peer_id, &bad_frame).map_err(|e| e.to_string())?;
    host.inbound(&bob.peer_info.peer_id, routed_bad);
    if alice_peer.recv_frame(QUIET_WAIT).is_some() {
        return Err("Viewer routed SyncUpdate leaked".to_string());
    }

    // Malformed FRAME_ROUTED -> dropped!
    host.inbound(&alice.peer_info.peer_id, vec![FRAME_ROUTED, 0x05, b'a']);
    if bob_peer.recv_frame(QUIET_WAIT).is_some() {
        return Err("malformed FRAME_ROUTED caused outbound traffic".to_string());
    }

    // Editor sends routed SyncUpdate -> unwrapped, applied, and broadcast to Viewer!
    let ed_doc = CollabDoc::with_client_id(52);
    let good_upd = ed_doc.apply_text_patch(0, 0, "// OK\n", ORIGIN_LOCAL);
    let good_frame = encode_data_frame(FRAME_SYNC_UPDATE, room_id, &good_upd, Some(&key), &nonces)
        .map_err(|e| e.to_string())?;
    let routed_good =
        encode_routed_frame(&bob.peer_info.peer_id, &good_frame).map_err(|e| e.to_string())?;
    host.inbound(&alice.peer_info.peer_id, routed_good);
    let Some(OutboundFrame::Binary { bytes, .. }) = bob_peer.recv_frame(RECV_WAIT) else {
        return Err("Editor routed SyncUpdate was not broadcast".to_string());
    };
    if !matches!(
        decode_frame(&bytes, room_id, Some(&key)),
        Ok(DecodedFrame::SyncUpdate(_))
    ) {
        return Err("expected SyncUpdate broadcast".to_string());
    }
    if !host.doc_text().contains("// OK") {
        return Err("Host doc did not apply routed Editor SyncUpdate".to_string());
    }

    Ok(())
}

fn actor_rate_limits_cap_awareness_and_sync_bursts_per_peer(
    driver: &dyn ConformanceDriver,
) -> Result<(), String> {
    let key = RoomKey::from_bytes([10; 32]);
    let nonces = NonceGenerator::new().map_err(|e| e.to_string())?;
    let room_id = "conf-ratelimit";
    let mut host = driver.start_actor_host(room_id, "Table a {}\n", key.clone())?;

    let (alice, mut alice_peer) = host.join(PeerRole::Editor, "Alice", ACTOR_NORMAL_QUEUE)?;
    let (_bob, mut bob_peer) = host.join(PeerRole::Viewer, "Bob", ACTOR_NORMAL_QUEUE)?;
    alice_peer.drain_frames();
    bob_peer.drain_frames();

    // Awareness burst
    for seq in 1..=u64::from(MAX_AWARENESS_PER_SEC + BURST_EXTRA) {
        let frame = make_awareness_frame(room_id, &key, &nonces, &alice.peer_info.peer_id, seq)?;
        host.inbound(&alice.peer_info.peer_id, frame);
    }
    // Sync barrier via peer_count ensures actor processed all preceding messages
    let _ = host.peer_count();
    let mut aw_count = 0usize;
    while let Some(frame) = bob_peer.recv_frame(QUIET_WAIT) {
        if matches!(frame, OutboundFrame::Binary { .. }) {
            aw_count += 1;
        }
    }
    if aw_count == 0 || aw_count > MAX_AWARENESS_PER_SEC as usize {
        return Err(format!(
            "awareness burst count {aw_count} outside 1..={MAX_AWARENESS_PER_SEC}"
        ));
    }

    // Sync burst
    let doc = CollabDoc::with_client_id(60);
    for _ in 0..(MAX_SYNC_PER_SEC + BURST_EXTRA) {
        let step1 = encode_data_frame(
            FRAME_SYNC_STEP1,
            room_id,
            &doc.encode_sync_step1(),
            Some(&key),
            &nonces,
        )
        .map_err(|e| e.to_string())?;
        host.inbound(&alice.peer_info.peer_id, step1);
    }
    let _ = host.peer_count();
    let mut sync_count = 0usize;
    while let Some(frame) = alice_peer.recv_frame(QUIET_WAIT) {
        if matches!(frame, OutboundFrame::Binary { .. }) {
            sync_count += 1;
        }
    }
    if sync_count == 0 || sync_count > MAX_SYNC_PER_SEC as usize {
        return Err(format!(
            "sync burst count {sync_count} outside 1..={MAX_SYNC_PER_SEC}"
        ));
    }

    Ok(())
}

fn actor_slow_peer_on_broadcast_is_dropped_with_4008_and_peer_left(
    driver: &dyn ConformanceDriver,
) -> Result<(), String> {
    let key = RoomKey::from_bytes([11; 32]);
    let nonces = NonceGenerator::new().map_err(|e| e.to_string())?;
    let room_id = "conf-slow-bcast";
    let mut host = driver.start_actor_host(room_id, "Table a {}\n", key.clone())?;

    let (alice, mut alice_peer) = host.join(PeerRole::Editor, "Alice", ACTOR_NORMAL_QUEUE)?;
    let (slow, mut slow_peer) = host.join(PeerRole::Editor, "SlowBob", SLOW_BROADCAST_QUEUE)?;
    alice_peer.drain_frames();
    slow_peer.drain_frames();

    let ed_doc = CollabDoc::with_client_id(70);
    for i in 0..SLOW_BROADCAST_COUNT {
        let upd = ed_doc.apply_text_patch(0, 0, &format!("// {i}\n"), ORIGIN_LOCAL);
        let frame = encode_data_frame(FRAME_SYNC_UPDATE, room_id, &upd, Some(&key), &nonces)
            .map_err(|e| e.to_string())?;
        host.inbound(&alice.peer_info.peer_id, frame);
    }

    if host.contains_peer(&slow.peer_info.peer_id) || host.peer_count() != 1 {
        return Err("slow peer was not removed from peer table".to_string());
    }

    let mut close_code = None;
    let mut binaries = 0usize;
    while let Some(frame) = slow_peer.recv_frame(RECV_WAIT) {
        match frame {
            OutboundFrame::Binary { .. } => binaries += 1,
            OutboundFrame::Close { code, .. } => {
                close_code = Some(code);
                break;
            }
        }
    }
    if binaries != SLOW_BROADCAST_QUEUE {
        return Err(format!(
            "expected {SLOW_BROADCAST_QUEUE} queued frames before Close, got {binaries}"
        ));
    }
    if close_code != Some(WS_CLOSE_SLOW_CONSUMER) {
        return Err(format!("expected Close(4008), got {close_code:?}"));
    }

    let mut saw_left = false;
    while let Some(frame) = alice_peer.recv_frame(QUIET_WAIT) {
        if let OutboundFrame::Binary { bytes, .. } = frame
            && matches!(
                decode_frame(&bytes, room_id, None),
                Ok(DecodedFrame::Control(ControlMessage::PeerLeft { peer_id }))
                    if peer_id == slow.peer_info.peer_id
            )
        {
            saw_left = true;
            break;
        }
    }
    if !saw_left {
        return Err("remaining peer did not receive PeerLeft for slow peer".to_string());
    }
    Ok(())
}

fn actor_slow_peer_on_sync_step2_is_dropped_with_4008_and_peer_left(
    driver: &dyn ConformanceDriver,
) -> Result<(), String> {
    let key = RoomKey::from_bytes([12; 32]);
    let nonces = NonceGenerator::new().map_err(|e| e.to_string())?;
    let room_id = "conf-slow-step2";
    let mut host = driver.start_actor_host(room_id, "Table a {}\n", key.clone())?;

    let (_alice, mut alice_peer) = host.join(PeerRole::Editor, "Alice", ACTOR_NORMAL_QUEUE)?;
    let (slow, mut slow_peer) = host.join(PeerRole::Editor, "SlowBob", SLOW_STEP2_QUEUE)?;
    alice_peer.drain_frames();
    slow_peer.drain_frames();

    // Saturate SlowBob's 1-slot queue so SyncStep2 fails
    slow_peer.try_fill_one(OutboundFrame::Close {
        code: 1000,
        reason: "filler",
    })?;

    let step1 = encode_data_frame(
        FRAME_SYNC_STEP1,
        room_id,
        &CollabDoc::with_client_id(80).encode_sync_step1(),
        Some(&key),
        &nonces,
    )
    .map_err(|e| e.to_string())?;
    host.inbound(&slow.peer_info.peer_id, step1);

    if host.contains_peer(&slow.peer_info.peer_id) || host.peer_count() != 1 {
        return Err("slow peer on SyncStep2 was not removed".to_string());
    }

    let mut saw_4008 = false;
    while let Some(frame) = slow_peer.recv_frame(RECV_WAIT) {
        if let OutboundFrame::Close {
            code: WS_CLOSE_SLOW_CONSUMER,
            ..
        } = frame
        {
            saw_4008 = true;
            break;
        }
    }
    if !saw_4008 {
        return Err("slow peer did not receive Close(4008) on SyncStep2 overflow".to_string());
    }

    let mut saw_left = false;
    while let Some(frame) = alice_peer.recv_frame(QUIET_WAIT) {
        if let OutboundFrame::Binary { bytes, .. } = frame
            && matches!(
                decode_frame(&bytes, room_id, None),
                Ok(DecodedFrame::Control(ControlMessage::PeerLeft { peer_id }))
                    if peer_id == slow.peer_info.peer_id
            )
        {
            saw_left = true;
            break;
        }
    }
    if !saw_left {
        return Err("remaining peer did not receive PeerLeft on SyncStep2 overflow".to_string());
    }

    Ok(())
}
