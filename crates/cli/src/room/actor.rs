//! Single-owner Tokio Room Actors for local Host rooms and stateless E2EE Relay rooms.
//!
//! Policy, role enforcement, routing, rate limiting, and slow-consumer backpressure are delegated
//! to the shared sans-IO [`CollabHub`]. No locks are ever held across `.await`.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use collab::constants::{
    CAP_P2P_V1, FRAME_ENCRYPTED_FLAG, FRAME_SIGNAL, FRAME_SIGNAL_ENCRYPTED, HOST_FLUSH_DEBOUNCE_MS,
    HOST_PEER_ID, MAX_SIGNAL_FRAME_BYTES, RTC_SHUTDOWN_GRACE_MS, SIGNAL_RATE_PER_SEC,
};
use collab::hub::{
    CollabHub, HostHubConfig, HubEvent, JoinRequest, OutboundFrame as HubOutbound, PeerSink,
    RateWindow, SinkError, split_routed,
};
use collab::signal::{decode_signal_frame, encode_signal_frame};
use collab::{CollabDoc, NonceGenerator, RoomKey, encode_routed_frame};
use collab_rtc::{HostRtcConfig, HostRtcEvent, HostRtcHandle, RtcHostAcceptor, RtcWriter};
use tokio::sync::mpsc;

use crate::constants::{
    DEFAULT_HOST_DISPLAY_NAME, RTC_SHUTDOWN_JOIN_SLACK_MS, SLOW_CONSUMER_CLOSE_TIMEOUT_MS,
};
use crate::room::{HostP2pConfig, HostPersistence, OutboundFrame, RoomCommand};
use crate::state::{atomic_write, compute_hash};

/// Non-blocking adapter bridging `collab::hub::PeerSink` onto a peer's bounded Tokio writer.
pub(crate) struct CliPeerSink(pub(crate) mpsc::Sender<OutboundFrame>);

impl PeerSink for CliPeerSink {
    fn try_send(&mut self, frame: HubOutbound) -> Result<(), SinkError> {
        let msg = match frame {
            HubOutbound::Binary { bytes, .. } => OutboundFrame::Binary(bytes),
            HubOutbound::Close { code, reason } => OutboundFrame::Close { code, reason },
        };
        self.0.try_send(msg).map_err(|err| match err {
            mpsc::error::TrySendError::Full(_) => SinkError::Full,
            mpsc::error::TrySendError::Closed(_) => SinkError::Closed,
        })
    }
}

/// Runs a single-owner Host Room Actor owning `CollabDoc`, `RoomKey`, and debounced disk flushes
/// (default non-P2P mode, D15).
pub async fn run_host_room_actor(
    room_id: String,
    doc: CollabDoc,
    room_key: RoomKey,
    nonces: NonceGenerator,
    persistence: HostPersistence,
    rx: mpsc::Receiver<RoomCommand>,
) {
    run_host_room_actor_with_p2p(room_id, doc, room_key, nonces, persistence, None, rx).await;
}

struct HostP2pRuntime {
    handle: HostRtcHandle,
    events_rx: Option<mpsc::Receiver<HostRtcEvent>>,
    task: tokio::task::JoinHandle<()>,
}

async fn init_host_p2p_runtime(
    room_id: String,
    p2p_config: Option<HostP2pConfig>,
) -> (HostHubConfig, Option<HostP2pRuntime>) {
    let Some(cfg) = p2p_config else {
        return (HostHubConfig::cli(room_id), None);
    };
    let rtc_cfg =
        HostRtcConfig::new(room_id.clone(), Some(cfg.identity)).with_stun_servers(cfg.stun_servers);
    match RtcHostAcceptor::bind(rtc_cfg).await {
        Ok(acceptor) => {
            let (handle, events_rx, task) = acceptor.split();
            let display_name = cfg
                .host_display_name
                .as_deref()
                .unwrap_or(DEFAULT_HOST_DISPLAY_NAME);
            let mut hub_cfg = HostHubConfig::desktop(room_id, display_name);
            if let Some(ref mut participant) = hub_cfg.host_participant {
                participant.capabilities = vec![CAP_P2P_V1.to_string()];
            }
            (
                hub_cfg,
                Some(HostP2pRuntime {
                    handle,
                    events_rx: Some(events_rx),
                    task,
                }),
            )
        }
        Err(err) => {
            tracing::warn!(
                %room_id,
                ?err,
                "failed to bind P2P UDP socket; continuing in WS-only mode"
            );
            (HostHubConfig::cli(room_id), None)
        }
    }
}

/// Runs a single-owner Host Room Actor with optional opt-in P2P WebRTC (`RtcHostAcceptor`).
///
/// When `p2p_config` is `None` (D15 default), no UDP socket is bound, `CAP_P2P_V1` is never
/// advertised, and behavior is identical to v0.6.
pub async fn run_host_room_actor_with_p2p(
    room_id: String,
    doc: CollabDoc,
    room_key: RoomKey,
    nonces: NonceGenerator,
    persistence: HostPersistence,
    p2p_config: Option<HostP2pConfig>,
    mut rx: mpsc::Receiver<RoomCommand>,
) {
    let (host_hub_cfg, mut p2p) = init_host_p2p_runtime(room_id, p2p_config).await;
    // O arquivo começa igual ao documento da sala: só uma gravação diferente disso é do dono.
    persistence
        .recent_hashes
        .mark_synced(compute_hash(&doc.dbml_text()));
    let mut hub: CollabHub<CliPeerSink, RtcWriter> =
        CollabHub::new_host(host_hub_cfg, doc, room_key, nonces, Instant::now());
    let mut signal_limiters: HashMap<String, RateWindow> = HashMap::new();
    let mut dirty = false;
    let mut flush_deadline: Option<tokio::time::Instant> = None;

    loop {
        let rtc_active = p2p.as_ref().is_some_and(|rt| rt.events_rx.is_some());
        tokio::select! {
            cmd = rx.recv() => {
                let Some(cmd) = cmd else { break };
                let rtc_handle = p2p.as_ref().map(|rt| &rt.handle);
                match cmd {
                    RoomCommand::CloseRoom { reason } => {
                        if dirty && let Some(doc) = hub.doc() {
                            flush_host_to_disk(doc, &persistence).await;
                        }
                        dispatch_events(hub.close_room(&reason, Instant::now()), rtc_handle);
                        break;
                    }
                    RoomCommand::ExternalSourceUpdate { source } => {
                        dispatch_events(hub.apply_external_source(&source, Instant::now()), rtc_handle);
                    }
                    RoomCommand::LeavePeer { peer_id } => {
                        signal_limiters.remove(&peer_id);
                        dispatch_events(hub.leave_peer(&peer_id, Instant::now()), rtc_handle);
                        notify_rtc_peer_left(rtc_handle, peer_id);
                    }
                    RoomCommand::InboundFrame { peer_id, bytes } => {
                        let now = Instant::now();
                        if !try_route_host_signal(
                            &hub,
                            &mut signal_limiters,
                            rtc_handle,
                            &peer_id,
                            &bytes,
                            now,
                        ) && dispatch_events(hub.inbound_frame(&peer_id, &bytes, now), rtc_handle)
                        {
                            mark_dirty(&mut dirty, &mut flush_deadline);
                        }
                    }
                    other => {
                        if handle_room_command(&mut hub, other, rtc_handle) {
                            mark_dirty(&mut dirty, &mut flush_deadline);
                        }
                    }
                }
            }
            rtc_event = recv_p2p_event(&mut p2p), if rtc_active => {
                let rtc_handle = p2p.as_ref().map(|rt| &rt.handle);
                if let Some(ev) = rtc_event {
                    if handle_host_rtc_event(&mut hub, ev, rtc_handle) {
                        mark_dirty(&mut dirty, &mut flush_deadline);
                    }
                } else if let Some(rt) = p2p.as_mut() {
                    rt.events_rx = None;
                }
            }
            () = sleep_until_opt(flush_deadline), if flush_deadline.is_some() => {
                flush_deadline = None;
                if dirty {
                    dirty = false;
                    if let Some(doc) = hub.doc() {
                        flush_host_to_disk(doc, &persistence).await;
                    }
                }
            }
        }
    }

    if let Some(rt) = p2p.take() {
        rt.handle.trigger_shutdown();
        let _ = tokio::time::timeout(
            Duration::from_millis(RTC_SHUTDOWN_GRACE_MS + RTC_SHUTDOWN_JOIN_SLACK_MS),
            rt.task,
        )
        .await;
    }
}

fn mark_dirty(dirty: &mut bool, flush_deadline: &mut Option<tokio::time::Instant>) {
    *dirty = true;
    *flush_deadline =
        Some(tokio::time::Instant::now() + Duration::from_millis(HOST_FLUSH_DEBOUNCE_MS));
}

async fn recv_p2p_event(p2p: &mut Option<HostP2pRuntime>) -> Option<HostRtcEvent> {
    match p2p.as_mut().and_then(|rt| rt.events_rx.as_mut()) {
        Some(receiver) => receiver.recv().await,
        None => std::future::pending().await,
    }
}

/// Runs a single-owner stateless E2EE Relay Room Actor (zero disk writes, zero plaintext access).
pub async fn run_relay_room_actor(room_id: String, mut rx: mpsc::Receiver<RoomCommand>) {
    let mut hub: CollabHub<CliPeerSink> = CollabHub::new_relay(room_id, Instant::now());
    while let Some(cmd) = rx.recv().await {
        match cmd {
            RoomCommand::CloseRoom { reason } => {
                dispatch_events(hub.close_room(&reason, Instant::now()), None);
                break;
            }
            RoomCommand::ExternalSourceUpdate { .. } => {}
            other => {
                let _ = handle_room_command(&mut hub, other, None);
            }
        }
    }
}

pub(crate) fn handle_room_command<R: PeerSink>(
    hub: &mut CollabHub<CliPeerSink, R>,
    cmd: RoomCommand,
    rtc_handle: Option<&HostRtcHandle>,
) -> bool {
    let now = Instant::now();
    match cmd {
        RoomCommand::JoinPeer {
            role,
            display_name,
            capabilities,
            writer,
            reply,
        } => {
            let req = JoinRequest::new(role, display_name).with_capabilities(capabilities);
            match hub.join_peer(&req, CliPeerSink(writer), now) {
                Ok(outcome) => {
                    dispatch_events(outcome.events, rtc_handle);
                    let _ = reply.send(Ok(outcome.reply));
                }
                Err(code) => {
                    let _ = reply.send(Err(code));
                }
            }
            false
        }
        RoomCommand::LeavePeer { peer_id } => {
            dispatch_events(hub.leave_peer(&peer_id, now), rtc_handle);
            false
        }
        RoomCommand::Snapshot { reply } => {
            let _ = reply.send(hub.snapshot());
            false
        }
        RoomCommand::InboundFrame { peer_id, bytes } => {
            dispatch_events(hub.inbound_frame(&peer_id, &bytes, now), rtc_handle)
        }
        RoomCommand::CloseRoom { .. } | RoomCommand::ExternalSourceUpdate { .. } => false,
    }
}

fn try_route_host_signal(
    hub: &CollabHub<CliPeerSink, RtcWriter>,
    signal_limiters: &mut HashMap<String, RateWindow>,
    rtc_handle: Option<&HostRtcHandle>,
    peer_id: &str,
    bytes: &[u8],
    now: Instant,
) -> bool {
    let Some((target, inner)) = split_routed(bytes) else {
        return false;
    };
    let Some(&header) = inner.first() else {
        return false;
    };
    let raw_tag = header & !FRAME_ENCRYPTED_FLAG;
    if raw_tag != FRAME_SIGNAL {
        return false;
    }
    if target.as_deref().is_some_and(|t| t != HOST_PEER_ID) {
        return true;
    }
    if header != FRAME_SIGNAL_ENCRYPTED || inner.len() > MAX_SIGNAL_FRAME_BYTES {
        return true;
    }
    let Some(handle) = rtc_handle else {
        return true;
    };
    let Some(peer_role) = hub.peers().get(peer_id).map(|slot| slot.info.role) else {
        return true;
    };
    let limiter = signal_limiters
        .entry(peer_id.to_string())
        .or_insert_with(|| RateWindow::new(SIGNAL_RATE_PER_SEC, now));
    if !limiter.allow(now) {
        return true;
    }
    let Some(room_key) = hub.room_key() else {
        return true;
    };
    let Ok(message) = decode_signal_frame(inner, hub.room_id(), room_key) else {
        return true;
    };
    if let Err(err) = handle.try_send_signal(peer_id.to_string(), peer_role, message) {
        tracing::debug!(
            peer_id,
            ?err,
            "failed to enqueue inbound signal to RtcHostAcceptor"
        );
    }
    true
}

fn handle_host_rtc_event(
    hub: &mut CollabHub<CliPeerSink, RtcWriter>,
    event: HostRtcEvent,
    rtc_handle: Option<&HostRtcHandle>,
) -> bool {
    let now = Instant::now();
    match event {
        HostRtcEvent::SendSignal {
            target_peer_id,
            message,
        } => {
            if let (Some(room_key), Some(nonces)) = (hub.room_key(), hub.nonces())
                && let Ok(signal_frame) =
                    encode_signal_frame(&message, hub.room_id(), room_key, nonces)
                && let Ok(routed) = encode_routed_frame(HOST_PEER_ID, &signal_frame)
                && let Some(slot) = hub.peers().get(&target_peer_id)
            {
                let _ = slot.ws_writer.0.try_send(OutboundFrame::Binary(routed));
            }
            false
        }
        HostRtcEvent::PeerConnected {
            peer_id, writer, ..
        } => {
            if !hub.attach_rtc_writer(&peer_id, writer, now) {
                notify_rtc_peer_left(rtc_handle, peer_id);
            }
            false
        }
        HostRtcEvent::InboundFrame { peer_id, bytes } => {
            dispatch_events(hub.inbound_rtc_frame(&peer_id, &bytes, now), rtc_handle)
        }
        HostRtcEvent::PeerDisconnected { peer_id, reason } => {
            dispatch_events(hub.detach_rtc_writer(&peer_id, reason, now), rtc_handle)
        }
    }
}

pub(crate) fn dispatch_events<R: PeerSink>(
    events: Vec<HubEvent<CliPeerSink, R>>,
    rtc_handle: Option<&HostRtcHandle>,
) -> bool {
    let mut doc_mutated = false;
    for ev in events {
        match ev {
            HubEvent::DocMutated => doc_mutated = true,
            HubEvent::PeersChanged
            | HubEvent::SendFallbackSyncStep1 { .. }
            | HubEvent::ForwardToRelay { .. } => {}
            HubEvent::CloseRtcLink {
                mut rtc_writer,
                reason,
                ..
            } => {
                let _ = rtc_writer.try_send(HubOutbound::Close { code: 0, reason });
                drop(rtc_writer);
            }
            HubEvent::CloseSlowPeer {
                peer_id,
                ws_writer,
                rtc_writer,
                code,
                reason,
            } => {
                if let Some(mut rtc) = rtc_writer {
                    let _ = rtc.try_send(HubOutbound::Close { code, reason });
                }
                notify_rtc_peer_left(rtc_handle, peer_id);
                deliver_close_with_fallback(ws_writer.0, None, code, reason);
            }
            HubEvent::CloseRoomPeer {
                ws_writer,
                rtc_writer,
                room_closed_frame,
                code,
                reason,
                ..
            } => {
                if let Some(mut rtc) = rtc_writer {
                    let _ = rtc.try_send(HubOutbound::Close { code, reason });
                }
                deliver_close_with_fallback(ws_writer.0, room_closed_frame, code, reason);
            }
        }
    }
    doc_mutated
}

fn notify_rtc_peer_left(rtc_handle: Option<&HostRtcHandle>, peer_id: String) {
    if let Some(handle) = rtc_handle.cloned()
        && tokio::runtime::Handle::try_current().is_ok()
    {
        tokio::spawn(async move {
            let _ = handle.peer_left(peer_id).await;
        });
    }
}

fn deliver_close_with_fallback(
    writer: mpsc::Sender<OutboundFrame>,
    trailing_frame: Option<Vec<u8>>,
    code: u16,
    reason: &'static str,
) {
    let close = OutboundFrame::Close { code, reason };
    let mut pending_frame = None;
    if let Some(bytes) = trailing_frame
        && let Err(mpsc::error::TrySendError::Full(msg)) =
            writer.try_send(OutboundFrame::Binary(bytes))
    {
        pending_frame = Some(msg);
    }
    if pending_frame.is_some() {
        spawn_close_delivery(writer, pending_frame, close);
        return;
    }
    if let Err(mpsc::error::TrySendError::Full(close)) = writer.try_send(close) {
        spawn_close_delivery(writer, None, close);
    }
}

fn spawn_close_delivery(
    writer: mpsc::Sender<OutboundFrame>,
    pending_frame: Option<OutboundFrame>,
    close: OutboundFrame,
) {
    if tokio::runtime::Handle::try_current().is_ok() {
        tokio::spawn(async move {
            let deadline = Duration::from_millis(SLOW_CONSUMER_CLOSE_TIMEOUT_MS);
            if let Some(frame) = pending_frame {
                let _ = tokio::time::timeout(deadline, writer.send(frame)).await;
            }
            let _ = tokio::time::timeout(deadline, writer.send(close)).await;
        });
    }
}

async fn flush_host_to_disk(doc: &CollabDoc, persistence: &HostPersistence) {
    let dbml_text = doc.dbml_text();
    let hash = compute_hash(&dbml_text);
    // Record hash BEFORE atomic_write so watcher.rs never misclassifies our own rename.
    persistence.recent_hashes.record(hash);
    let _ = atomic_write(&persistence.dbml_path, &dbml_text).await;

    let layout = doc.export_layout();
    if let Ok(json) = layout.to_json_pretty() {
        let _ = atomic_write(&persistence.layout_path, &json).await;
    }
}

async fn sleep_until_opt(deadline: Option<tokio::time::Instant>) {
    match deadline {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}
