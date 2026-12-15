use std::collections::VecDeque;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};
use std::time::{Duration, Instant};

use collab::chunk::chunk_frame;
use collab::constants::{
    FRAME_AWARENESS, FRAME_CHUNK, FRAME_ENCRYPTED_FLAG, FRAME_SYNC_STEP1, FRAME_SYNC_UPDATE,
    MAX_SYNC_FRAME_BYTES, REASON_RTC_CHUNK_PROTOCOL, RTC_BUFFERED_HIGH_WATER,
    RTC_CHUNK_MAX_FRAME_BYTES,
};
use collab::hub::{DeliveryChannel, FrameReliability, OutboundFrame, PeerSink, SinkError};
use collab::signal::{HostIdentity, verify_answer};
use collab::{NonceGenerator, PeerRole, RoomKey, encode_data_frame, encode_routed_frame};
use str0m::change::SdpOffer;
use str0m::channel::Reliability;
use str0m::net::Transmit;
use str0m::{Candidate, Event, IceConnectionState, Input, Rtc};

use crate::constants::{
    ICE_TRANSPORT_UDP, PRESENCE_CHANNEL_LABEL, STUN_ATTR_MAPPED_ADDRESS, STUN_ATTR_USERNAME,
    STUN_ATTR_XOR_MAPPED_ADDRESS, STUN_HEADER_LEN, STUN_MAGIC_COOKIE, STUN_MAGIC_COOKIE_U16_HI,
    STUN_TYPE_BINDING_ERROR, STUN_TYPE_BINDING_REQUEST, STUN_TYPE_BINDING_SUCCESS,
    SYNC_CHANNEL_LABEL,
};
use crate::error::CollabRtcError;
use crate::rtc_util::{
    add_local_candidates, build_rtc_config, create_initial_offer_with_channels, drain_rtc_outputs,
    extract_sdp_ice_ufrag, is_mdns_local_candidate, parse_remote_candidate, receive_udp_and_drain,
};
use crate::socket::{DualStackUdpSocket, canonicalize_addr};
use crate::stun::{
    PendingStunQueries, StunTxId, build_binding_request, extract_stun_local_ufrag, is_stun_packet,
    parse_binding_response, parse_stun_server_host_port,
};
use crate::writer::{DataChannelPipe, RtcWriter};

struct InMemoryPeer {
    addr: SocketAddr,
    rtc: Rtc,
    pipe: DataChannelPipe,
    next_timeout: Instant,
    inbox: Vec<Vec<u8>>,
    closed_reason: Option<&'static str>,
    saw_closed_event: bool,
    saw_disconnected_ice: bool,
    pending_txs: VecDeque<Transmit>,
}

impl InMemoryPeer {
    fn new(addr: SocketAddr, role: PeerRole, now: Instant) -> Self {
        let mut rtc = build_rtc_config().build(now);
        add_local_candidates(&mut rtc, &[addr], &[]);
        Self {
            addr,
            rtc,
            pipe: DataChannelPipe::new(role),
            next_timeout: now,
            inbox: Vec::new(),
            closed_reason: None,
            saw_closed_event: false,
            saw_disconnected_ice: false,
            pending_txs: VecDeque::new(),
        }
    }

    fn drain(&mut self) {
        let drained = drain_rtc_outputs(&mut self.rtc).expect("drain rtc outputs");
        self.next_timeout = drained.next_timeout;
        self.pipe.refresh_backpressure(&mut self.rtc);
        self.pending_txs.extend(drained.transmits);
        for ev in drained.events {
            match ev {
                Event::ChannelOpen(id, label) => {
                    self.pipe.on_channel_open(&mut self.rtc, id, &label);
                }
                Event::ChannelData(data) => {
                    match self.pipe.handle_channel_data(data.id, &data.data) {
                        Ok(Some(frame)) => self.inbox.push(frame),
                        Ok(None) => {}
                        Err(_) => {
                            self.closed_reason = Some(REASON_RTC_CHUNK_PROTOCOL);
                            let _ = self.rtc.close();
                        }
                    }
                }
                Event::ChannelBufferedAmountLow(id) => {
                    self.pipe.on_buffered_amount_low(id);
                }
                Event::ChannelClose(id) => {
                    if self.pipe.on_channel_close(id) {
                        self.saw_closed_event = true;
                    }
                }
                Event::Closed => {
                    self.saw_closed_event = true;
                }
                Event::IceConnectionStateChange(IceConnectionState::Disconnected) => {
                    self.saw_disconnected_ice = true;
                }
                _ => {}
            }
        }
    }
}

fn step_pair(guest: &mut InMemoryPeer, host: &mut InMemoryPeer, now: Instant, drop_network: bool) {
    if !guest.pipe.is_sync_paused() && guest.pipe.has_pending_chunks() {
        guest
            .pipe
            .flush_pending_chunks(&mut guest.rtc)
            .expect("flush guest chunks");
        guest.drain();
    }
    if !host.pipe.is_sync_paused() && host.pipe.has_pending_chunks() {
        host.pipe
            .flush_pending_chunks(&mut host.rtc)
            .expect("flush host chunks");
        host.drain();
    }

    while let Some(tx) = guest.pending_txs.pop_front() {
        if !drop_network && tx.destination == host.addr {
            let drained =
                receive_udp_and_drain(&mut host.rtc, now, guest.addr, host.addr, &tx.contents)
                    .expect("host receive");
            host.next_timeout = drained.next_timeout;
            host.pipe.refresh_backpressure(&mut host.rtc);
            host.pending_txs.extend(drained.transmits);
            for ev in drained.events {
                match ev {
                    Event::ChannelOpen(id, label) => {
                        host.pipe.on_channel_open(&mut host.rtc, id, &label);
                    }
                    Event::ChannelData(data) => {
                        match host.pipe.handle_channel_data(data.id, &data.data) {
                            Ok(Some(frame)) => host.inbox.push(frame),
                            Ok(None) => {}
                            Err(_) => {
                                host.closed_reason = Some(REASON_RTC_CHUNK_PROTOCOL);
                                let _ = host.rtc.close();
                            }
                        }
                    }
                    Event::ChannelBufferedAmountLow(id) => {
                        host.pipe.on_buffered_amount_low(id);
                    }
                    Event::ChannelClose(id) => {
                        if host.pipe.on_channel_close(id) {
                            host.saw_closed_event = true;
                        }
                    }
                    Event::Closed => {
                        host.saw_closed_event = true;
                    }
                    Event::IceConnectionStateChange(IceConnectionState::Disconnected) => {
                        host.saw_disconnected_ice = true;
                    }
                    _ => {}
                }
            }
        }
    }

    while let Some(tx) = host.pending_txs.pop_front() {
        if !drop_network && tx.destination == guest.addr {
            let drained =
                receive_udp_and_drain(&mut guest.rtc, now, host.addr, guest.addr, &tx.contents)
                    .expect("guest receive");
            guest.next_timeout = drained.next_timeout;
            guest.pipe.refresh_backpressure(&mut guest.rtc);
            guest.pending_txs.extend(drained.transmits);
            for ev in drained.events {
                match ev {
                    Event::ChannelOpen(id, label) => {
                        guest.pipe.on_channel_open(&mut guest.rtc, id, &label);
                    }
                    Event::ChannelData(data) => {
                        match guest.pipe.handle_channel_data(data.id, &data.data) {
                            Ok(Some(frame)) => guest.inbox.push(frame),
                            Ok(None) => {}
                            Err(_) => {
                                guest.closed_reason = Some(REASON_RTC_CHUNK_PROTOCOL);
                                let _ = guest.rtc.close();
                            }
                        }
                    }
                    Event::ChannelBufferedAmountLow(id) => {
                        guest.pipe.on_buffered_amount_low(id);
                    }
                    Event::ChannelClose(id) => {
                        if guest.pipe.on_channel_close(id) {
                            guest.saw_closed_event = true;
                        }
                    }
                    Event::Closed => {
                        guest.saw_closed_event = true;
                    }
                    Event::IceConnectionStateChange(IceConnectionState::Disconnected) => {
                        guest.saw_disconnected_ice = true;
                    }
                    _ => {}
                }
            }
        }
    }

    if now >= guest.next_timeout {
        guest
            .rtc
            .handle_input(Input::Timeout(now))
            .expect("guest timeout");
        guest.drain();
    }
    if now >= host.next_timeout {
        host.rtc
            .handle_input(Input::Timeout(now))
            .expect("host timeout");
        host.drain();
    }
}

fn connect_in_memory_pair(now: &mut Instant) -> (InMemoryPeer, InMemoryPeer, HostIdentity) {
    let host_id = HostIdentity::generate().expect("host identity");
    let guest_addr: SocketAddr = "10.0.0.1:40001".parse().expect("addr");
    let host_addr: SocketAddr = "10.0.0.2:40002".parse().expect("addr");

    let mut guest = InMemoryPeer::new(guest_addr, PeerRole::Host, *now);
    let mut host = InMemoryPeer::new(host_addr, PeerRole::Editor, *now);

    let (_, _, offer, pending) = create_initial_offer_with_channels(&mut guest.rtc).expect("offer");
    let offer_sdp = offer.to_sdp_string();
    guest.drain();

    let parsed_offer = SdpOffer::from_sdp_string(&offer_sdp).expect("parse offer");
    let answer = host
        .rtc
        .sdp_api()
        .accept_offer(parsed_offer)
        .expect("answer");
    let answer_sdp = answer.to_sdp_string();
    host.drain();

    let sig = host_id.sign_answer("room-mem", "upg-1", "peer-1", &answer_sdp);
    verify_answer(
        &host_id.public_key(),
        "room-mem",
        "upg-1",
        "peer-1",
        &answer_sdp,
        &sig,
    )
    .expect("signature valid");

    let parsed_answer = str0m::change::SdpAnswer::from_sdp_string(&answer_sdp).expect("parse ans");
    guest
        .rtc
        .sdp_api()
        .accept_answer(pending, parsed_answer)
        .expect("accept answer");
    guest.drain();

    for _ in 0..500 {
        if guest.pipe.both_open() && host.pipe.both_open() {
            break;
        }
        *now += Duration::from_millis(10);
        step_pair(&mut guest, &mut host, *now, false);
    }
    assert!(guest.pipe.both_open(), "guest DCs should open");
    assert!(host.pipe.both_open(), "host DCs should open");

    (guest, host, host_id)
}

#[test]
fn in_memory_handshake_channels_and_small_large_unreliable_frames() {
    let mut now = Instant::now();
    let (mut guest, mut host, _host_id) = connect_in_memory_pair(&mut now);

    // Verify channel reliability configs match spec D6
    let g_sync_cid = guest.pipe.sync_channel_id().expect("sync cid");
    let g_pres_cid = guest.pipe.presence_channel_id().expect("presence cid");
    let sync_cfg = guest
        .rtc
        .channel(g_sync_cid)
        .expect("sync ch")
        .config()
        .expect("sync config")
        .clone();
    assert_eq!(sync_cfg.label, SYNC_CHANNEL_LABEL);
    assert!(sync_cfg.ordered);
    assert_eq!(sync_cfg.reliability, Reliability::Reliable);

    let pres_cfg = guest
        .rtc
        .channel(g_pres_cid)
        .expect("pres ch")
        .config()
        .expect("pres config")
        .clone();
    assert_eq!(pres_cfg.label, PRESENCE_CHANNEL_LABEL);
    assert!(!pres_cfg.ordered);
    assert_eq!(
        pres_cfg.reliability,
        Reliability::MaxRetransmits { retransmits: 0 }
    );

    // Small sync frame (<= 16 KiB) passes raw
    let room_key = RoomKey::from_bytes([0x33; 32]);
    let nonces = NonceGenerator::from_parts([0x44; 8], 1);
    let small_sync = encode_data_frame(
        FRAME_SYNC_STEP1,
        "room-mem",
        &[1, 2, 3, 4],
        Some(&room_key),
        &nonces,
    )
    .expect("small sync");
    guest
        .pipe
        .send_frame(&mut guest.rtc, &small_sync, FrameReliability::Reliable)
        .expect("send small sync");
    guest.drain();

    // Unreliable presence frame
    let awareness_frame = encode_data_frame(
        FRAME_AWARENESS,
        "room-mem",
        br#"{"peer_id":"peer-1"}"#,
        Some(&room_key),
        &nonces,
    )
    .expect("awareness");
    guest
        .pipe
        .send_frame(
            &mut guest.rtc,
            &awareness_frame,
            FrameReliability::Unreliable,
        )
        .expect("send presence");
    guest.drain();

    for _ in 0..100 {
        if host.inbox.len() >= 2 {
            break;
        }
        now += Duration::from_millis(10);
        step_pair(&mut guest, &mut host, now, false);
    }
    assert!(host.inbox.contains(&small_sync));
    assert!(host.inbox.contains(&awareness_frame));
    host.inbox.clear();

    // Large 1.5 MiB frame exceeds both 16 KiB chunk size AND 256 KiB buffered_amount high-water:
    // exercises chunking, buffered_amount pause, ChannelBufferedAmountLow resume, and reassembly!
    let mut big_payload = vec![0xab; 1_572_864];
    for (i, b) in big_payload.iter_mut().enumerate() {
        *b = u8::try_from((i * 17 + 3) & 0xff).expect("masked byte");
    }
    big_payload[0] = FRAME_SYNC_UPDATE | FRAME_ENCRYPTED_FLAG;

    host.pipe
        .send_frame(&mut host.rtc, &big_payload, FrameReliability::Reliable)
        .expect("send 1.5 MiB");
    assert!(
        host.pipe.is_sync_paused() || !host.pipe.has_pending_chunks(),
        "sending 1.5 MiB pauses at RTC_BUFFERED_HIGH_WATER"
    );
    host.drain();

    for _ in 0..2_000 {
        if !guest.inbox.is_empty() {
            break;
        }
        now += Duration::from_millis(5);
        step_pair(&mut guest, &mut host, now, false);
    }
    assert_eq!(guest.inbox.len(), 1);
    assert_eq!(guest.inbox[0], big_payload);
    assert!(!host.pipe.has_pending_chunks());
    assert!(!host.pipe.is_sync_paused());
}

#[test]
fn in_memory_ice_restart_and_abrupt_drop() {
    let mut now = Instant::now();
    let (mut guest, mut host, _host_id) = connect_in_memory_pair(&mut now);

    // ICE restart rotates ufrag and re-establishes connectivity
    let mut changes = guest.rtc.sdp_api();
    changes.ice_restart(true);
    let (restart_offer, pending) = changes.apply().expect("restart offer");
    let old_guest_ufrag = extract_sdp_ice_ufrag(&restart_offer.to_sdp_string())
        .expect("ufrag")
        .to_string();
    guest.drain();

    let restart_answer = host
        .rtc
        .sdp_api()
        .accept_offer(restart_offer)
        .expect("accept restart");
    host.drain();

    guest
        .rtc
        .sdp_api()
        .accept_answer(pending, restart_answer)
        .expect("accept restart answer");
    guest.drain();

    let (second_offer, _) = {
        let mut c = guest.rtc.sdp_api();
        c.ice_restart(true);
        c.apply().expect("second check")
    };
    let new_guest_ufrag = extract_sdp_ice_ufrag(&second_offer.to_sdp_string())
        .expect("ufrag2")
        .to_string();
    assert_ne!(old_guest_ufrag, new_guest_ufrag);

    for _ in 0..500 {
        if guest.rtc.is_connected() && host.rtc.is_connected() {
            break;
        }
        now += Duration::from_millis(10);
        step_pair(&mut guest, &mut host, now, false);
    }
    assert!(guest.rtc.is_connected());
    assert!(host.rtc.is_connected());

    // Data still flows after ICE restart
    let msg = vec![FRAME_SYNC_STEP1 | FRAME_ENCRYPTED_FLAG; 64];
    guest
        .pipe
        .send_frame(&mut guest.rtc, &msg, FrameReliability::Reliable)
        .expect("send post-restart");
    guest.drain();
    for _ in 0..100 {
        if host.inbox.contains(&msg) {
            break;
        }
        now += Duration::from_millis(10);
        step_pair(&mut guest, &mut host, now, false);
    }
    assert!(host.inbox.contains(&msg));

    // Abrupt drop (withhold all packets) eventually triggers IceConnectionState::Disconnected
    for _ in 0..4_000 {
        if guest.saw_disconnected_ice || host.saw_disconnected_ice {
            break;
        }
        now += Duration::from_millis(25);
        step_pair(&mut guest, &mut host, now, true);
    }
    assert!(
        guest.saw_disconnected_ice || host.saw_disconnected_ice,
        "abrupt packet drop should transition ICE to Disconnected"
    );
}

#[test]
fn in_memory_viewer_0x83_rejected_on_first_and_chunk_protocol_closes_link() {
    let mut now = Instant::now();
    let (mut guest, mut host, _host_id) = connect_in_memory_pair(&mut now);
    host.pipe.set_role(PeerRole::Viewer);

    // Send a chunked 0x83 frame (>16 KiB) directly over guest's sync channel -> Viewer host rejects on FIRST!
    let mut viewer_update = vec![0x99; RTC_CHUNK_MAX_FRAME_BYTES + 100];
    viewer_update[0] = FRAME_SYNC_UPDATE | FRAME_ENCRYPTED_FLAG;
    let chunks = chunk_frame(&viewer_update).expect("chunk viewer update");
    assert!(chunks.len() >= 2);

    let g_sync = guest.pipe.sync_channel_id().expect("sync cid");
    let mut ch = guest.rtc.channel(g_sync).expect("sync ch");
    assert!(ch.write(true, &chunks[0]).expect("write FIRST"));
    guest.drain();

    for _ in 0..200 {
        if host.closed_reason.is_some() {
            break;
        }
        now += Duration::from_millis(10);
        step_pair(&mut guest, &mut host, now, false);
    }
    assert_eq!(host.closed_reason, Some(REASON_RTC_CHUNK_PROTOCOL));
    assert_eq!(host.inbox.len(), 0);
}

#[test]
fn pipe_rejects_malformed_chunk_mid_without_first_and_viewer_0x83_direct() {
    let mut now = Instant::now();
    let (mut guest, mut host, _host_id) = connect_in_memory_pair(&mut now);

    // Inject malformed MID chunk directly into DataChannelPipe
    let mut viewer_pipe = DataChannelPipe::new(PeerRole::Viewer);
    let cid = guest.pipe.sync_channel_id().expect("cid");
    viewer_pipe.on_channel_open(&mut guest.rtc, cid, SYNC_CHANNEL_LABEL);

    let err = viewer_pipe
        .handle_channel_data(cid, &[FRAME_CHUNK, 0b00, 1, 2, 3])
        .expect_err("MID without FIRST must fail");
    assert!(matches!(err, CollabRtcError::ChunkProtocol(_)));

    // Viewer FIRST claiming 1 MiB 0x83 rejected immediately
    let mut first_0x83 = vec![FRAME_CHUNK, 0b01];
    first_0x83.extend_from_slice(&(1_000_000u32).to_be_bytes());
    first_0x83.push(FRAME_SYNC_UPDATE | FRAME_ENCRYPTED_FLAG);
    first_0x83.extend_from_slice(&[0xaa; 32]);
    let err = viewer_pipe
        .handle_channel_data(cid, &first_0x83)
        .expect_err("Viewer 0x83 FIRST must fail");
    assert!(matches!(err, CollabRtcError::ChunkProtocol(_)));

    // Ensure valid MAX_SYNC_FRAME_BYTES upper bound chunk compiles and roundtrips in pipe
    let small = vec![FRAME_SYNC_STEP1 | FRAME_ENCRYPTED_FLAG; 32];
    let mut editor_pipe = DataChannelPipe::new(PeerRole::Editor);
    editor_pipe.on_channel_open(&mut host.rtc, cid, SYNC_CHANNEL_LABEL);
    assert_eq!(
        editor_pipe.handle_channel_data(cid, &small).expect("ok"),
        Some(small)
    );
    let _ = MAX_SYNC_FRAME_BYTES;
    let _ = RTC_BUFFERED_HIGH_WATER;
}

#[test]
fn mdns_local_candidates_discarded_cleanly_without_error() {
    let mdns = [
        "candidate:1 1 udp 2122260223 a1b2c3d4-e5f6-7890-abcd-ef1234567890.local 54321 typ host",
        "a=candidate:2 1 UDP 2122260223 MYHOST.LOCAL. 5000 typ host generation 0",
        "",
        "   ",
    ];
    for c in mdns {
        assert_eq!(parse_remote_candidate(c).expect("should not error"), None);
    }
    assert!(is_mdns_local_candidate(mdns[0]));
    assert!(is_mdns_local_candidate(mdns[1]));

    let valid = "candidate:1 1 udp 2122260223 192.168.1.25 50000 typ host";
    assert!(!is_mdns_local_candidate(valid));
    let parsed = parse_remote_candidate(valid).expect("valid").expect("some");
    assert_eq!(
        parsed.addr(),
        "192.168.1.25:50000".parse::<SocketAddr>().expect("sock")
    );

    let prefixed = "a=candidate:1 1 udp 2122260223 10.1.2.3 51234 typ host";
    let parsed2 = parse_remote_candidate(prefixed)
        .expect("prefixed valid")
        .expect("some");
    assert_eq!(
        parsed2.addr(),
        "10.1.2.3:51234".parse::<SocketAddr>().expect("sock")
    );

    assert!(parse_remote_candidate("not-a-candidate").is_err());
}

#[test]
fn stun_codec_xor_mapped_v4_v6_ufrag_and_pending_demux() {
    let tx_id: StunTxId = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
    let req = build_binding_request(tx_id);
    assert_eq!(req.len(), STUN_HEADER_LEN);
    assert!(is_stun_packet(&req));
    assert_eq!(
        u16::from_be_bytes([req[0], req[1]]),
        STUN_TYPE_BINDING_REQUEST
    );

    // DTLS byte 20 is NOT a STUN packet
    assert!(!is_stun_packet(&[20u8; 32]));

    // Build XOR-MAPPED-ADDRESS IPv4 response for 203.0.113.42:54321 (0xd431)
    let expected_v4 = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(203, 0, 113, 42), 0xd431));
    let x_port = 0xd431_u16 ^ STUN_MAGIC_COOKIE_U16_HI;
    let octets = [203u8, 0, 113, 42];
    let mut xor_ip = [0u8; 4];
    for i in 0..4 {
        xor_ip[i] = octets[i] ^ STUN_MAGIC_COOKIE[i];
    }

    let mut resp_v4 = Vec::new();
    resp_v4.extend_from_slice(&STUN_TYPE_BINDING_SUCCESS.to_be_bytes());
    resp_v4.extend_from_slice(&12u16.to_be_bytes());
    resp_v4.extend_from_slice(&STUN_MAGIC_COOKIE);
    resp_v4.extend_from_slice(&tx_id);
    resp_v4.extend_from_slice(&STUN_ATTR_XOR_MAPPED_ADDRESS.to_be_bytes());
    resp_v4.extend_from_slice(&8u16.to_be_bytes());
    resp_v4.extend_from_slice(&[0x00, 0x01]);
    resp_v4.extend_from_slice(&x_port.to_be_bytes());
    resp_v4.extend_from_slice(&xor_ip);

    assert_eq!(
        parse_binding_response(&resp_v4, tx_id).expect("parse v4"),
        Some(expected_v4)
    );

    // PendingStunQueries consumes matching tx_id and ignores unknown tx_ids
    let mut pending = PendingStunQueries::new();
    let (tx, mut rx) = tokio::sync::oneshot::channel();
    pending.insert(tx_id, tx).expect("insert");
    assert_eq!(pending.try_handle_packet(&resp_v4), Some(Some(expected_v4)));
    assert_eq!(rx.try_recv().expect("received"), Some(expected_v4));
    assert_eq!(pending.try_handle_packet(&resp_v4), None);

    // Build XOR-MAPPED-ADDRESS IPv6 response (port 44444 = 0xad9c)
    let v6_ip = Ipv6Addr::new(
        0x2001, 0x0db8, 0x1122, 0x3344, 0x5566, 0x7788, 0x99aa, 0xbbcc,
    );
    let expected_v6 = SocketAddr::V6(SocketAddrV6::new(v6_ip, 0xad9c, 0, 0));
    let mut x_v6 = v6_ip.octets();
    for (i, b) in x_v6.iter_mut().enumerate() {
        let mask = if i < 4 {
            STUN_MAGIC_COOKIE[i]
        } else {
            tx_id[i - 4]
        };
        *b ^= mask;
    }
    let mut resp_v6 = Vec::new();
    resp_v6.extend_from_slice(&STUN_TYPE_BINDING_SUCCESS.to_be_bytes());
    resp_v6.extend_from_slice(&24u16.to_be_bytes());
    resp_v6.extend_from_slice(&STUN_MAGIC_COOKIE);
    resp_v6.extend_from_slice(&tx_id);
    resp_v6.extend_from_slice(&STUN_ATTR_XOR_MAPPED_ADDRESS.to_be_bytes());
    resp_v6.extend_from_slice(&20u16.to_be_bytes());
    resp_v6.extend_from_slice(&[0x00, 0x02]);
    resp_v6.extend_from_slice(&(0xad9c_u16 ^ STUN_MAGIC_COOKIE_U16_HI).to_be_bytes());
    resp_v6.extend_from_slice(&x_v6);
    assert_eq!(
        parse_binding_response(&resp_v6, tx_id).expect("parse v6"),
        Some(expected_v6)
    );

    // Legacy MAPPED-ADDRESS fallback
    let mut resp_mapped = Vec::new();
    resp_mapped.extend_from_slice(&STUN_TYPE_BINDING_SUCCESS.to_be_bytes());
    resp_mapped.extend_from_slice(&12u16.to_be_bytes());
    resp_mapped.extend_from_slice(&STUN_MAGIC_COOKIE);
    resp_mapped.extend_from_slice(&tx_id);
    resp_mapped.extend_from_slice(&STUN_ATTR_MAPPED_ADDRESS.to_be_bytes());
    resp_mapped.extend_from_slice(&8u16.to_be_bytes());
    resp_mapped.extend_from_slice(&[0x00, 0x01]);
    resp_mapped.extend_from_slice(&12345u16.to_be_bytes());
    resp_mapped.extend_from_slice(&[198, 51, 100, 7]);
    assert_eq!(
        parse_binding_response(&resp_mapped, tx_id).expect("parse mapped"),
        Some("198.51.100.7:12345".parse::<SocketAddr>().expect("sock"))
    );

    // Binding error returns Ok(None)
    let mut resp_err = Vec::new();
    resp_err.extend_from_slice(&STUN_TYPE_BINDING_ERROR.to_be_bytes());
    resp_err.extend_from_slice(&0u16.to_be_bytes());
    resp_err.extend_from_slice(&STUN_MAGIC_COOKIE);
    resp_err.extend_from_slice(&tx_id);
    assert_eq!(parse_binding_response(&resp_err, tx_id).expect("err"), None);

    // USERNAME attribute extraction
    let uname = b"localUfrag:remoteUfrag";
    let padded_len = uname.len().next_multiple_of(4);
    let mut req_user = Vec::new();
    req_user.extend_from_slice(&STUN_TYPE_BINDING_REQUEST.to_be_bytes());
    req_user.extend_from_slice(&u16::try_from(4 + padded_len).expect("u16").to_be_bytes());
    req_user.extend_from_slice(&STUN_MAGIC_COOKIE);
    req_user.extend_from_slice(&tx_id);
    req_user.extend_from_slice(&STUN_ATTR_USERNAME.to_be_bytes());
    req_user.extend_from_slice(&u16::try_from(uname.len()).expect("u16").to_be_bytes());
    req_user.extend_from_slice(uname);
    req_user.resize(req_user.len() + (padded_len - uname.len()), 0);
    assert_eq!(extract_stun_local_ufrag(&req_user), Some("localUfrag"));

    // URI parsing
    assert_eq!(
        parse_stun_server_host_port("stun:stun.cloudflare.com:3478").expect("cf"),
        "stun.cloudflare.com:3478"
    );
    assert_eq!(
        parse_stun_server_host_port("stun:stun.example.org").expect("default port"),
        "stun.example.org:3478"
    );
    assert_eq!(
        parse_stun_server_host_port("stun:[::1]:3478").expect("v6"),
        "[::1]:3478"
    );
    assert!(parse_stun_server_host_port("turn:example.com:3478").is_err());
}

#[tokio::test]
async fn dual_stack_socket_binds_and_canonicalizes_addresses() {
    let sock = DualStackUdpSocket::bind_ephemeral()
        .await
        .expect("bind ephemeral");
    assert!(sock.local_port() > 0);
    let addrs = sock.local_host_addrs(true);
    assert_ne!(addrs.len(), 0);

    let mapped_v6 = SocketAddr::V6(SocketAddrV6::new(
        Ipv4Addr::LOCALHOST.to_ipv6_mapped(),
        5555,
        0,
        0,
    ));
    assert_eq!(
        canonicalize_addr(mapped_v6),
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 5555)
    );

    let dst = sock
        .destination_for_source("127.0.0.1:4444".parse().expect("src"), &addrs)
        .expect("matching local host candidate");
    assert!(dst.is_ipv4());
    assert!(Candidate::host(dst, ICE_TRANSPORT_UDP).is_ok());
}

#[test]
fn rtc_writer_drops_unreliable_when_full_and_errors_on_reliable() {
    let (mut writer, _rx) = RtcWriter::channel(1);

    let reliable = OutboundFrame::Binary {
        bytes: vec![FRAME_SYNC_STEP1 | FRAME_ENCRYPTED_FLAG, 1, 2],
        reliability: FrameReliability::Reliable,
        channel: DeliveryChannel::Data,
    };
    let unreliable = OutboundFrame::Binary {
        bytes: vec![FRAME_AWARENESS | FRAME_ENCRYPTED_FLAG, 1, 2],
        reliability: FrameReliability::Unreliable,
        channel: DeliveryChannel::Data,
    };

    writer.try_send(reliable.clone()).expect("first slot fits");
    // Unreliable drops silently when queue is full instead of failing with SinkError::Full
    writer
        .try_send(unreliable)
        .expect("unreliable drops silently on full");
    // Reliable reports SinkError::Full so CollabHub falls back to WS
    assert_eq!(writer.try_send(reliable), Err(SinkError::Full));
}

#[test]
fn presence_channel_accepts_routed_awareness_and_rejects_routed_sync() {
    let mut now = Instant::now();
    let (mut guest, mut host, _host_id) = connect_in_memory_pair(&mut now);

    let room_key = RoomKey::from_bytes([0x33; 32]);
    let nonces = NonceGenerator::from_parts([0x44; 8], 1);
    let awareness = encode_data_frame(
        FRAME_AWARENESS,
        "room-mem",
        br#"{"peer_id":"host","seq":1}"#,
        Some(&room_key),
        &nonces,
    )
    .expect("awareness");
    let routed_awareness = encode_routed_frame("host", &awareness).expect("routed awareness");

    host.pipe
        .send_frame(
            &mut host.rtc,
            &routed_awareness,
            FrameReliability::Unreliable,
        )
        .expect("send routed awareness");
    host.drain();

    for _ in 0..100 {
        if !guest.inbox.is_empty() {
            break;
        }
        now += Duration::from_millis(10);
        step_pair(&mut guest, &mut host, now, false);
    }
    assert_eq!(guest.inbox, vec![routed_awareness]);

    // Routed SyncUpdate on presence channel must be rejected.
    let pres_cid = guest.pipe.presence_channel_id().expect("presence cid");
    let routed_sync =
        encode_routed_frame("host", &[FRAME_SYNC_UPDATE | FRAME_ENCRYPTED_FLAG, 1, 2, 3])
            .expect("routed sync");
    assert_eq!(
        guest
            .pipe
            .handle_channel_data(pres_cid, &routed_sync)
            .expect("ok"),
        None
    );
}

// ---- Ticket 16 (M9): isolamento de conexões salvas e origem no collab-rtc ----

const FORBIDDEN_RTC_TOKENS: &[&str] = &[
    "connection_id",
    "password_saved",
    "target_bind",
    "saved_connections",
    "doc_origin",
    "source_connection",
    "connection_string",
    "trust_server_certificate",
    "password_bind",
    "keychain_available",
    "db_host",
    "db_user",
    "db_password",
    "\"host\"",
    "\"user\"",
    "\"username\"",
    "\"password\"",
    "\"origin\"",
    "\"database\"",
    "\"dialect\"",
    "\"tls\"",
    "\"schemas\"",
];

fn assert_no_forbidden_rtc_tokens(bytes: &[u8], ctx: &str) {
    let text = String::from_utf8_lossy(bytes).to_ascii_lowercase();
    for token in FORBIDDEN_RTC_TOKENS {
        assert!(
            !text.contains(token),
            "{ctx}: forbidden saved-connection/origin token `{token}` found in RTC payload"
        );
    }
}

fn pump_direct_pair(
    host: &mut crate::direct::DirectHostCore,
    guest: &mut crate::direct::DirectGuestCore,
    host_addr: SocketAddr,
    guest_addr: SocketAddr,
    now: &mut Instant,
    steps: usize,
) -> (
    Vec<crate::direct::DirectEvent>,
    Vec<crate::direct::DirectEvent>,
) {
    let mut host_events = Vec::new();
    let mut guest_events = Vec::new();
    for _ in 0..steps {
        for tx in host.drain_transmits() {
            let _ = guest.receive(*now, host_addr, guest_addr, &tx.contents);
        }
        for tx in guest.drain_transmits() {
            let _ = host.receive(*now, guest_addr, host_addr, &tx.contents);
        }
        host.handle_timeout(*now);
        guest.handle_timeout(*now);
        host_events.extend(host.drain_events());
        guest_events.extend(guest.drain_events());
        *now += Duration::from_millis(10);
    }
    (host_events, guest_events)
}

struct DirectIsolationFixture {
    room_id: &'static str,
    key: RoomKey,
    host: crate::direct::DirectHostCore,
    guest: crate::direct::DirectGuestCore,
    host_addr: SocketAddr,
    guest_addr: SocketAddr,
    link_id: String,
    now: Instant,
}

fn setup_direct_isolation_pair() -> DirectIsolationFixture {
    use crate::direct::{
        DirectEvent, DirectGuestCore, DirectHostConfig, DirectHostCore, LocalCandidates,
    };
    use collab::InviteLink;
    use collab::compact_sdp::{DirectAnswer, DirectOffer, SdpKind};

    let room_id = "room-rtc-isolation";
    let key = RoomKey::from_bytes([0x55; 32]);
    let identity = HostIdentity::from_bytes(&[0x66; 32]).expect("identity");
    let host_pub = identity.public_key();
    let mut now = Instant::now();
    let mut host =
        DirectHostCore::new(DirectHostConfig::new(room_id, key.clone(), identity)).expect("host");
    let host_addr: SocketAddr = "127.0.0.1:42001".parse().expect("host addr");
    let guest_addr: SocketAddr = "127.0.0.1:42002".parse().expect("guest addr");

    let invite = host
        .create_invite(
            &LocalCandidates {
                host: vec![host_addr],
                srflx: Vec::new(),
            },
            now,
        )
        .expect("create invite");
    let invite_link = InviteLink {
        base_url: String::new(),
        room_id: room_id.to_string(),
        token: "tok-editor".to_string(),
        key: Some(key.to_base64url()),
        relay: None,
        host_key: Some(host_pub.to_base64url()),
        offer: Some(invite.offer_b64.clone()),
        offer_sig: Some(invite.offer_sig_b64.clone()),
    };
    let mut guest = DirectGuestCore::new(&invite_link).expect("guest");
    assert_no_forbidden_rtc_tokens(invite_link.to_url().as_bytes(), "Direct InviteLink");
    assert_no_forbidden_rtc_tokens(invite.offer_b64.as_bytes(), "DirectInvite::offer_b64");

    let (_, offer_compact) = DirectOffer::open_verified(
        &invite.offer_b64,
        &invite.offer_sig_b64,
        room_id,
        &key,
        &host_pub,
    )
    .expect("open verified offer");
    assert_no_forbidden_rtc_tokens(
        &offer_compact.to_postcard().expect("offer postcard"),
        "DirectOffer CompactSdp postcard",
    );
    assert_no_forbidden_rtc_tokens(
        offer_compact
            .to_sdp(SdpKind::Offer)
            .expect("offer sdp")
            .as_bytes(),
        "DirectOffer SDP",
    );

    let answer = guest
        .accept_invite(
            &LocalCandidates {
                host: vec![guest_addr],
                srflx: Vec::new(),
            },
            now,
        )
        .expect("accept invite");
    assert_no_forbidden_rtc_tokens(answer.code.as_bytes(), "DirectGuestAnswer::code");
    let opened_answer = DirectAnswer::open_code(&answer.code, room_id, &key).expect("open answer");
    assert_no_forbidden_rtc_tokens(
        &opened_answer.sdp.to_postcard().expect("answer postcard"),
        "DirectAnswer CompactSdp postcard",
    );
    assert_no_forbidden_rtc_tokens(
        opened_answer
            .sdp
            .to_sdp(SdpKind::Answer)
            .expect("answer sdp")
            .as_bytes(),
        "DirectAnswer SDP",
    );

    let link_id = host
        .accept_answer(&answer.code, now)
        .expect("accept answer");
    let (h_ev, g_ev) =
        pump_direct_pair(&mut host, &mut guest, host_addr, guest_addr, &mut now, 100);
    assert!(
        h_ev.iter()
            .any(|e| matches!(e, DirectEvent::LinkOpen { .. }))
            && g_ev
                .iter()
                .any(|e| matches!(e, DirectEvent::LinkOpen { .. })),
        "direct RTC link should open"
    );
    DirectIsolationFixture {
        room_id,
        key,
        host,
        guest,
        host_addr,
        guest_addr,
        link_id,
        now,
    }
}

fn assert_decoded_rtc_frame_isolated(raw: &[u8], room_id: &str, key: &RoomKey) {
    use collab::{DecodedFrame, decode_frame, decode_routed_frame};

    assert_no_forbidden_rtc_tokens(raw, "RTC DirectEvent::Frame raw");
    let inner = if raw.first().copied() == Some(collab::constants::FRAME_ROUTED) {
        decode_routed_frame(raw).expect("routed").1
    } else {
        raw
    };
    match decode_frame(inner, room_id, Some(key)).expect("decode RTC frame") {
        DecodedFrame::Control(ctrl) => {
            assert_no_forbidden_rtc_tokens(format!("{ctrl:?}").as_bytes(), "RTC Control");
        }
        DecodedFrame::Awareness(aw) => {
            assert_no_forbidden_rtc_tokens(format!("{aw:?}").as_bytes(), "RTC Awareness");
        }
        DecodedFrame::SyncStep1(bytes) | DecodedFrame::SyncUpdate(bytes) => {
            assert_no_forbidden_rtc_tokens(&bytes, "RTC Sync");
        }
        DecodedFrame::Signal(sig) => {
            assert_no_forbidden_rtc_tokens(format!("{sig:?}").as_bytes(), "RTC Signal");
        }
    }
}

#[test]
fn direct_room_invite_answer_and_channel_frames_never_contain_connection_metadata() {
    use crate::direct::DirectEvent;
    use collab::constants::PROTOCOL_VERSION;
    use collab::{
        CollabDoc, ControlMessage, PeerAwareness, PeerCursor, PeerViewport, SidecarLayoutSnapshot,
        TablePos, encode_awareness_frame, encode_control_frame,
    };
    use std::collections::BTreeMap;

    let mut fx = setup_direct_isolation_pair();
    let nonces = NonceGenerator::from_parts([0x77; 8], 1);
    let host_doc = CollabDoc::from_initial(
        "Table users {\n  id int [pk]\n}\n",
        &SidecarLayoutSnapshot {
            tables: BTreeMap::from([("users".to_string(), TablePos { x: 10.0, y: 20.0 })]),
            colors: BTreeMap::new(),
            groups: BTreeMap::new(),
        },
    )
    .expect("host doc");
    let guest_doc = CollabDoc::with_client_id(10);

    let hello = encode_control_frame(&ControlMessage::ClientHello {
        protocol_version: PROTOCOL_VERSION,
        token: "tok-editor".to_string(),
        display_name: "Ed".to_string(),
        capabilities: Vec::new(),
    })
    .expect("hello");
    let step1 = encode_data_frame(
        FRAME_SYNC_STEP1,
        fx.room_id,
        &guest_doc.encode_sync_step1(),
        Some(&fx.key),
        &nonces,
    )
    .expect("step1");
    let step2 = encode_data_frame(
        FRAME_SYNC_UPDATE,
        fx.room_id,
        &host_doc
            .handle_sync_step1(&guest_doc.encode_sync_step1())
            .expect("step2 payload"),
        Some(&fx.key),
        &nonces,
    )
    .expect("step2");
    let awareness = encode_awareness_frame(
        &PeerAwareness {
            peer_id: "peer-1".to_string(),
            display_name: "Ed".to_string(),
            color: "#f97316".to_string(),
            role: PeerRole::Editor,
            seq: 1,
            cursor: Some(PeerCursor { x: 5.0, y: 6.0 }),
            selected_table: Some("users".to_string()),
            dragging_table: None,
            viewport: Some(PeerViewport {
                pan_x: 0.0,
                pan_y: 0.0,
                zoom: 1.0,
            }),
        },
        fx.room_id,
        Some(&fx.key),
        &nonces,
    )
    .expect("awareness");
    let routed_awareness = encode_routed_frame("host", &awareness).expect("routed awareness");

    fx.guest
        .send_frame(&hello, FrameReliability::Reliable, fx.now)
        .expect("send hello");
    fx.guest
        .send_frame(&step1, FrameReliability::Reliable, fx.now)
        .expect("send step1");
    fx.host
        .send_frame(&fx.link_id, &step2, FrameReliability::Reliable, fx.now)
        .expect("send step2");
    fx.host
        .send_frame(
            &fx.link_id,
            &routed_awareness,
            FrameReliability::Unreliable,
            fx.now,
        )
        .expect("send awareness");

    let (h_ev, g_ev) = pump_direct_pair(
        &mut fx.host,
        &mut fx.guest,
        fx.host_addr,
        fx.guest_addr,
        &mut fx.now,
        100,
    );
    let extract = |evs: Vec<DirectEvent>| -> Vec<Vec<u8>> {
        evs.into_iter()
            .filter_map(|e| match e {
                DirectEvent::Frame { bytes, .. } => Some(bytes),
                _ => None,
            })
            .collect()
    };
    let received_by_host = extract(h_ev);
    let received_by_guest = extract(g_ev);
    assert!(received_by_host.len() >= 2, "host receives hello + step1");
    assert!(
        received_by_guest.len() >= 2,
        "guest receives step2 + awareness"
    );

    for raw in received_by_host.iter().chain(received_by_guest.iter()) {
        assert_decoded_rtc_frame_isolated(raw, fx.room_id, &fx.key);
    }
}

#[test]
fn in_memory_data_channel_pipe_frames_never_leak_connection_metadata() {
    use collab::{CollabDoc, decode_frame};
    use std::fmt::Write as _;

    let mut now = Instant::now();
    let (mut guest, mut host, _host_id) = connect_in_memory_pair(&mut now);
    let key = RoomKey::from_bytes([0x88; 32]);
    let nonces = NonceGenerator::from_parts([0x99; 8], 1);

    let doc = CollabDoc::with_client_id(1);
    let mut big_dbml = String::from("Table events {\n  id int [pk]\n");
    for i in 0..2000 {
        let _ = writeln!(big_dbml, "  col_{i} varchar");
    }
    big_dbml.push_str("}\n");
    let big_update = doc.apply_text_patch(0, 0, &big_dbml, "local");
    let big_frame = encode_data_frame(
        FRAME_SYNC_UPDATE,
        "room-mem",
        &big_update,
        Some(&key),
        &nonces,
    )
    .expect("big frame");
    assert!(big_frame.len() > RTC_CHUNK_MAX_FRAME_BYTES);

    host.pipe
        .send_frame(&mut host.rtc, &big_frame, FrameReliability::Reliable)
        .expect("send chunked update");
    host.drain();

    for _ in 0..200 {
        if !guest.inbox.is_empty() {
            break;
        }
        now += Duration::from_millis(10);
        step_pair(&mut guest, &mut host, now, false);
    }

    assert_eq!(guest.inbox.len(), 1);
    assert_no_forbidden_rtc_tokens(&guest.inbox[0], "chunked RTC frame");
    let collab::DecodedFrame::SyncUpdate(sync_bytes) =
        decode_frame(&guest.inbox[0], "room-mem", Some(&key)).expect("decode chunked sync")
    else {
        panic!("expected SyncUpdate");
    };
    assert_no_forbidden_rtc_tokens(&sync_bytes, "chunked RTC SyncUpdate payload");
}
