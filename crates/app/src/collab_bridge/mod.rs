//! Ponte Tokio de dono único para as Salas Colaborativas ao Vivo no Desktop GPUI.
//!
//! Hospeda um servidor de sala Axum embutido (LAN ou só esta máquina), hospeda via Relay
//! (registro `POST /api/relay/rooms` + cliente WebSocket como Host) ou entra numa sala existente
//! com `tokio-tungstenite` e autenticação `ClientHello` na primeira mensagem.
//!
//! Contrato com o `Shell`:
//! - edições locais chegam como `(base, next)` e viram patches mínimos rebaseados sobre o texto
//!   atual da sala ([`sync::apply_local_edit`]), nunca como "texto inteiro";
//! - o texto remoto só é entregue quando já incorpora todas as edições locais enviadas
//!   (`acked_seq`), então nada que o usuário digitou na janela do poll é revertido;
//! - convidado não publica nada antes de hidratar (primeiro `SyncStep2`).

mod client;
mod host;
mod relay;
mod sync;
#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use collab::constants::ORIGIN_LOCAL;
use collab::{
    CollabDoc, InviteLink, NonceGenerator, PeerAwareness, PeerInfo, PeerRole, RoomKey,
    SidecarLayoutSnapshot, clamp_display_name, generate_random_token, generate_room_id, sha256_hex,
};
use tokio::sync::mpsc;

use crate::constants::{COLLAB_CMD_QUEUE_CAP, COLLAB_EVENT_QUEUE_CAP, COLLAB_REASON_HOST_STOPPED};

/// Eventos drenados periodicamente pelo `Shell` GPUI a partir da [`CollabBridge`].
#[derive(Debug, Clone)]
pub enum CollabEvent {
    /// Começou a hospedar ou entrou na sala.
    Connected {
        role: PeerRole,
        editor_url: Option<String>,
        viewer_url: Option<String>,
    },
    /// Texto `.dbml` da sala, já incluindo as edições locais até `acked_seq`.
    RemoteDbml { text: String, acked_seq: u64 },
    /// Layout (posições/cores) da sala.
    RemoteLayout(SidecarLayoutSnapshot),
    /// Lista de participantes ou presença mudou.
    PeersUpdated(Vec<RemotePeerView>),
    /// Host caiu (modo relay): persistência em disco pausada.
    HostDisconnected,
    /// Host voltou (modo relay).
    HostReconnected,
    /// Conexão perdida; nova tentativa `attempt` agendada com backoff.
    Reconnecting { attempt: u32 },
    /// Sessão encerrada sem volta (credencial recusada, sala cheia, tentativas esgotadas...).
    Disconnected(DisconnectReason),
    /// O Host encerrou a sala de propósito.
    RoomClosed,
    /// Falha não fatal (ou acompanhada de `Disconnected`).
    Error(CollabFailure),
}

/// Motivo terminal de uma sessão.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisconnectReason {
    /// Token recusado (close 4401).
    Unauthorized,
    /// Sala cheia (close 4409).
    RoomFull,
    /// Tentativas de reconexão esgotadas.
    GaveUp,
    /// Não foi possível iniciar (porta, relay, rede).
    Failed,
}

/// Tipo de falha, traduzido para texto pela UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    /// Não abriu a porta do Host embutido.
    BindHost,
    /// O relay recusou ou não respondeu ao registro da sala.
    RelayRegister,
}

/// Falha com detalhe técnico (mensagem do SO/HTTP), exibida após o texto traduzido.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollabFailure {
    pub kind: FailureKind,
    pub detail: String,
}

impl std::fmt::Display for CollabFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let kind = match self.kind {
            FailureKind::BindHost => "bind_host",
            FailureKind::RelayRegister => "relay_register",
        };
        write!(f, "{kind}: {}", self.detail)
    }
}

/// Snapshot de um participante remoto para a barra ao vivo e as sobreposições do canvas.
#[derive(Debug, Clone)]
pub struct RemotePeerView {
    pub info: PeerInfo,
    pub awareness: Option<PeerAwareness>,
}

/// Modo de hospedagem escolhido no popover.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CollabHostMode {
    /// Host embutido em todas as interfaces; convites com o IP da LAN.
    #[default]
    LocalLan,
    /// Host embutido só no loopback; convites com `127.0.0.1`.
    Localhost,
    /// Sala registrada num relay externo; o Desktop entra como Host.
    Relay,
}

pub(crate) enum BridgeCommand {
    /// Edição local: o editor tinha `base` e passou a ter `next` (`seq` crescente).
    PushSource {
        base: String,
        next: String,
        seq: u64,
    },
    PushTablePos {
        table: String,
        x: f64,
        y: f64,
    },
    Stop {
        reason: String,
    },
}

// ---- fila de eventos limitada ----

#[derive(Default)]
struct SinkState {
    events: VecDeque<CollabEvent>,
    dbml: Option<CollabEvent>,
    layout: Option<CollabEvent>,
    peers: Option<CollabEvent>,
}

/// Saída limitada da thread Tokio para a UI: eventos discretos numa fila com teto
/// ([`COLLAB_EVENT_QUEUE_CAP`]) e estados (texto, layout, peers) como "último valor", que se
/// sobrescrevem em vez de acumular.
#[derive(Default)]
pub(crate) struct EventSink(Mutex<SinkState>);

impl EventSink {
    pub(crate) fn emit(&self, ev: CollabEvent) {
        let Ok(mut s) = self.0.lock() else { return };
        match ev {
            CollabEvent::RemoteDbml { .. } => s.dbml = Some(ev),
            CollabEvent::RemoteLayout(_) => s.layout = Some(ev),
            CollabEvent::PeersUpdated(_) => s.peers = Some(ev),
            _ => {
                if s.events.len() < COLLAB_EVENT_QUEUE_CAP {
                    s.events.push_back(ev);
                }
            }
        }
    }

    fn drain(&self) -> Vec<CollabEvent> {
        let Ok(mut s) = self.0.lock() else {
            return Vec::new();
        };
        let mut out: Vec<CollabEvent> = s.events.drain(..).collect();
        out.extend(s.dbml.take());
        out.extend(s.layout.take());
        out.extend(s.peers.take());
        out
    }
}

/// Atualização com o estado completo do documento (para empurrar edições feitas offline).
pub(crate) fn full_state_update(doc: &CollabDoc) -> Option<Vec<u8>> {
    let empty = CollabDoc::with_client_id(1).encode_sync_step1();
    doc.handle_sync_step1(&empty).ok()
}

/// Aplica uma posição local ao documento da sala.
pub(crate) fn local_table_pos(doc: &CollabDoc, table: &str, x: f64, y: f64) -> Option<Vec<u8>> {
    doc.set_table_pos(table, x, y, ORIGIN_LOCAL).ok()
}

/// Credenciais de uma sala nova (tokens em claro só ficam no Host).
struct RoomCreds {
    room_id: String,
    host_token: String,
    editor_token: String,
    viewer_token: String,
    key: RoomKey,
}

impl RoomCreds {
    fn generate() -> anyhow::Result<Self> {
        Ok(Self {
            room_id: generate_room_id()?,
            host_token: generate_random_token()?,
            editor_token: generate_random_token()?,
            viewer_token: generate_random_token()?,
            key: RoomKey::generate()?,
        })
    }

    fn invite(&self, base_url: &str, token: &str, relay: Option<&str>) -> String {
        InviteLink {
            base_url: base_url.to_string(),
            room_id: self.room_id.clone(),
            token: token.to_string(),
            key: Some(self.key.to_base64url()),
            relay: relay.map(str::to_string),
        }
        .to_url()
    }
}

/// Runtime Tokio dedicado e sessão de sala ativa do Desktop.
pub struct CollabBridge {
    runtime: Option<tokio::runtime::Runtime>,
    cmd_tx: Option<mpsc::Sender<BridgeCommand>>,
    sink: Option<Arc<EventSink>>,
    active: bool,
    role: Option<PeerRole>,
    editor_url: Option<String>,
    viewer_url: Option<String>,
    /// Último `seq` de edição local enviado à thread da sala.
    push_seq: u64,
    /// Texto que o editor tinha na última sincronia (base do próximo patch local).
    synced_text: String,
    /// `false` até o convidado receber o estado da sala: antes disso nada é publicado.
    hydrated: bool,
}

impl CollabBridge {
    /// Cria uma ponte ociosa com runtime Tokio próprio.
    #[must_use]
    pub fn new() -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .ok();
        Self {
            runtime,
            cmd_tx: None,
            sink: None,
            active: false,
            role: None,
            editor_url: None,
            viewer_url: None,
            push_seq: 0,
            synced_text: String::new(),
            hydrated: false,
        }
    }

    /// `true` ao hospedar ou participar de uma sala.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active
    }

    /// `true` quando conectado como `Viewer` (somente leitura).
    #[must_use]
    pub fn is_viewer(&self) -> bool {
        self.active && self.role == Some(PeerRole::Viewer)
    }

    /// `true` quando este Desktop é o Host (único que grava em disco).
    #[must_use]
    pub fn is_host(&self) -> bool {
        self.active && self.role == Some(PeerRole::Host)
    }

    /// `true` quando edições locais podem ser publicadas (pode editar e já hidratou).
    #[must_use]
    pub fn can_publish(&self) -> bool {
        self.active && self.hydrated && self.role.is_some_and(PeerRole::can_edit)
    }

    /// Link de convite Editor (só para o Host).
    #[must_use]
    pub fn editor_url(&self) -> Option<&str> {
        self.editor_url.as_deref()
    }

    /// Link de convite Viewer (só para o Host).
    #[must_use]
    pub fn viewer_url(&self) -> Option<&str> {
        self.viewer_url.as_deref()
    }

    /// Prepara uma sessão nova e devolve o lado da thread Tokio dos canais.
    fn begin(
        &mut self,
        role: Option<PeerRole>,
        seed_text: Option<&str>,
    ) -> (mpsc::Receiver<BridgeCommand>, Arc<EventSink>) {
        self.stop_or_leave();
        let (cmd_tx, cmd_rx) = mpsc::channel(COLLAB_CMD_QUEUE_CAP);
        let sink = Arc::new(EventSink::default());
        self.cmd_tx = Some(cmd_tx);
        self.sink = Some(sink.clone());
        self.active = true;
        self.role = role;
        self.push_seq = 0;
        self.hydrated = seed_text.is_some();
        self.synced_text = seed_text.unwrap_or_default().to_string();
        (cmd_rx, sink)
    }

    fn runtime_handle(&self) -> anyhow::Result<tokio::runtime::Handle> {
        self.runtime
            .as_ref()
            .map(|rt| rt.handle().clone())
            .ok_or_else(|| anyhow::anyhow!("Collab Tokio runtime unavailable"))
    }

    /// Inicia o Host embutido (E2EE) semeado com `dbml` e `layout`. `mode` decide a interface
    /// de escuta e o endereço dos convites (`Relay` é tratado como LAN aqui).
    ///
    /// # Errors
    ///
    /// Runtime indisponível ou falha de entropia ao gerar credenciais.
    pub fn start_local_host(
        &mut self,
        dbml: &str,
        layout: &SidecarLayoutSnapshot,
        mode: CollabHostMode,
    ) -> anyhow::Result<()> {
        let handle = self.runtime_handle()?;
        let creds = RoomCreds::generate()?;
        let doc = CollabDoc::from_initial(dbml, layout)?;
        let nonces = NonceGenerator::new()?;
        let (cmd_rx, sink) = self.begin(Some(PeerRole::Host), Some(dbml));
        let setup = host::HostSetup::new(&creds, doc, nonces, mode);
        handle.spawn(host::run_embedded_host(setup, cmd_rx, sink));
        Ok(())
    }

    /// Registra a sala no relay (só hashes dos tokens) e conecta como Host, semeando o
    /// documento. A persistência continua neste Desktop (Host).
    ///
    /// # Errors
    ///
    /// Runtime indisponível ou falha de entropia ao gerar credenciais.
    pub fn start_relay_host(
        &mut self,
        relay_url: &str,
        dbml: &str,
        layout: &SidecarLayoutSnapshot,
        display_name: &str,
    ) -> anyhow::Result<()> {
        let handle = self.runtime_handle()?;
        let creds = RoomCreds::generate()?;
        let doc = CollabDoc::from_initial(dbml, layout)?;
        let nonces = NonceGenerator::new()?;
        let origin = relay::relay_http_origin(relay_url);
        let registration = relay::RelayRegistration {
            room_id: creds.room_id.clone(),
            host_token_hash: sha256_hex(&creds.host_token),
            editor_token_hash: sha256_hex(&creds.editor_token),
            viewer_token_hash: sha256_hex(&creds.viewer_token),
        };
        let invite = (
            creds.invite(&origin, &creds.editor_token, Some(relay_url)),
            creds.invite(&origin, &creds.viewer_token, Some(relay_url)),
        );
        let cfg = client::ClientConfig {
            ws_url: client::room_ws_url(&creds.room_id, Some(relay_url), &origin),
            room_id: creds.room_id.clone(),
            token: creds.host_token.clone(),
            display_name: clamp_display_name(display_name),
            room_key: creds.key,
            nonces,
            doc,
            role: PeerRole::Host,
            hydrated: true,
            invite: Some(invite),
            relay_admin: Some(relay::RelayAdmin {
                http_origin: origin.clone(),
                room_id: creds.room_id,
                host_token: creds.host_token,
            }),
        };
        let (cmd_rx, sink) = self.begin(Some(PeerRole::Host), Some(dbml));
        handle.spawn(async move {
            let registered =
                tokio::task::spawn_blocking(move || relay::register_room(&origin, &registration))
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r);
            match registered {
                Ok(()) => client::run_ws_client(cfg, cmd_rx, sink).await,
                Err(detail) => {
                    sink.emit(CollabEvent::Error(CollabFailure {
                        kind: FailureKind::RelayRegister,
                        detail,
                    }));
                    sink.emit(CollabEvent::Disconnected(DisconnectReason::Failed));
                }
            }
        });
        Ok(())
    }

    /// Entra numa sala Host/Relay a partir de um convite `#room=...&t=...&k=...`.
    ///
    /// # Errors
    ///
    /// Convite inválido ou sem chave `k`, ou runtime indisponível.
    pub fn join_link(&mut self, raw_url: &str, display_name: &str) -> anyhow::Result<()> {
        let parsed = InviteLink::parse(raw_url)?;
        let Some(key) = parsed.key.as_deref() else {
            anyhow::bail!("invite link without E2EE key");
        };
        let room_key = RoomKey::from_base64url(key)?;
        let handle = self.runtime_handle()?;
        let cfg = client::ClientConfig {
            ws_url: client::room_ws_url(&parsed.room_id, parsed.relay.as_deref(), &parsed.base_url),
            room_id: parsed.room_id,
            token: parsed.token,
            display_name: clamp_display_name(display_name),
            room_key,
            nonces: NonceGenerator::new()?,
            doc: CollabDoc::new_empty()?,
            role: PeerRole::Viewer,
            hydrated: false,
            invite: None,
            relay_admin: None,
        };
        let (cmd_rx, sink) = self.begin(None, None);
        self.editor_url = None;
        self.viewer_url = None;
        handle.spawn(client::run_ws_client(cfg, cmd_rx, sink));
        Ok(())
    }

    /// Publica a edição local: o editor agora tem `next`. Ignora se ainda não pode publicar ou
    /// se nada mudou desde a última sincronia.
    pub fn push_local_source(&mut self, next: &str) {
        if !self.can_publish() || next == self.synced_text {
            return;
        }
        let Some(tx) = &self.cmd_tx else { return };
        let seq = self.push_seq + 1;
        let cmd = BridgeCommand::PushSource {
            base: self.synced_text.clone(),
            next: next.to_string(),
            seq,
        };
        // fila cheia: mantém a base antiga para o próximo envio levar esta edição junto
        if tx.try_send(cmd).is_ok() {
            self.push_seq = seq;
            self.synced_text = next.to_string();
        }
    }

    /// Publica a posição local de uma tabela arrastada.
    pub fn push_local_table_pos(&self, table: String, x: f64, y: f64) {
        if !self.can_publish() {
            return;
        }
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.try_send(BridgeCommand::PushTablePos { table, x, y });
        }
    }

    /// Encerra a sala (Host) ou sai dela (convidado).
    pub fn stop_or_leave(&mut self) {
        if let Some(tx) = self.cmd_tx.take() {
            let _ = tx.try_send(BridgeCommand::Stop {
                reason: COLLAB_REASON_HOST_STOPPED.into(),
            });
        }
        self.sink = None;
        self.reset();
    }

    fn reset(&mut self) {
        self.active = false;
        self.role = None;
        self.editor_url = None;
        self.viewer_url = None;
        self.hydrated = false;
    }

    /// Drena os eventos pendentes sem bloquear a thread da UI. Texto remoto que ainda não
    /// incorpora a última edição local enviada é descartado (um mais novo vem a seguir).
    pub fn poll_events(&mut self) -> Vec<CollabEvent> {
        let Some(sink) = self.sink.clone() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for ev in sink.drain() {
            match &ev {
                CollabEvent::Connected {
                    role,
                    editor_url,
                    viewer_url,
                } => {
                    self.role = Some(*role);
                    self.editor_url.clone_from(editor_url);
                    self.viewer_url.clone_from(viewer_url);
                }
                CollabEvent::RemoteDbml { text, acked_seq } => {
                    if *acked_seq < self.push_seq {
                        continue;
                    }
                    self.synced_text.clone_from(text);
                    self.hydrated = true;
                }
                CollabEvent::RoomClosed | CollabEvent::Disconnected(_) => self.reset(),
                _ => {}
            }
            out.push(ev);
        }
        if !self.active {
            self.cmd_tx = None;
            self.sink = None;
        }
        out
    }
}

impl Default for CollabBridge {
    fn default() -> Self {
        Self::new()
    }
}
