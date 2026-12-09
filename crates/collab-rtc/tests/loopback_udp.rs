use std::net::SocketAddr;
use std::time::{Duration, Instant};

use collab::constants::{
    FRAME_AWARENESS, FRAME_CHUNK, FRAME_ENCRYPTED_FLAG, FRAME_SYNC_STEP1, FRAME_SYNC_UPDATE,
    PEER_SEND_QUEUE_CAPACITY, REASON_RTC_CHUNK_PROTOCOL,
};
use collab::hub::{
    CollabHub, DeliveryChannel, FrameReliability, HostHubConfig, HubEvent, JoinRequest,
    OutboundFrame, PeerSink,
};
use collab::signal::{HostIdentity, HostPublicKey, SignalMessage};
use collab::upgrade::{GuestUpgradeConfig, GuestUpgradeState};
use collab::{CollabDoc, NonceGenerator, PeerRole, RoomKey, encode_data_frame};
use collab_rtc::constants::{
    STUN_MAGIC_COOKIE, STUN_MAGIC_COOKIE_U16_HI, STUN_TYPE_BINDING_SUCCESS,
};
use collab_rtc::stun::parse_stun_header;
use collab_rtc::{
    CollabRtcError, GuestRtcConfig, GuestRtcEvent, GuestRtcHandle, HostRtcConfig, HostRtcEvent,
    HostRtcHandle, RtcGuestConnector, RtcHostAcceptor, RtcWriter,
};
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

#[derive(Debug)]
struct TestWsSink(mpsc::Sender<OutboundFrame>);

impl PeerSink for TestWsSink {
    fn try_send(&mut self, frame: OutboundFrame) -> Result<(), collab::hub::SinkError> {
        self.0.try_send(frame).map_err(|e| match e {
            mpsc::error::TrySendError::Full(_) => collab::hub::SinkError::Full,
            mpsc::error::TrySendError::Closed(_) => collab::hub::SinkError::Closed,
        })
    }
}

fn spawn_guest_for_room(
    room_id: &str,
    host_pk: HostPublicKey,
    sequential_ids: bool,
) -> (
    GuestRtcHandle,
    mpsc::Receiver<GuestRtcEvent>,
    JoinHandle<()>,
) {
    RtcGuestConnector::start(
        GuestRtcConfig::new(GuestUpgradeConfig {
            room_id: room_id.into(),
            has_room_key: true,
            host_public_key: Some(host_pk),
            allow_p2p: true,
        })
        .with_stun_servers(vec![])
        .with_sequential_ids(sequential_ids),
    )
    .split()
}

fn build_large_test_sync_frame(
    room_id: &str,
    room_key: &RoomKey,
    nonces: &NonceGenerator,
) -> Result<Vec<u8>, CollabRtcError> {
    let mut big_plain = vec![0u8; 1_572_864];
    for (i, b) in big_plain.iter_mut().enumerate() {
        *b = u8::try_from((i * 19 + 5) & 0xff).unwrap_or(0);
    }
    Ok(encode_data_frame(
        FRAME_SYNC_UPDATE,
        room_id,
        &big_plain,
        Some(room_key),
        nonces,
    )?)
}

async fn forward_offer_with_mdns_probe(
    host_handle: &HostRtcHandle,
    guest_peer_id: &str,
    message: SignalMessage,
) -> Result<(), CollabRtcError> {
    let mdns_candidate = if let SignalMessage::Offer { upgrade_id, .. } = &message {
        Some(SignalMessage::Ice {
            upgrade_id: upgrade_id.clone(),
            candidate: "candidate:9 1 udp 2122260223 fake-uuid.local 9999 typ host".into(),
            sdp_mid: None,
            sdp_mline_index: Some(0),
        })
    } else {
        None
    };
    host_handle
        .send_signal(guest_peer_id.to_string(), PeerRole::Editor, message)
        .await?;
    if let Some(ice) = mdns_candidate {
        host_handle
            .send_signal(guest_peer_id.to_string(), PeerRole::Editor, ice)
            .await?;
    }
    Ok(())
}

async fn spawn_mock_stun_responder() -> Result<(SocketAddr, JoinHandle<()>), CollabRtcError> {
    let mock_stun = UdpSocket::bind("127.0.0.1:0").await?;
    let stun_addr = mock_stun.local_addr()?;
    let task = tokio::spawn(async move {
        let mut buf = [0u8; 512];
        if let Ok((len, src)) = mock_stun.recv_from(&mut buf).await
            && let Some(header) = parse_stun_header(&buf[..len])
        {
            let mut resp = Vec::new();
            resp.extend_from_slice(&STUN_TYPE_BINDING_SUCCESS.to_be_bytes());
            resp.extend_from_slice(&12u16.to_be_bytes());
            resp.extend_from_slice(&STUN_MAGIC_COOKIE);
            resp.extend_from_slice(&header.tx_id);
            resp.extend_from_slice(
                &collab_rtc::constants::STUN_ATTR_XOR_MAPPED_ADDRESS.to_be_bytes(),
            );
            resp.extend_from_slice(&8u16.to_be_bytes());
            resp.extend_from_slice(&[0x00, 0x01]);
            resp.extend_from_slice(&(0xc822_u16 ^ STUN_MAGIC_COOKIE_U16_HI).to_be_bytes());
            let ip = [203u8, 0, 113, 77];
            for i in 0..4 {
                resp.push(ip[i] ^ STUN_MAGIC_COOKIE[i]);
            }
            let _ = mock_stun.send_to(&resp, src).await;
        }
    });
    Ok((stun_addr, task))
}

struct LoopbackPayloads<'a> {
    big_sync_frame: &'a [u8],
    awareness_frame: &'a [u8],
}

struct LoopbackBridgeState {
    host_connected: bool,
    guest_writer: Option<RtcWriter>,
    injected_mdns: bool,
    guest_received_1_5_mib: bool,
    host_received_awareness: bool,
}

async fn run_loopback_bridge(
    hub: &mut CollabHub<TestWsSink, RtcWriter>,
    guest_peer_id: &str,
    host_handle: &HostRtcHandle,
    host_events: &mut mpsc::Receiver<HostRtcEvent>,
    guest_handle: &GuestRtcHandle,
    guest_events: &mut mpsc::Receiver<GuestRtcEvent>,
    payloads: LoopbackPayloads<'_>,
) -> LoopbackBridgeState {
    let mut state = LoopbackBridgeState {
        host_connected: false,
        guest_writer: None,
        injected_mdns: false,
        guest_received_1_5_mib: false,
        host_received_awareness: false,
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);

    while tokio::time::Instant::now() < deadline
        && !(state.guest_received_1_5_mib && state.host_received_awareness)
    {
        tokio::select! {
            Some(ev) = guest_events.recv() => match ev {
                GuestRtcEvent::SendSignal { message, .. } => {
                    if matches!(message, SignalMessage::Offer { .. }) && !state.injected_mdns {
                        state.injected_mdns = true;
                        let _ = forward_offer_with_mdns_probe(host_handle, guest_peer_id, message).await;
                    } else {
                        let _ = host_handle
                            .send_signal(guest_peer_id.to_string(), PeerRole::Editor, message)
                            .await;
                    }
                }
                GuestRtcEvent::Connected { mut writer, .. } => {
                    let _ = writer.try_send(OutboundFrame::Binary {
                        bytes: payloads.awareness_frame.to_vec(),
                        reliability: FrameReliability::Unreliable,
                        channel: DeliveryChannel::Data,
                    });
                    state.guest_writer = Some(writer);
                }
                GuestRtcEvent::InboundFrame { bytes } if bytes == payloads.big_sync_frame => {
                    state.guest_received_1_5_mib = true;
                }
                GuestRtcEvent::InboundFrame { .. }
                | GuestRtcEvent::StateChanged(_)
                | GuestRtcEvent::SendControl(_)
                | GuestRtcEvent::SendRtcSyncStep1
                | GuestRtcEvent::SendWsSyncStep1
                | GuestRtcEvent::Disconnected { .. } => {}
            },
            Some(ev) = host_events.recv() => match ev {
                HostRtcEvent::SendSignal { message, .. } => {
                    let _ = guest_handle.send_signal("host".into(), message).await;
                }
                HostRtcEvent::PeerConnected { peer_id, mut writer, .. } => {
                    state.host_connected = peer_id == guest_peer_id;
                    let _ = writer.try_send(OutboundFrame::Binary {
                        bytes: payloads.big_sync_frame.to_vec(),
                        reliability: FrameReliability::Reliable,
                        channel: DeliveryChannel::Data,
                    });
                    let _ = hub.attach_rtc_writer(&peer_id, writer, Instant::now());
                }
                HostRtcEvent::InboundFrame { peer_id, bytes } => {
                    if bytes == payloads.awareness_frame {
                        state.host_received_awareness = peer_id == guest_peer_id;
                    }
                    let _events: Vec<HubEvent<TestWsSink, _>> =
                        hub.inbound_rtc_frame(&peer_id, &bytes, Instant::now());
                }
                HostRtcEvent::PeerDisconnected { .. } => {}
            },
            () = tokio::time::sleep(Duration::from_millis(20)) => {}
        }
    }

    state
}

#[tokio::test]
async fn loopback_udp_host_guest_signed_handshake_chunked_1_5_mib_and_shutdown() {
    let room_id = "room-loopback-1";
    let room_key = RoomKey::from_bytes([0x55; 32]);
    let nonces = NonceGenerator::from_parts([0x66; 8], 1);
    let identity = HostIdentity::generate().expect("identity");
    let host_pk = identity.public_key();

    let doc = CollabDoc::with_client_id(1);
    let mut hub = CollabHub::new_host(
        HostHubConfig::desktop(room_id, "Host"),
        doc,
        room_key.clone(),
        NonceGenerator::from_parts([0x77; 8], 1),
        Instant::now(),
    );
    let (ws_tx, _ws_rx) = mpsc::channel(PEER_SEND_QUEUE_CAPACITY);
    let guest_peer_id = hub
        .join_peer(
            &JoinRequest::new(PeerRole::Editor, "Guest").with_capabilities(vec!["p2p-v1".into()]),
            TestWsSink(ws_tx),
            Instant::now(),
        )
        .expect("join peer")
        .reply
        .peer_info
        .peer_id;

    let host_acceptor = RtcHostAcceptor::bind(
        HostRtcConfig::new(room_id, Some(identity)).with_stun_servers(vec![]),
    )
    .await
    .expect("bind host acceptor");
    let (host_handle, mut host_events, host_task) = host_acceptor.split();
    let (guest_handle, mut guest_events, guest_task) = spawn_guest_for_room(room_id, host_pk, true);

    guest_handle
        .welcome(guest_peer_id.clone(), Some("host".into()), true)
        .await
        .expect("welcome");

    let big_sync_frame = build_large_test_sync_frame(room_id, &room_key, &nonces).expect("frame");
    let awareness_frame = encode_data_frame(
        FRAME_AWARENESS,
        room_id,
        br#"{"peer_id":"peer-1","seq":1}"#,
        Some(&room_key),
        &nonces,
    )
    .expect("awareness");

    let state = run_loopback_bridge(
        &mut hub,
        &guest_peer_id,
        &host_handle,
        &mut host_events,
        &guest_handle,
        &mut guest_events,
        LoopbackPayloads {
            big_sync_frame: &big_sync_frame,
            awareness_frame: &awareness_frame,
        },
    )
    .await;

    assert!(state.host_connected, "Host should connect DataChannels");
    assert!(
        state.guest_received_1_5_mib,
        "Guest should receive complete 1.5 MiB frame"
    );
    assert!(
        state.host_received_awareness,
        "Host should receive awareness packet"
    );
    drop(state.guest_writer);

    guest_handle.trigger_shutdown();
    host_handle.trigger_shutdown();
    tokio::time::timeout(Duration::from_secs(2), guest_task)
        .await
        .expect("guest shutdown timely")
        .expect("guest join");
    tokio::time::timeout(Duration::from_secs(2), host_task)
        .await
        .expect("host shutdown timely")
        .expect("host join");
}

#[tokio::test]
async fn guest_rejects_bad_host_signature_and_falls_back_cleanly() {
    let real_identity = HostIdentity::generate().expect("real id");
    let impostor_identity = HostIdentity::generate().expect("impostor id");

    let host_acceptor = RtcHostAcceptor::bind(
        HostRtcConfig::new("room-sig", Some(impostor_identity)).with_stun_servers(vec![]),
    )
    .await
    .expect("bind host");
    let (host_handle, mut host_events, host_task) = host_acceptor.split();
    let (guest_handle, mut guest_events, guest_task) =
        spawn_guest_for_room("room-sig", real_identity.public_key(), true);

    guest_handle
        .welcome("peer-1".into(), Some("host".into()), true)
        .await
        .expect("welcome");

    let mut saw_fallback = false;
    let mut saw_bad_sig_abort = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);

    while tokio::time::Instant::now() < deadline && !(saw_fallback && saw_bad_sig_abort) {
        tokio::select! {
            Some(ev) = guest_events.recv() => match ev {
                GuestRtcEvent::SendSignal { message, .. } => {
                    if let SignalMessage::Abort { reason, .. } = &message
                        && *reason == collab::signal::AbortReason::BadSignature
                    {
                        saw_bad_sig_abort = true;
                    }
                    let _ = host_handle
                        .send_signal("peer-1".into(), PeerRole::Editor, message)
                        .await;
                }
                GuestRtcEvent::StateChanged(GuestUpgradeState::Fallback) => saw_fallback = true,
                _ => {}
            },
            Some(HostRtcEvent::SendSignal { message, .. }) = host_events.recv() => {
                let _ = guest_handle.send_signal("host".into(), message).await;
            }
            () = tokio::time::sleep(Duration::from_millis(10)) => {}
        }
    }

    assert!(saw_bad_sig_abort, "Guest must emit Abort(BadSignature)");
    assert!(saw_fallback, "Guest must transition to Fallback");

    guest_handle.trigger_shutdown();
    host_handle.trigger_shutdown();
    let _ = tokio::time::timeout(Duration::from_secs(2), guest_task).await;
    let _ = tokio::time::timeout(Duration::from_secs(2), host_task).await;
}

#[tokio::test]
async fn host_stun_client_discovers_srflx_on_same_udp_socket_and_enforces_viewer_chunk_policy() {
    let (stun_addr, stun_task) = spawn_mock_stun_responder().await.expect("mock stun");
    let identity = HostIdentity::generate().expect("id");
    let host_pk = identity.public_key();
    let host_acceptor = RtcHostAcceptor::bind(
        HostRtcConfig::new("room-stun", Some(identity))
            .with_stun_servers(vec![format!("stun:{stun_addr}")]),
    )
    .await
    .expect("bind host");
    let (host_handle, mut host_events, host_task) = host_acceptor.split();
    let (guest_handle, mut guest_events, guest_task) =
        spawn_guest_for_room("room-stun", host_pk, true);

    guest_handle
        .welcome("peer-viewer".into(), Some("host".into()), true)
        .await
        .expect("welcome");

    let mut guest_writer = None;
    let mut host_writer = None;
    let mut saw_srflx_candidate = false;
    let mut host_closed_reason = None;
    let mut replay_offer_sent = false;
    let mut cached_offer: Option<SignalMessage> = None;
    let mut host_answers = 0usize;

    let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
    while tokio::time::Instant::now() < deadline && host_closed_reason.is_none() {
        tokio::select! {
            Some(ev) = guest_events.recv() => match ev {
                GuestRtcEvent::SendSignal { message, .. } => {
                    if matches!(message, SignalMessage::Offer { .. }) {
                        cached_offer = Some(message.clone());
                    }
                    host_handle
                        .send_signal("peer-viewer".into(), PeerRole::Viewer, message)
                        .await
                        .expect("to host");
                    if !replay_offer_sent && let Some(offer) = cached_offer.clone() {
                        replay_offer_sent = true;
                        host_handle
                            .send_signal("peer-viewer".into(), PeerRole::Viewer, offer)
                            .await
                            .expect("replay offer");
                    }
                }
                GuestRtcEvent::Connected { mut writer, .. } => {
                    let mut evil_update = vec![0xab; 20_000];
                    evil_update[0] = FRAME_SYNC_UPDATE | FRAME_ENCRYPTED_FLAG;
                    writer
                        .try_send(OutboundFrame::Binary {
                            bytes: evil_update,
                            reliability: FrameReliability::Reliable,
                            channel: DeliveryChannel::Data,
                        })
                        .expect("send evil update");
                    guest_writer = Some(writer);
                }
                _ => {}
            },
            Some(ev) = host_events.recv() => match ev {
                HostRtcEvent::SendSignal { message, .. } => {
                    match &message {
                        SignalMessage::Answer { sdp, .. } => {
                            host_answers += 1;
                            if sdp.contains("203.0.113.77") {
                                saw_srflx_candidate = true;
                            }
                        }
                        SignalMessage::Ice { candidate, .. }
                            if candidate.contains("203.0.113.77") && candidate.contains("srflx") =>
                        {
                            saw_srflx_candidate = true;
                        }
                        _ => {}
                    }
                    let _ = guest_handle.send_signal("host".into(), message).await;
                }
                HostRtcEvent::PeerConnected { writer, .. } => host_writer = Some(writer),
                HostRtcEvent::PeerDisconnected { reason, .. } => host_closed_reason = Some(reason),
                HostRtcEvent::InboundFrame { .. } => {}
            },
            () = tokio::time::sleep(Duration::from_millis(10)) => {}
        }
    }

    assert_eq!(
        host_answers, 1,
        "replayed upgrade_id must NOT produce a second Answer"
    );
    assert!(
        saw_srflx_candidate,
        "STUN client should discover 203.0.113.77 srflx candidate"
    );
    assert_eq!(host_closed_reason, Some(REASON_RTC_CHUNK_PROTOCOL));
    drop((guest_writer, host_writer));

    let _ = stun_task.await;
    let _ = (
        FRAME_CHUNK,
        FRAME_SYNC_STEP1,
        SocketAddr::from(([127, 0, 0, 1], 0)),
    );
    guest_handle.trigger_shutdown();
    host_handle.trigger_shutdown();
    let _ = tokio::time::timeout(Duration::from_secs(2), guest_task).await;
    let _ = tokio::time::timeout(Duration::from_secs(2), host_task).await;
}

#[tokio::test]
async fn host_single_udp_socket_demuxes_multiple_concurrent_guests() {
    let identity = HostIdentity::generate().expect("id");
    let host_pk = identity.public_key();
    let room_id = "room-multi-demux";

    let host_acceptor = RtcHostAcceptor::bind(
        HostRtcConfig::new(room_id, Some(identity)).with_stun_servers(vec![]),
    )
    .await
    .expect("bind host");
    let (host_handle, mut host_events, host_task) = host_acceptor.split();
    let (g1_handle, mut g1_events, g1_task) = spawn_guest_for_room(room_id, host_pk.clone(), false);
    let (g2_handle, mut g2_events, g2_task) = spawn_guest_for_room(room_id, host_pk, false);

    g1_handle
        .welcome("peer-1".into(), Some("host".into()), true)
        .await
        .expect("g1 welcome");
    g2_handle
        .welcome("peer-2".into(), Some("host".into()), true)
        .await
        .expect("g2 welcome");

    let msg1 = vec![FRAME_SYNC_STEP1 | FRAME_ENCRYPTED_FLAG, 0x11, 0x22, 0x33];
    let msg2 = vec![FRAME_SYNC_STEP1 | FRAME_ENCRYPTED_FLAG, 0x44, 0x55, 0x66];
    let (mut g1_writer, mut g2_writer, mut host_w1, mut host_w2) = (None, None, None, None);
    let (mut host_got_1, mut host_got_2, mut g1_got_reply, mut g2_got_reply) =
        (false, false, false, false);

    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    while tokio::time::Instant::now() < deadline
        && !(host_got_1 && host_got_2 && g1_got_reply && g2_got_reply)
    {
        tokio::select! {
            Some(ev) = g1_events.recv() => match ev {
                GuestRtcEvent::SendSignal { message, .. } => {
                    let _ = host_handle.send_signal("peer-1".into(), PeerRole::Editor, message).await;
                }
                GuestRtcEvent::Connected { mut writer, .. } => {
                    let _ = writer.try_send(OutboundFrame::Binary {
                        bytes: msg1.clone(),
                        reliability: FrameReliability::Reliable,
                        channel: DeliveryChannel::Data,
                    });
                    g1_writer = Some(writer);
                }
                GuestRtcEvent::InboundFrame { bytes } if bytes == msg2 => g1_got_reply = true,
                _ => {}
            },
            Some(ev) = g2_events.recv() => match ev {
                GuestRtcEvent::SendSignal { message, .. } => {
                    let _ = host_handle.send_signal("peer-2".into(), PeerRole::Editor, message).await;
                }
                GuestRtcEvent::Connected { mut writer, .. } => {
                    let _ = writer.try_send(OutboundFrame::Binary {
                        bytes: msg2.clone(),
                        reliability: FrameReliability::Reliable,
                        channel: DeliveryChannel::Data,
                    });
                    g2_writer = Some(writer);
                }
                GuestRtcEvent::InboundFrame { bytes } if bytes == msg1 => g2_got_reply = true,
                _ => {}
            },
            Some(ev) = host_events.recv() => match ev {
                HostRtcEvent::SendSignal { target_peer_id, message } => {
                    if target_peer_id == "peer-1" {
                        let _ = g1_handle.send_signal("host".into(), message).await;
                    } else if target_peer_id == "peer-2" {
                        let _ = g2_handle.send_signal("host".into(), message).await;
                    }
                }
                HostRtcEvent::PeerConnected { peer_id, mut writer, .. } => {
                    let reply = if peer_id == "peer-1" { msg2.clone() } else { msg1.clone() };
                    let _ = writer.try_send(OutboundFrame::Binary {
                        bytes: reply,
                        reliability: FrameReliability::Reliable,
                        channel: DeliveryChannel::Data,
                    });
                    if peer_id == "peer-1" {
                        host_w1 = Some(writer);
                    } else {
                        host_w2 = Some(writer);
                    }
                }
                HostRtcEvent::InboundFrame { peer_id, bytes } => {
                    if peer_id == "peer-1" && bytes == msg1 {
                        host_got_1 = true;
                    } else if peer_id == "peer-2" && bytes == msg2 {
                        host_got_2 = true;
                    }
                }
                HostRtcEvent::PeerDisconnected { .. } => {}
            },
            () = tokio::time::sleep(Duration::from_millis(10)) => {}
        }
    }

    assert!(host_got_1, "Host should receive frame from peer-1");
    assert!(host_got_2, "Host should receive frame from peer-2");
    assert!(g1_got_reply, "peer-1 should receive reply from Host");
    assert!(g2_got_reply, "peer-2 should receive reply from Host");
    drop((g1_writer, g2_writer, host_w1, host_w2));

    g1_handle.trigger_shutdown();
    g2_handle.trigger_shutdown();
    host_handle.trigger_shutdown();
    let _ = tokio::time::timeout(Duration::from_secs(2), g1_task).await;
    let _ = tokio::time::timeout(Duration::from_secs(2), g2_task).await;
    let _ = tokio::time::timeout(Duration::from_secs(2), host_task).await;
}
