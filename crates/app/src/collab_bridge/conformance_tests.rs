//! Executes the shared `collab::conformance` battery against the real Desktop embedded Host.

use std::sync::Arc;
use std::time::{Duration, Instant};

use collab::conformance::{
    ConformanceActorHost, ConformanceActorPeer, ConformanceDriver, ConformanceWsConn,
    ConformanceWsHost,
};
use collab::hub::{JoinReply, OutboundFrame as HubOutbound};
use collab::{CollabDoc, InviteLink, NonceGenerator, PeerRole, RoomKey, SidecarLayoutSnapshot};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message as WsMsg;

use super::host::{HostActorMsg, HostOutbound, HostRoom, HostSetup, run_embedded_host};
use super::{BridgeCommand, CollabEvent, CollabHostMode, EventSink, RoomCreds, client};
use crate::constants::COLLAB_CMD_QUEUE_CAP;

struct DesktopDriver {
    rt: tokio::runtime::Runtime,
}

impl DesktopDriver {
    fn new() -> Self {
        Self {
            rt: tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .expect("tokio runtime"),
        }
    }
}

impl ConformanceDriver for DesktopDriver {
    fn start_ws_host(
        &self,
        initial_dbml: &str,
        initial_layout: &SidecarLayoutSnapshot,
    ) -> Result<Box<dyn ConformanceWsHost>, String> {
        let creds = RoomCreds::generate().map_err(|e| e.to_string())?;
        let doc =
            CollabDoc::from_initial(initial_dbml, initial_layout).map_err(|e| e.to_string())?;
        let nonces = NonceGenerator::new().map_err(|e| e.to_string())?;
        let setup = HostSetup::new(&creds, doc, nonces, CollabHostMode::Localhost, "Host");

        let (cmd_tx, cmd_rx) = mpsc::channel(COLLAB_CMD_QUEUE_CAP);
        let sink = Arc::new(EventSink::default());
        let sink_clone = sink.clone();
        self.rt.spawn(run_embedded_host(setup, cmd_rx, sink_clone));

        let deadline = Instant::now() + Duration::from_secs(3);
        let editor_url = loop {
            if let Some(url) = sink.drain().into_iter().find_map(|ev| match ev {
                CollabEvent::Connected {
                    editor_url: Some(e),
                    ..
                } => Some(e),
                _ => None,
            }) {
                break url;
            }
            if Instant::now() >= deadline {
                return Err("timed out waiting for Desktop embedded host to bind".to_string());
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let parsed = InviteLink::parse(&editor_url).map_err(|e| e.to_string())?;
        let ws_url = client::room_ws_url(&parsed.room_id, None, &parsed.base_url);

        Ok(Box::new(DesktopWsHost {
            rt: self.rt.handle().clone(),
            cmd_tx,
            ws_url,
            room_id: creds.room_id,
            host_token: creds.host_token,
            editor_token: creds.editor_token,
            viewer_token: creds.viewer_token,
            room_key: creds.key,
        }))
    }

    fn start_actor_host(
        &self,
        room_id: &str,
        initial_dbml: &str,
        room_key: RoomKey,
    ) -> Result<Box<dyn ConformanceActorHost>, String> {
        let doc = CollabDoc::from_initial(initial_dbml, &SidecarLayoutSnapshot::default())
            .map_err(|e| e.to_string())?;
        let nonces = NonceGenerator::new().map_err(|e| e.to_string())?;
        let sink = Arc::new(EventSink::default());
        let room = HostRoom::new(room_id.to_string(), doc, room_key, nonces, "Host", sink);
        Ok(Box::new(DesktopActorHost {
            rt: self.rt.handle().clone(),
            room,
        }))
    }
}

struct DesktopWsHost {
    rt: tokio::runtime::Handle,
    cmd_tx: mpsc::Sender<BridgeCommand>,
    ws_url: String,
    room_id: String,
    host_token: String,
    editor_token: String,
    viewer_token: String,
    room_key: RoomKey,
}

impl ConformanceWsHost for DesktopWsHost {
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
        let (ws, _) = self
            .rt
            .block_on(tokio_tungstenite::connect_async(self.ws_url.as_str()))
            .map_err(|e| e.to_string())?;
        Ok(Box::new(DesktopWsConn {
            rt: self.rt.clone(),
            ws,
        }))
    }

    fn stop_room(&self, reason: &str) {
        let _ = self.cmd_tx.try_send(BridgeCommand::Stop {
            reason: reason.to_string(),
        });
    }
}

type TestWs =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

struct DesktopWsConn {
    rt: tokio::runtime::Handle,
    ws: TestWs,
}

impl ConformanceWsConn for DesktopWsConn {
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

struct DesktopActorHost {
    rt: tokio::runtime::Handle,
    room: HostRoom,
}

impl ConformanceActorHost for DesktopActorHost {
    fn join(
        &mut self,
        role: PeerRole,
        display_name: &str,
        queue_cap: usize,
    ) -> Result<(JoinReply, Box<dyn ConformanceActorPeer>), String> {
        let _guard = self.rt.enter();
        let (tx, rx) = mpsc::channel(queue_cap);
        let weak_tx = tx.downgrade();
        let (reply_tx, mut reply_rx) = oneshot::channel();
        self.room.handle_actor(HostActorMsg::Join {
            role,
            display_name: display_name.to_string(),
            capabilities: Vec::new(),
            writer: tx,
            reply: reply_tx,
        });
        let joined = reply_rx
            .try_recv()
            .map_err(|e| e.to_string())?
            .map_err(|code| format!("join rejected: {code}"))?;
        Ok((
            joined,
            Box::new(DesktopActorPeer {
                rt: self.rt.clone(),
                weak_tx,
                rx,
            }),
        ))
    }

    fn inbound(&mut self, peer_id: &str, bytes: Vec<u8>) {
        let _guard = self.rt.enter();
        self.room.handle_actor(HostActorMsg::Inbound {
            peer_id: peer_id.to_string(),
            bytes,
        });
    }

    fn leave(&mut self, peer_id: &str) {
        let _guard = self.rt.enter();
        self.room.handle_actor(HostActorMsg::Leave {
            peer_id: peer_id.to_string(),
        });
    }

    fn close_room(&mut self, reason: &str) {
        let _guard = self.rt.enter();
        let _ = self.room.handle_cmd(BridgeCommand::Stop {
            reason: reason.to_string(),
        });
    }

    fn peer_count(&self) -> usize {
        self.room.peers().len()
    }

    fn contains_peer(&self, peer_id: &str) -> bool {
        self.room.peers().contains_key(peer_id)
    }

    fn doc_text(&self) -> String {
        self.room
            .doc()
            .map_or_else(String::new, collab::CollabDoc::dbml_text)
    }
}

struct DesktopActorPeer {
    rt: tokio::runtime::Handle,
    weak_tx: mpsc::WeakSender<HostOutbound>,
    rx: mpsc::Receiver<HostOutbound>,
}

fn to_hub_outbound(frame: HostOutbound) -> HubOutbound {
    match frame {
        HostOutbound::Binary(bytes) => {
            let (reliability, channel) = collab::hub::classify_frame(&bytes);
            HubOutbound::Binary {
                bytes,
                reliability,
                channel,
            }
        }
        HostOutbound::Close { code, reason } => HubOutbound::Close { code, reason },
    }
}

impl ConformanceActorPeer for DesktopActorPeer {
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
            HubOutbound::Binary { bytes, .. } => HostOutbound::Binary(bytes),
            HubOutbound::Close { code, reason } => HostOutbound::Close { code, reason },
        };
        let tx = self
            .weak_tx
            .upgrade()
            .ok_or_else(|| "peer writer closed".to_string())?;
        tx.try_send(msg).map_err(|e| e.to_string())
    }
}

#[test]
fn desktop_host_passes_shared_conformance_suite() {
    let driver = DesktopDriver::new();
    collab::conformance::run_all(&driver);
}
