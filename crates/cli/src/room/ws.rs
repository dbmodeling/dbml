//! WebSocket upgrade handler, first-message `ClientHello` authentication, and per-peer writer loop.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};

use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use collab::constants::{
    AUTH_HANDSHAKE_TIMEOUT_MS, MAX_ROUTED_FRAME_BYTES, PEER_SEND_QUEUE_CAPACITY, PROTOCOL_VERSION,
    WS_CLOSE_UNAUTHORIZED, WS_PING_INTERVAL_MS, WS_PONG_TIMEOUT_MS,
};
use collab::{ControlMessage, DecodedFrame, PeerRole, decode_frame, encode_control_frame};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::{mpsc, oneshot};

use crate::room::{IpSlotGuard, OutboundFrame, RoomCommand, RoomHandle, RoomHub};

/// Axum handler for `GET /ws/room/{room_id}` used by both local Host and `dbml relay`.
pub async fn room_ws_handler(
    ws: WebSocketUpgrade,
    Path(room_id): Path<String>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    State(hub): State<RoomHub>,
) -> Response {
    let client_ip = hub.resolve_client_ip(&headers, addr.ip());
    upgrade_room_ws(ws, &room_id, client_ip, &hub)
}

/// Axum handler variant without `ConnectInfo` (used in unit tests / `oneshot` routers).
pub async fn room_ws_handler_no_ip(
    ws: WebSocketUpgrade,
    Path(room_id): Path<String>,
    State(hub): State<RoomHub>,
) -> Response {
    upgrade_room_ws(ws, &room_id, IpAddr::V4(Ipv4Addr::LOCALHOST), &hub)
}

fn upgrade_room_ws(
    ws: WebSocketUpgrade,
    room_id: &str,
    client_ip: IpAddr,
    hub: &RoomHub,
) -> Response {
    let Some(ip_guard) = hub.acquire_ip_slot(client_ip) else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "Too many WebSocket connections",
        )
            .into_response();
    };
    let Some(room) = hub.get_room(room_id) else {
        return (StatusCode::NOT_FOUND, "Room not found").into_response();
    };

    ws.max_message_size(MAX_ROUTED_FRAME_BYTES)
        .max_frame_size(MAX_ROUTED_FRAME_BYTES)
        .on_upgrade(move |socket| handle_room_socket(socket, room, ip_guard))
}

async fn handle_room_socket(mut socket: WebSocket, room: RoomHandle, _ip_guard: IpSlotGuard) {
    let Ok((role, display_name)) = authenticate_client_hello(&mut socket, &room).await else {
        let _ = send_close(&mut socket, WS_CLOSE_UNAUTHORIZED, "Unauthorized").await;
        return;
    };

    let (writer_tx, writer_rx) = mpsc::channel::<OutboundFrame>(PEER_SEND_QUEUE_CAPACITY);
    let (reply_tx, reply_rx) = oneshot::channel();
    let join_cmd = RoomCommand::JoinPeer {
        role,
        display_name,
        // O único `Sender` do peer vai para o actor (sem clone guardado aqui): ao removê-lo, o actor
        // o descarta, o escritor termina e a sessão encerra mesmo sem o `Close` ter sido entregue.
        writer: writer_tx,
        reply: reply_tx,
    };

    if room.tx.send(join_cmd).await.is_err() {
        let _ = send_close(&mut socket, WS_CLOSE_UNAUTHORIZED, "Room unavailable").await;
        return;
    }

    let joined = match reply_rx.await {
        Ok(Ok(joined)) => joined,
        Ok(Err(close_code)) => {
            let _ = send_close(&mut socket, close_code, "Room rejected peer").await;
            return;
        }
        Err(_) => {
            let _ = send_close(&mut socket, WS_CLOSE_UNAUTHORIZED, "Room closed").await;
            return;
        }
    };
    let peer_info = joined.peer_info;

    let welcome = ControlMessage::Welcome {
        peer_id: peer_info.peer_id.clone(),
        role: peer_info.role,
        color: peer_info.color.clone(),
        room_id: room.room_id.clone(),
        peers: joined.existing_peers,
        host_connected: joined.host_connected,
    };
    if let Ok(frame) = encode_control_frame(&welcome)
        && socket.send(Message::Binary(frame.into())).await.is_err()
    {
        let _ = room
            .tx
            .send(RoomCommand::LeavePeer {
                peer_id: peer_info.peer_id,
            })
            .await;
        return;
    }

    run_peer_session(socket, room, peer_info.peer_id, writer_rx).await;
}

/// Waits up to `AUTH_HANDSHAKE_TIMEOUT_MS` for a valid `ControlMessage::ClientHello`.
async fn authenticate_client_hello(
    socket: &mut WebSocket,
    room: &RoomHandle,
) -> Result<(PeerRole, String), ()> {
    let timeout = Duration::from_millis(AUTH_HANDSHAKE_TIMEOUT_MS);
    let msg = tokio::time::timeout(timeout, socket.recv())
        .await
        .map_err(|_| ())?
        .ok_or(())?
        .map_err(|_| ())?;

    let Message::Binary(bytes) = msg else {
        return Err(());
    };
    let DecodedFrame::Control(ControlMessage::ClientHello {
        protocol_version,
        token,
        display_name,
    }) = decode_frame(&bytes, &room.room_id, None).map_err(|_| ())?
    else {
        return Err(());
    };
    if protocol_version != PROTOCOL_VERSION {
        return Err(());
    }
    let role = room.tokens.authenticate(&token).ok_or(())?;
    Ok((role, display_name))
}

async fn run_peer_session(
    socket: WebSocket,
    room: RoomHandle,
    peer_id: String,
    mut writer_rx: mpsc::Receiver<OutboundFrame>,
) {
    let (mut ws_tx, mut ws_rx) = socket.split();
    let (pong_tx, mut pong_rx) = mpsc::channel::<()>(4);

    let mut writer_task = tokio::spawn(async move {
        let mut ping_interval = tokio::time::interval(Duration::from_millis(WS_PING_INTERVAL_MS));
        ping_interval.tick().await;
        let mut awaiting_pong: Option<Instant> = None;

        loop {
            tokio::select! {
                outbound = writer_rx.recv() => {
                    let Some(frame) = outbound else { break };
                    match frame {
                        OutboundFrame::Binary(bytes) => {
                            if ws_tx.send(Message::Binary(bytes.into())).await.is_err() {
                                break;
                            }
                        }
                        OutboundFrame::Close { code, reason } => {
                            let _ = ws_tx.send(Message::Close(Some(CloseFrame {
                                code,
                                reason: reason.into(),
                            }))).await;
                            break;
                        }
                    }
                }
                _ = pong_rx.recv() => {
                    awaiting_pong = None;
                }
                _ = ping_interval.tick() => {
                    if let Some(sent_at) = awaiting_pong
                        && sent_at.elapsed() >= Duration::from_millis(WS_PONG_TIMEOUT_MS)
                    {
                        break;
                    }
                    if ws_tx.send(Message::Ping(Vec::new().into())).await.is_err() {
                        break;
                    }
                    awaiting_pong = Some(Instant::now());
                }
            }
        }
    });

    // O leitor também termina quando o escritor encerra (timeout de pong, erro de envio ou Close):
    // sem isso o par ficaria preso até o TCP morrer, sem liberar `LeavePeer` nem o slot do IP.
    loop {
        let msg = tokio::select! {
            incoming = ws_rx.next() => match incoming {
                Some(Ok(msg)) => msg,
                _ => break,
            },
            _ = &mut writer_task => break,
        };
        match msg {
            Message::Binary(bytes) => {
                if room
                    .tx
                    .send(RoomCommand::InboundFrame {
                        peer_id: peer_id.clone(),
                        bytes: bytes.to_vec(),
                    })
                    .await
                    .is_err()
                {
                    break;
                }
            }
            Message::Pong(_) => {
                let _ = pong_tx.try_send(());
            }
            Message::Close(_) => break,
            Message::Text(_) | Message::Ping(_) => {}
        }
    }

    writer_task.abort();
    let _ = room.tx.send(RoomCommand::LeavePeer { peer_id }).await;
}

async fn send_close(
    socket: &mut WebSocket,
    code: u16,
    reason: &'static str,
) -> Result<(), axum::Error> {
    socket
        .send(Message::Close(Some(CloseFrame {
            code,
            reason: reason.into(),
        })))
        .await
}
