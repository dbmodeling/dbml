//! Executes the shared `collab::conformance` battery against the real CLI Host.

use std::sync::Arc;
use std::time::Duration;

use collab::conformance::{
    ConformanceActorHost, ConformanceActorPeer, ConformanceDriver, ConformanceWsConn,
    ConformanceWsHost,
};
use collab::hub::{JoinReply, OutboundFrame as HubOutbound};
use collab::{CollabDoc, InviteLink, NonceGenerator, PeerRole, RoomKey, SidecarLayoutSnapshot};
use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message as WsMsg;

use crate::room::{
    HostPersistence, OutboundFrame, RecentFlushRing, RoomCommand, RoomHub, actor, http,
};

const ACTOR_MAILBOX: usize = 256;

struct CliDriver {
    rt: tokio::runtime::Runtime,
}

impl CliDriver {
    fn new() -> Self {
        Self {
            rt: tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .expect("tokio runtime"),
        }
    }
}

impl ConformanceDriver for CliDriver {
    fn start_ws_host(
        &self,
        initial_dbml: &str,
        initial_layout: &SidecarLayoutSnapshot,
    ) -> Result<Box<dyn ConformanceWsHost>, String> {
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let dbml_path = dir.path().join("schema.dbml");
        let layout_path = dir.path().join("schema.dbml.layout.json");
        std::fs::write(&dbml_path, initial_dbml).map_err(|e| e.to_string())?;

        let hub = RoomHub::default();
        let (info, addr) = self.rt.block_on(async {
            let info = hub
                .start_host_room(
                    "http://127.0.0.1:0",
                    initial_dbml,
                    initial_layout,
                    dbml_path,
                    layout_path,
                    None,
                )
                .map_err(|e| e.to_string())?;
            let listener = TcpListener::bind("127.0.0.1:0")
                .await
                .map_err(|e| e.to_string())?;
            let addr = listener.local_addr().map_err(|e| e.to_string())?;
            let app = http::create_relay_router(hub.clone(), false);
            tokio::spawn(async move {
                let _ = axum::serve(listener, app).await;
            });
            Ok::<_, String>((info, addr))
        })?;

        let editor_link = InviteLink::parse(&info.editor_url).map_err(|e| e.to_string())?;
        let viewer_link = InviteLink::parse(&info.viewer_url).map_err(|e| e.to_string())?;
        let room_key = RoomKey::from_base64url(&info.key).map_err(|e| e.to_string())?;

        Ok(Box::new(CliWsHost {
            rt: self.rt.handle().clone(),
            hub,
            _dir: dir,
            addr,
            room_id: info.room_id,
            host_token: info.host_token,
            editor_token: editor_link.token,
            viewer_token: viewer_link.token,
            room_key,
        }))
    }

    fn start_actor_host(
        &self,
        room_id: &str,
        initial_dbml: &str,
        room_key: RoomKey,
    ) -> Result<Box<dyn ConformanceActorHost>, String> {
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let persistence = HostPersistence {
            dbml_path: dir.path().join("schema.dbml"),
            layout_path: dir.path().join("schema.dbml.layout.json"),
            recent_hashes: Arc::new(RecentFlushRing::default()),
        };
        let doc = CollabDoc::from_initial(initial_dbml, &SidecarLayoutSnapshot::default())
            .map_err(|e| e.to_string())?;
        let nonces = NonceGenerator::new().map_err(|e| e.to_string())?;
        let (tx, rx) = mpsc::channel(ACTOR_MAILBOX);
        let room = room_id.to_string();
        self.rt.spawn(actor::run_host_room_actor(
            room,
            doc,
            room_key.clone(),
            nonces,
            persistence,
            rx,
        ));
        Ok(Box::new(CliActorHost {
            rt: self.rt.handle().clone(),
            _dir: dir,
            tx,
            room_id: room_id.to_string(),
            room_key,
        }))
    }
}

struct CliWsHost {
    rt: tokio::runtime::Handle,
    hub: RoomHub,
    _dir: tempfile::TempDir,
    addr: std::net::SocketAddr,
    room_id: String,
    host_token: String,
    editor_token: String,
    viewer_token: String,
    room_key: RoomKey,
}

impl ConformanceWsHost for CliWsHost {
    fn room_id(&self) -> &str {
        &self.room_id
    }

    fn host_token(&self) -> &str {
        &self.host_token
    }

    fn editor_token(&self) -> &str {
        &self.editor_token
    }

    fn viewer_token(&self) -> &str {
        &self.viewer_token
    }

    fn room_key(&self) -> &RoomKey {
        &self.room_key
    }

    fn connect(&self) -> Result<Box<dyn ConformanceWsConn>, String> {
        let url = format!("ws://{}/ws/room/{}", self.addr, self.room_id);
        let (ws, _) = self
            .rt
            .block_on(tokio_tungstenite::connect_async(&url))
            .map_err(|e| e.to_string())?;
        Ok(Box::new(CliWsConn {
            rt: self.rt.clone(),
            ws,
        }))
    }

    fn stop_room(&self, reason: &str) {
        self.hub.stop_room(&self.room_id, reason);
    }
}

type TestWs =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

struct CliWsConn {
    rt: tokio::runtime::Handle,
    ws: TestWs,
}

impl ConformanceWsConn for CliWsConn {
    fn send_binary(&mut self, bytes: Vec<u8>) -> Result<(), String> {
        self.rt
            .block_on(self.ws.send(WsMsg::Binary(bytes.into())))
            .map_err(|e| e.to_string())
    }

    fn send_text(&mut self, text: &str) -> Result<(), String> {
        self.rt
            .block_on(self.ws.send(WsMsg::Text(text.to_string().into())))
            .map_err(|e| e.to_string())
    }

    fn recv_binary(&mut self, timeout: Duration) -> Option<Vec<u8>> {
        self.rt.block_on(async {
            loop {
                match tokio::time::timeout(timeout, self.ws.next()).await {
                    Ok(Some(Ok(WsMsg::Binary(bytes)))) => return Some(bytes.to_vec()),
                    Ok(Some(Ok(WsMsg::Ping(_) | WsMsg::Pong(_)))) => {}
                    _ => return None,
                }
            }
        })
    }

    fn recv_close_code(&mut self, timeout: Duration) -> Option<u16> {
        self.rt.block_on(async {
            let deadline = tokio::time::Instant::now() + timeout;
            loop {
                let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
                if remaining.is_zero() {
                    return None;
                }
                match tokio::time::timeout(remaining, self.ws.next()).await {
                    Ok(Some(Ok(WsMsg::Close(Some(frame))))) => return Some(u16::from(frame.code)),
                    Ok(Some(Ok(_))) => {}
                    _ => return None,
                }
            }
        })
    }
}

struct CliActorHost {
    rt: tokio::runtime::Handle,
    _dir: tempfile::TempDir,
    tx: mpsc::Sender<RoomCommand>,
    room_id: String,
    room_key: RoomKey,
}

impl CliActorHost {
    fn snapshot(&self) -> Option<crate::room::RoomActivitySnapshot> {
        self.rt.block_on(async {
            let (reply, reply_rx) = oneshot::channel();
            self.tx.send(RoomCommand::Snapshot { reply }).await.ok()?;
            reply_rx.await.ok()
        })
    }
}

impl ConformanceActorHost for CliActorHost {
    fn join(
        &mut self,
        role: PeerRole,
        display_name: &str,
        queue_cap: usize,
    ) -> Result<(JoinReply, Box<dyn ConformanceActorPeer>), String> {
        let (writer, rx) = mpsc::channel(queue_cap);
        let weak_tx = writer.downgrade();
        let (reply, reply_rx) = oneshot::channel();
        self.rt
            .block_on(self.tx.send(RoomCommand::JoinPeer {
                role,
                display_name: display_name.to_string(),
                capabilities: Vec::new(),
                writer,
                reply,
            }))
            .map_err(|e| e.to_string())?;
        let joined = self
            .rt
            .block_on(reply_rx)
            .map_err(|e| e.to_string())?
            .map_err(|code| format!("join rejected: {code}"))?;
        Ok((
            joined,
            Box::new(CliActorPeer {
                rt: self.rt.clone(),
                weak_tx,
                rx,
            }),
        ))
    }

    fn inbound(&mut self, peer_id: &str, bytes: Vec<u8>) {
        let _ = self.rt.block_on(self.tx.send(RoomCommand::InboundFrame {
            peer_id: peer_id.to_string(),
            bytes,
        }));
    }

    fn leave(&mut self, peer_id: &str) {
        let _ = self.rt.block_on(self.tx.send(RoomCommand::LeavePeer {
            peer_id: peer_id.to_string(),
        }));
    }

    fn close_room(&mut self, reason: &str) {
        let _ = self.rt.block_on(self.tx.send(RoomCommand::CloseRoom {
            reason: reason.to_string(),
        }));
    }

    fn peer_count(&self) -> usize {
        self.snapshot().map_or(0, |s| s.peer_count)
    }

    fn contains_peer(&self, peer_id: &str) -> bool {
        self.snapshot()
            .is_some_and(|s| s.peers.iter().any(|p| p.peer_id == peer_id))
    }

    fn doc_text(&self) -> String {
        let (writer, mut rx) = mpsc::channel(16);
        let (reply, reply_rx) = oneshot::channel();
        if self
            .rt
            .block_on(self.tx.send(RoomCommand::JoinPeer {
                role: PeerRole::Viewer,
                display_name: "Probe".into(),
                capabilities: Vec::new(),
                writer,
                reply,
            }))
            .is_err()
        {
            return String::new();
        }
        let Ok(Ok(joined)) = self.rt.block_on(reply_rx) else {
            return String::new();
        };
        let probe_doc = CollabDoc::with_client_id(999);
        let nonces = NonceGenerator::new().expect("nonces");
        let step1 = collab::encode_data_frame(
            collab::constants::FRAME_SYNC_STEP1,
            &self.room_id,
            &probe_doc.encode_sync_step1(),
            Some(&self.room_key),
            &nonces,
        )
        .expect("step1");
        let _ = self.rt.block_on(self.tx.send(RoomCommand::InboundFrame {
            peer_id: joined.peer_info.peer_id.clone(),
            bytes: step1,
        }));
        while let Ok(Some(frame)) = self
            .rt
            .block_on(async { tokio::time::timeout(Duration::from_secs(1), rx.recv()).await })
        {
            if let OutboundFrame::Binary(bytes) = frame
                && let Ok(collab::DecodedFrame::SyncUpdate(step2)) =
                    collab::decode_frame(&bytes, &self.room_id, Some(&self.room_key))
            {
                let _ = probe_doc.apply_sync_update(&step2);
                break;
            }
        }
        let _ = self.rt.block_on(self.tx.send(RoomCommand::LeavePeer {
            peer_id: joined.peer_info.peer_id,
        }));
        probe_doc.dbml_text()
    }
}

struct CliActorPeer {
    rt: tokio::runtime::Handle,
    weak_tx: mpsc::WeakSender<OutboundFrame>,
    rx: mpsc::Receiver<OutboundFrame>,
}

fn to_hub_outbound(frame: OutboundFrame) -> HubOutbound {
    match frame {
        OutboundFrame::Binary(bytes) => {
            let (reliability, channel) = collab::hub::classify_frame(&bytes);
            HubOutbound::Binary {
                bytes,
                reliability,
                channel,
            }
        }
        OutboundFrame::Close { code, reason } => HubOutbound::Close { code, reason },
    }
}

impl ConformanceActorPeer for CliActorPeer {
    fn drain_frames(&mut self) -> Vec<HubOutbound> {
        let mut out = Vec::new();
        while let Ok(frame) = self.rx.try_recv() {
            out.push(to_hub_outbound(frame));
        }
        out
    }

    fn recv_frame(&mut self, timeout: Duration) -> Option<HubOutbound> {
        self.rt
            .block_on(async { tokio::time::timeout(timeout, self.rx.recv()).await })
            .ok()
            .flatten()
            .map(to_hub_outbound)
    }

    fn try_fill_one(&self, frame: HubOutbound) -> Result<(), String> {
        let msg = match frame {
            HubOutbound::Binary { bytes, .. } => OutboundFrame::Binary(bytes),
            HubOutbound::Close { code, reason } => OutboundFrame::Close { code, reason },
        };
        let tx = self
            .weak_tx
            .upgrade()
            .ok_or_else(|| "peer writer closed".to_string())?;
        tx.try_send(msg).map_err(|e| e.to_string())
    }
}

#[test]
fn cli_host_passes_shared_conformance_suite() {
    let driver = CliDriver::new();
    collab::conformance::run_all(&driver);
}
