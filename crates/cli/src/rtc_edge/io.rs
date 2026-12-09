//! Adaptadores de E/S do edge: WebSocket local (extensão, servidor axum) e WebSocket remoto
//! (relay ou Host, cliente `tokio-tungstenite`). Ambos expõem só quadros binários do protocolo de sala.

use std::time::Duration;

use axum::extract::ws::{CloseFrame, Message, WebSocket};
use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message as WsMsg;
use tokio_tungstenite::tungstenite::protocol::CloseFrame as UpCloseFrame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use crate::constants::RTC_EDGE_UPSTREAM_CONNECT_TIMEOUT_MS;
use collab::constants::AUTH_HANDSHAKE_TIMEOUT_MS;
use tokio::sync::watch;

/// WebSocket local aceito do cliente (a extensão), já autenticado com o token efêmero.
pub struct LocalWs {
    socket: WebSocket,
}

impl LocalWs {
    /// Envolve o socket aceito.
    #[must_use]
    pub const fn new(socket: WebSocket) -> Self {
        Self { socket }
    }

    /// Devolve o socket axum (para o handler de sala do hub local assumir a conexão).
    #[must_use]
    pub fn into_inner(self) -> WebSocket {
        self.socket
    }

    /// Primeiro quadro do cliente (o `ClientHello`): espera no máximo `AUTH_HANDSHAKE_TIMEOUT_MS` e
    /// desiste se o edge for encerrado antes.
    pub async fn recv_first(&mut self, shutdown: &mut watch::Receiver<bool>) -> Option<Vec<u8>> {
        let wait = Duration::from_millis(AUTH_HANDSHAKE_TIMEOUT_MS);
        tokio::select! {
            first = tokio::time::timeout(wait, self.recv()) => first.ok().flatten(),
            _ = shutdown.changed() => None,
        }
    }

    /// Próximo quadro binário; `None` quando o cliente fecha ou o socket falha.
    pub async fn recv(&mut self) -> Option<Vec<u8>> {
        loop {
            match self.socket.recv().await? {
                Ok(Message::Binary(bytes)) => return Some(bytes.to_vec()),
                Ok(Message::Close(_)) | Err(_) => return None,
                Ok(Message::Text(_) | Message::Ping(_) | Message::Pong(_)) => {}
            }
        }
    }

    /// Envia um quadro binário; `false` se o cliente caiu.
    pub async fn send(&mut self, bytes: Vec<u8>) -> bool {
        self.socket
            .send(Message::Binary(bytes.into()))
            .await
            .is_ok()
    }

    /// Fecha com `code` e `reason` (melhor esforço).
    pub async fn close(mut self, code: u16, reason: &str) {
        let _ = self
            .socket
            .send(Message::Close(Some(CloseFrame {
                code,
                reason: reason.to_string().into(),
            })))
            .await;
    }
}

/// O que o WebSocket remoto entregou.
pub enum UpstreamEvent {
    /// Quadro binário.
    Frame(Vec<u8>),
    /// O par fechou com este código (quando informado) e motivo.
    Closed(Option<u16>, String),
    /// Erro de transporte ou fim abrupto do fluxo.
    Lost,
}

/// WebSocket remoto (relay ou Host) do papel convidado/Host.
pub struct Upstream {
    ws: WebSocketStream<MaybeTlsStream<TcpStream>>,
}

impl Upstream {
    /// Conecta em `url` dentro de `RTC_EDGE_UPSTREAM_CONNECT_TIMEOUT_MS`.
    ///
    /// # Errors
    ///
    /// Falha de conexão, TLS ou prazo estourado.
    pub async fn connect(url: &str) -> anyhow::Result<Self> {
        let connect = tokio_tungstenite::connect_async(url);
        let (ws, _) = tokio::time::timeout(
            Duration::from_millis(RTC_EDGE_UPSTREAM_CONNECT_TIMEOUT_MS),
            connect,
        )
        .await
        .map_err(|_| anyhow::anyhow!("prazo ao conectar no upstream"))?
        .map_err(|e| anyhow::anyhow!("upstream: {e}"))?;
        Ok(Self { ws })
    }

    /// Próximo evento do upstream (ignora `Ping`/`Pong`/texto).
    pub async fn recv(&mut self) -> UpstreamEvent {
        loop {
            match self.ws.next().await {
                Some(Ok(WsMsg::Binary(bytes))) => return UpstreamEvent::Frame(bytes.to_vec()),
                Some(Ok(WsMsg::Close(frame))) => {
                    let (code, reason) = frame.map_or((None, String::new()), |f| {
                        (Some(u16::from(f.code)), f.reason.to_string())
                    });
                    return UpstreamEvent::Closed(code, reason);
                }
                Some(Ok(_)) => {}
                Some(Err(_)) | None => return UpstreamEvent::Lost,
            }
        }
    }

    /// Envia um quadro binário; `false` se o upstream caiu.
    pub async fn send(&mut self, bytes: Vec<u8>) -> bool {
        self.ws.send(WsMsg::Binary(bytes.into())).await.is_ok()
    }

    /// Fecha normalmente (melhor esforço).
    pub async fn close(mut self) {
        let _ = self
            .ws
            .close(Some(UpCloseFrame {
                code: CloseCode::Normal,
                reason: "".into(),
            }))
            .await;
    }
}
