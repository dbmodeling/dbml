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
#[cfg(test)]
mod conformance_tests;
mod direct;
#[cfg(test)]
mod direct_tests;
mod host;
mod p2p;
mod relay;
mod sync;
#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use collab::constants::{AWARENESS_THROTTLE_MS, DEFAULT_STUN_SERVERS, ORIGIN_LOCAL};
use collab::{
    CollabDoc, HostIdentity, InviteLink, NonceGenerator, PeerAwareness, PeerCursor, PeerInfo,
    PeerRole, PeerViewport, RoomKey, SidecarLayoutSnapshot, clamp_display_name,
    generate_random_token, generate_room_id, sha256_hex,
};
use tokio::sync::mpsc;

use crate::constants::{
    COLLAB_CMD_QUEUE_CAP, COLLAB_DEFAULT_ALLOW_P2P, COLLAB_DEFAULT_ENABLE_P2P,
    COLLAB_EVENT_QUEUE_CAP, COLLAB_REASON_HOST_STOPPED,
};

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
    /// Estado do transporte de dados P2P / relay mudou (`Ws`, `Connecting`, `Rtc`).
    TransportStatusChanged(TransportStatus),
    /// Sala direta (Host): convite de uso único pronto para copiar (link completo com `#o=`/`#os=`).
    DirectInvite {
        /// Identificador do convite (casa com [`CollabEvent::DirectInviteExpired`]).
        upgrade_id: String,
        /// Link de convite com o offer compacto cifrado e assinado.
        link: String,
        /// Papel que o convidado terá (Editor ou Viewer).
        role: PeerRole,
        /// Validade restante em milissegundos.
        expires_in_ms: u64,
    },
    /// Sala direta (Host): o convite passou da validade sem resposta.
    DirectInviteExpired { upgrade_id: String },
    /// Sala direta (Host): a resposta colada foi aceita e a conexão está sendo estabelecida.
    DirectAccepted,
    /// Sala direta (convidado): código de resposta (`dbml-answer:`) para devolver ao Host.
    DirectAnswer { code: String },
    /// Sala direta (convidado): o link caiu ou não abriu e está sendo recriado sozinho, sem
    /// nova troca de convite/resposta (tentativa `attempt` de `max`).
    DirectReconnecting { attempt: u32, max: u32 },
    /// Sala direta: falha classificada (convite usado/expirado/inválido, conexão perdida...).
    DirectFailed(DirectErrorKind),
    /// Falha não fatal (ou acompanhada de `Disconnected`).
    Error(CollabFailure),
}

/// Estado do transporte de dados ativo na sessão colaborativa.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TransportStatus {
    /// Tráfego de dados via WebSocket (padrão ou fallback convergente).
    #[default]
    Ws,
    /// Negociando conexão direta WebRTC (`DataChannel`).
    Connecting,
    /// Tráfego de dados direto via WebRTC `DataChannel`.
    Rtc,
}

/// Falha da sala direta sem servidor, traduzida para texto pela UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DirectErrorKind {
    /// O convite já foi consumido por outra resposta (uso único).
    InviteUsed,
    /// O convite passou da validade (`DIRECT_INVITE_TTL_MS`).
    InviteExpired,
    /// Convite, resposta ou assinatura do Host inválidos ou adulterados.
    InviteInvalid,
    /// O link direto caiu: é preciso um convite novo.
    ConnectionLost,
    /// As retentativas automáticas se esgotaram sem conectar: é preciso um convite novo.
    ReconnectExhausted,
    /// A sala já tem o máximo de participantes.
    RoomFull,
    /// Outra falha (detalhe técnico do transporte).
    Other(String),
}

/// Servidores STUN públicos padrão (`[]` desabilita STUN).
#[must_use]
pub fn default_stun_servers() -> Vec<String> {
    DEFAULT_STUN_SERVERS
        .iter()
        .map(|s| (*s).to_string())
        .collect()
}

/// Opções de P2P ao iniciar uma sala como Host (D15: opt-in explícito, padrão `false`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostP2pOptions {
    /// Habilita geração de `#h=`, anúncio de `p2p-v1` e `RtcHostAcceptor`.
    pub enable_p2p: bool,
    /// Lista de servidores STUN (`stun:host:port`); `[]` restringe candidatos a endereços locais.
    pub stun_servers: Vec<String>,
}

impl Default for HostP2pOptions {
    fn default() -> Self {
        Self {
            enable_p2p: COLLAB_DEFAULT_ENABLE_P2P,
            stun_servers: default_stun_servers(),
        }
    }
}

/// Opções de P2P ao entrar numa sala como convidado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestP2pOptions {
    /// Preferência local (`collab.p2p.allowAsGuest`, padrão `true`).
    pub allow_p2p: bool,
    /// Lista de servidores STUN (`stun:host:port`); `[]` restringe candidatos a endereços locais.
    pub stun_servers: Vec<String>,
}

impl Default for GuestP2pOptions {
    fn default() -> Self {
        Self {
            allow_p2p: COLLAB_DEFAULT_ALLOW_P2P,
            stun_servers: default_stun_servers(),
        }
    }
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
    /// `true` quando o Host fala com este participante por um link direto (`DataChannel`).
    pub direct_link: bool,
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
    /// "Sala P2P (com relay de sinalização)": relay externo + upgrade WebRTC (opt-in, D15).
    P2pRelay,
    /// "Sala P2P direta (sem servidor)": convites de uso único, sem relay nem WebSocket (D14).
    P2pDirect,
}

impl CollabHostMode {
    /// `true` nos modos P2P: o texto inline "os participantes veem seu IP" vale só neles.
    #[must_use]
    pub const fn is_p2p(self) -> bool {
        matches!(self, Self::P2pRelay | Self::P2pDirect)
    }

    /// `true` quando o modo precisa de relay externo (URL e segredo).
    #[must_use]
    pub const fn uses_relay(self) -> bool {
        matches!(self, Self::Relay | Self::P2pRelay)
    }
}

/// Presença local que a UI informa; id, nome, cor, papel e `seq` vêm da sessão.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AwarenessDraft {
    pub cursor: Option<PeerCursor>,
    pub selected_table: Option<String>,
    pub dragging_table: Option<String>,
    pub viewport: Option<PeerViewport>,
}

impl AwarenessDraft {
    /// Monta a presença a partir do canvas: cursor em coordenadas de MUNDO e câmera (pan em px,
    /// zoom). Valores não finitos (ou zoom não positivo) são descartados.
    #[must_use]
    pub fn from_canvas(
        cursor: Option<(f32, f32)>,
        selected_table: Option<String>,
        dragging_table: Option<String>,
        pan: (f32, f32),
        zoom: f32,
    ) -> Self {
        let cursor = cursor
            .map(|(x, y)| PeerCursor {
                x: f64::from(x),
                y: f64::from(y),
            })
            .filter(|c| c.validate().is_ok());
        let viewport = Some(PeerViewport {
            pan_x: f64::from(pan.0),
            pan_y: f64::from(pan.1),
            zoom: f64::from(zoom),
        })
        .filter(|v| v.validate().is_ok());
        Self {
            cursor,
            selected_table,
            dragging_table,
            viewport,
        }
    }

    /// Pacote `PeerAwareness` (mesmo formato do Web/VS Code) para `peer` com o `seq` dado.
    pub(crate) fn to_packet(&self, peer: &PeerInfo, seq: u64) -> PeerAwareness {
        PeerAwareness {
            peer_id: peer.peer_id.clone(),
            display_name: peer.display_name.clone(),
            color: peer.color.clone(),
            role: peer.role,
            seq,
            cursor: self.cursor,
            selected_table: self.selected_table.clone(),
            dragging_table: self.dragging_table.clone(),
            viewport: self.viewport,
        }
    }
}

pub(crate) enum BridgeCommand {
    /// Presença local (já limitada a [`AWARENESS_THROTTLE_MS`] pela ponte).
    PushAwareness(AwarenessDraft),
    /// Edição local: o editor tinha `base` e passou a ter `next` (`seq` crescente).
    PushSource {
        base: String,
        next: String,
        seq: u64,
    },
    /// O arquivo da aba da sala mudou no disco (só Host): entra por diff de linhas contra o
    /// estado atual da sala (`sync_external_source`), como o watcher da CLI.
    PushExternalSource {
        text: String,
        seq: u64,
    },
    PushTablePos {
        table: String,
        x: f64,
        y: f64,
    },
    /// Sala direta (Host): gera um convite de uso único para `role`.
    CreateDirectInvite {
        role: PeerRole,
    },
    /// Sala direta (Host): aceita o código de resposta colado pelo usuário.
    AcceptDirectAnswer {
        code: String,
    },
    /// Cor de tabela/grupo ou collapse de grupo (sidecar `colors`/`groups`).
    PushStyle(StyleChange),
    /// Força retorno imediato ao WebSocket / relay (desabilita P2P até religar).
    #[cfg_attr(not(test), allow(dead_code))]
    ForceRelay,
    /// Alterna P2P na sessão ativa (`true` reabilita e inicia upgrade; `false` força relay).
    #[cfg_attr(not(test), allow(dead_code))]
    SetP2pEnabled(bool),
    Stop {
        reason: String,
    },
}

/// Mudança de estilo do layout publicada na sala (mesmas chaves `color:`/`collapsed:` do Web e do
/// VS Code).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StyleChange {
    /// `color:<tabela>` em `layout_tables` (`None` remove).
    TableColor { key: String, color: Option<String> },
    /// `detail_default` em `layout_tables` (`None` ou `Full` remove).
    DetailDefault { level: Option<schema::DetailLevel> },
    /// `detail:<tabela>` em `layout_tables` (`None` remove).
    TableDetail {
        key: String,
        level: Option<schema::DetailLevel>,
    },
    /// `color:<grupo>` em `layout_groups` (`None` remove).
    GroupColor { key: String, color: Option<String> },
    /// `collapsed:<grupo>` em `layout_groups`.
    GroupCollapsed { key: String, collapsed: bool },
}

impl StyleChange {
    /// Diferenças de estilo `prev -> next` (cores de tabela, detalhe, cor e collapse de grupo).
    #[must_use]
    pub fn diff(prev: &SidecarLayoutSnapshot, next: &SidecarLayoutSnapshot) -> Vec<Self> {
        let mut out = Vec::new();
        let table_keys: std::collections::BTreeSet<&String> =
            prev.colors.keys().chain(next.colors.keys()).collect();
        for key in table_keys {
            let after = next.colors.get(key);
            if prev.colors.get(key) != after {
                out.push(Self::TableColor {
                    key: key.clone(),
                    color: after.cloned(),
                });
            }
        }
        if prev.detail.default != next.detail.default {
            out.push(Self::DetailDefault {
                level: (!next.detail.default.is_full()).then_some(next.detail.default),
            });
        }
        let detail_keys: std::collections::BTreeSet<&String> = prev
            .detail
            .tables
            .keys()
            .chain(next.detail.tables.keys())
            .collect();
        for key in detail_keys {
            let after = next.detail.tables.get(key).copied();
            if prev.detail.tables.get(key).copied() != after {
                out.push(Self::TableDetail {
                    key: key.clone(),
                    level: after,
                });
            }
        }
        let group_keys: std::collections::BTreeSet<&String> =
            prev.groups.keys().chain(next.groups.keys()).collect();
        for key in group_keys {
            let before = prev.groups.get(key).cloned().unwrap_or_default();
            let after = next.groups.get(key).cloned().unwrap_or_default();
            if before.color != after.color {
                out.push(Self::GroupColor {
                    key: key.clone(),
                    color: after.color.clone(),
                });
            }
            if before.collapsed != after.collapsed {
                out.push(Self::GroupCollapsed {
                    key: key.clone(),
                    collapsed: after.collapsed,
                });
            }
        }
        out
    }
}

/// Aplica uma mudança de estilo local ao documento da sala.
pub(crate) fn local_style(doc: &CollabDoc, change: &StyleChange) -> Vec<u8> {
    match change {
        StyleChange::TableColor { key, color } => {
            doc.set_table_color(key, color.as_deref(), ORIGIN_LOCAL)
        }
        StyleChange::DetailDefault { level } => doc.set_detail_default(*level, ORIGIN_LOCAL),
        StyleChange::TableDetail { key, level } => doc.set_table_detail(key, *level, ORIGIN_LOCAL),
        StyleChange::GroupColor { key, color } => {
            doc.set_group_color(key, color.as_deref(), ORIGIN_LOCAL)
        }
        StyleChange::GroupCollapsed { key, collapsed } => {
            doc.set_group_collapsed(key, *collapsed, ORIGIN_LOCAL)
        }
    }
}

/// Texto do arquivo (mudado no disco) → sala por diff de linhas contra o estado atual.
pub(crate) fn local_external_source(doc: &CollabDoc, text: &str) -> Option<Vec<u8>> {
    doc.sync_external_source(text)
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

/// O `Y.Text` da sala é sempre LF: se a semente tinha CRLF/CR, o editor do Host recebe o texto
/// normalizado (e passa a gravar o arquivo com LF).
fn announce_normalized_seed(sink: &EventSink, doc: &CollabDoc, seed: &str) {
    let text = doc.dbml_text();
    if text != seed {
        sink.emit(CollabEvent::RemoteDbml { text, acked_seq: 0 });
    }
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

    fn invite(
        &self,
        base_url: &str,
        token: &str,
        relay: Option<&str>,
        host_key: Option<&str>,
    ) -> String {
        InviteLink {
            base_url: base_url.to_string(),
            room_id: self.room_id.clone(),
            token: token.to_string(),
            key: Some(self.key.to_base64url()),
            relay: relay.map(str::to_string),
            host_key: host_key.map(str::to_string),
            offer: None,
            offer_sig: None,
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
    transport_status: TransportStatus,
    p2p_enabled: bool,
    can_toggle_p2p: bool,
    /// `true` numa sala direta sem servidor (Host ou convidado): não há WebSocket nem relay.
    direct_room: bool,
    /// Último `seq` de edição local enviado à thread da sala.
    push_seq: u64,
    /// Texto que o editor tinha na última sincronia (base do próximo patch local).
    synced_text: String,
    /// `false` até o convidado receber o estado da sala: antes disso nada é publicado.
    hydrated: bool,
    /// Última presença enviada e quando (dedupe + throttle).
    last_awareness: Option<AwarenessDraft>,
    awareness_sent_at: Option<Instant>,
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
            transport_status: TransportStatus::Ws,
            p2p_enabled: false,
            can_toggle_p2p: false,
            direct_room: false,
            push_seq: 0,
            synced_text: String::new(),
            hydrated: false,
            last_awareness: None,
            awareness_sent_at: None,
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

    /// Simula (ou desfaz) a entrada como Viewer, sem rede (usado pelos testes headless do Linux).
    #[cfg(target_os = "linux")]
    #[cfg(test)]
    pub fn set_viewer_for_test(&mut self, on: bool) {
        self.active = on;
        self.role = on.then_some(PeerRole::Viewer);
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

    /// Estado atual do transporte de dados (`Ws`, `Connecting`, `Rtc`).
    #[cfg_attr(not(test), allow(dead_code))]
    #[must_use]
    pub const fn transport_status(&self) -> TransportStatus {
        self.transport_status
    }

    /// Indica se o transporte direto P2P está habilitado na sessão atual.
    #[must_use]
    pub const fn p2p_enabled(&self) -> bool {
        self.p2p_enabled
    }

    /// `true` quando a sessão pode alternar o P2P (Host com P2P ou convidado de sala com `#h=`).
    #[must_use]
    pub const fn can_toggle_p2p(&self) -> bool {
        self.can_toggle_p2p
    }

    /// `true` numa sala direta sem servidor (não existe caminho de relay para onde voltar).
    #[must_use]
    pub const fn is_direct_room(&self) -> bool {
        self.direct_room
    }

    /// `true` quando este Desktop hospeda uma sala direta (gera convites e aceita respostas).
    #[must_use]
    pub fn is_direct_host(&self) -> bool {
        self.direct_room && self.role == Some(PeerRole::Host)
    }

    /// Sala direta (Host): pede um convite de uso único para `role`; o resultado chega como
    /// [`CollabEvent::DirectInvite`].
    pub fn create_direct_invite(&mut self, role: PeerRole) {
        if !self.is_direct_host() {
            return;
        }
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.try_send(BridgeCommand::CreateDirectInvite { role });
        }
    }

    /// Sala direta (Host): entrega o código `dbml-answer:` colado; o resultado chega como
    /// [`CollabEvent::DirectAccepted`] ou [`CollabEvent::DirectFailed`].
    pub fn accept_direct_answer(&mut self, code: &str) {
        if !self.is_direct_host() {
            return;
        }
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.try_send(BridgeCommand::AcceptDirectAnswer {
                code: code.trim().to_string(),
            });
        }
    }

    /// Força o tráfego de dados pelo WebSocket / relay, encerrando conexões diretas P2P.
    pub fn force_relay(&mut self) {
        if !self.active || self.direct_room {
            return;
        }
        self.p2p_enabled = false;
        self.transport_status = TransportStatus::Ws;
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.try_send(BridgeCommand::ForceRelay);
        }
    }

    /// Alterna o uso de P2P na sessão ativa (`false` equivale a [`Self::force_relay`]).
    pub fn set_p2p_enabled(&mut self, enabled: bool) {
        if !self.active {
            return;
        }
        if !enabled {
            self.force_relay();
            return;
        }
        if !self.can_toggle_p2p {
            return;
        }
        self.p2p_enabled = true;
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.try_send(BridgeCommand::SetP2pEnabled(true));
        }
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
        self.transport_status = TransportStatus::Ws;
        self.p2p_enabled = false;
        self.can_toggle_p2p = false;
        self.direct_room = false;
        self.push_seq = 0;
        self.hydrated = seed_text.is_some();
        self.synced_text = seed_text.unwrap_or_default().to_string();
        self.last_awareness = None;
        self.awareness_sent_at = None;
        (cmd_rx, sink)
    }

    fn runtime_handle(&self) -> anyhow::Result<tokio::runtime::Handle> {
        self.runtime
            .as_ref()
            .map(|rt| rt.handle().clone())
            .ok_or_else(|| anyhow::anyhow!("Collab Tokio runtime unavailable"))
    }

    /// Inicia o Host embutido (E2EE) semeado com `dbml` e `layout` sem P2P (D15).
    ///
    /// # Errors
    ///
    /// Runtime indisponível ou falha de entropia ao gerar credenciais.
    pub fn start_local_host(
        &mut self,
        dbml: &str,
        layout: &SidecarLayoutSnapshot,
        mode: CollabHostMode,
        display_name: &str,
    ) -> anyhow::Result<()> {
        self.start_local_host_with_p2p(dbml, layout, mode, display_name, HostP2pOptions::default())
    }

    /// Inicia o Host embutido (E2EE) com opções explícitas de P2P (opt-in D15).
    ///
    /// # Errors
    ///
    /// Runtime indisponível ou falha de entropia ao gerar credenciais / identidade P-256.
    pub fn start_local_host_with_p2p(
        &mut self,
        dbml: &str,
        layout: &SidecarLayoutSnapshot,
        mode: CollabHostMode,
        display_name: &str,
        p2p: HostP2pOptions,
    ) -> anyhow::Result<()> {
        let handle = self.runtime_handle()?;
        let creds = RoomCreds::generate()?;
        let doc = CollabDoc::from_initial(dbml, layout)?;
        let nonces = NonceGenerator::new()?;
        let identity = if p2p.enable_p2p {
            Some(HostIdentity::generate()?)
        } else {
            None
        };
        let (cmd_rx, sink) = self.begin(Some(PeerRole::Host), Some(dbml));
        self.p2p_enabled = p2p.enable_p2p;
        self.can_toggle_p2p = p2p.enable_p2p;
        announce_normalized_seed(&sink, &doc, dbml);
        let mut setup = host::HostSetup::new(&creds, doc, nonces, mode, display_name);
        if let Some(id) = identity {
            setup = setup.with_p2p(id, p2p.stun_servers);
        }
        handle.spawn(host::run_embedded_host(setup, cmd_rx, sink));
        Ok(())
    }

    /// Registra a sala no relay (só hashes dos tokens) e conecta como Host sem P2P (D15).
    ///
    /// # Errors
    ///
    /// Runtime indisponível ou falha de entropia ao gerar credenciais.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn start_relay_host(
        &mut self,
        relay_url: &str,
        relay_secret: Option<&str>,
        dbml: &str,
        layout: &SidecarLayoutSnapshot,
        display_name: &str,
    ) -> anyhow::Result<()> {
        self.start_relay_host_with_p2p(
            relay_url,
            relay_secret,
            dbml,
            layout,
            display_name,
            HostP2pOptions::default(),
        )
    }

    /// Registra a sala no relay e conecta como Host, opcionalmente habilitando P2P WebRTC (D15).
    ///
    /// # Errors
    ///
    /// Runtime indisponível ou falha de entropia ao gerar credenciais / identidade P-256.
    pub fn start_relay_host_with_p2p(
        &mut self,
        relay_url: &str,
        relay_secret: Option<&str>,
        dbml: &str,
        layout: &SidecarLayoutSnapshot,
        display_name: &str,
        p2p: HostP2pOptions,
    ) -> anyhow::Result<()> {
        let handle = self.runtime_handle()?;
        let creds = RoomCreds::generate()?;
        let doc = CollabDoc::from_initial(dbml, layout)?;
        let nonces = NonceGenerator::new()?;
        let host_identity = if p2p.enable_p2p {
            Some(HostIdentity::generate()?)
        } else {
            None
        };
        let host_key_b64 = host_identity
            .as_ref()
            .map(|id| id.public_key().to_base64url());
        let origin = relay::relay_http_origin(relay_url);
        let registration = relay::RelayRegistration {
            room_id: creds.room_id.clone(),
            host_token_hash: sha256_hex(&creds.host_token),
            editor_token_hash: sha256_hex(&creds.editor_token),
            viewer_token_hash: sha256_hex(&creds.viewer_token),
        };
        let invite = (
            creds.invite(
                &origin,
                &creds.editor_token,
                Some(relay_url),
                host_key_b64.as_deref(),
            ),
            creds.invite(
                &origin,
                &creds.viewer_token,
                Some(relay_url),
                host_key_b64.as_deref(),
            ),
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
            host_public_key: None,
            allow_p2p: false,
            stun_servers: p2p.stun_servers,
            host_identity,
        };
        let secret = relay_secret
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let (cmd_rx, sink) = self.begin(Some(PeerRole::Host), Some(dbml));
        self.p2p_enabled = p2p.enable_p2p;
        self.can_toggle_p2p = p2p.enable_p2p;
        announce_normalized_seed(&sink, &cfg.doc, dbml);
        handle.spawn(async move {
            let registered = tokio::task::spawn_blocking(move || {
                relay::register_room(&origin, &registration, secret.as_deref())
            })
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

    /// Inicia a **sala direta sem servidor** (D14): o Host embutido não abre porta TCP nem
    /// registra nada em relay; cada convidado entra por um convite de uso único
    /// ([`Self::create_direct_invite`]) e devolve um código de resposta ([`Self::accept_direct_answer`]).
    ///
    /// # Errors
    ///
    /// Runtime indisponível ou falha de entropia ao gerar credenciais / identidade P-256.
    pub fn start_direct_host(
        &mut self,
        dbml: &str,
        layout: &SidecarLayoutSnapshot,
        display_name: &str,
        stun_servers: Vec<String>,
    ) -> anyhow::Result<()> {
        let handle = self.runtime_handle()?;
        let creds = RoomCreds::generate()?;
        let doc = CollabDoc::from_initial(dbml, layout)?;
        let nonces = NonceGenerator::new()?;
        let identity = HostIdentity::generate()?;
        let (cmd_rx, sink) = self.begin(Some(PeerRole::Host), Some(dbml));
        self.direct_room = true;
        self.p2p_enabled = true;
        self.transport_status = TransportStatus::Connecting;
        announce_normalized_seed(&sink, &doc, dbml);
        let setup =
            host::HostSetup::new(&creds, doc, nonces, CollabHostMode::P2pDirect, display_name)
                .with_p2p(identity, stun_servers);
        handle.spawn(direct::run_direct_host(setup, cmd_rx, sink));
        Ok(())
    }

    /// Entra numa sala direta a partir de um convite com `#o=`/`#os=`. A assinatura do Host é
    /// verificada **antes** de abrir qualquer socket; o código de resposta chega como
    /// [`CollabEvent::DirectAnswer`].
    ///
    /// # Errors
    ///
    /// [`DirectErrorKind::InviteInvalid`] se o link não for um convite direto válido (sem chave,
    /// sem `#h=`, assinatura ou offer adulterados); [`DirectErrorKind::Other`] se o runtime
    /// estiver indisponível.
    pub fn join_direct(
        &mut self,
        raw_url: &str,
        display_name: &str,
        stun_servers: Vec<String>,
    ) -> Result<(), DirectErrorKind> {
        let link = InviteLink::parse(raw_url).map_err(|_| DirectErrorKind::InviteInvalid)?;
        let room_key = link
            .key
            .as_deref()
            .and_then(|k| RoomKey::from_base64url(k).ok())
            .ok_or(DirectErrorKind::InviteInvalid)?;
        direct::verify_invite(&link)?;
        let handle = self
            .runtime_handle()
            .map_err(|e| DirectErrorKind::Other(e.to_string()))?;
        let nonces = NonceGenerator::new().map_err(|e| DirectErrorKind::Other(e.to_string()))?;
        let doc = CollabDoc::new_empty().map_err(|e| DirectErrorKind::Other(e.to_string()))?;
        let cfg = client::ClientConfig {
            ws_url: String::new(),
            room_id: link.room_id.clone(),
            token: link.token.clone(),
            display_name: clamp_display_name(display_name),
            room_key,
            nonces,
            doc,
            role: PeerRole::Viewer,
            hydrated: false,
            invite: None,
            relay_admin: None,
            host_public_key: None,
            allow_p2p: false,
            stun_servers: Vec::new(),
            host_identity: None,
        };
        let (cmd_rx, sink) = self.begin(None, None);
        self.direct_room = true;
        self.p2p_enabled = true;
        self.transport_status = TransportStatus::Connecting;
        self.editor_url = None;
        self.viewer_url = None;
        handle.spawn(direct::run_direct_guest(
            link,
            cfg,
            stun_servers,
            cmd_rx,
            sink,
        ));
        Ok(())
    }

    /// Entra numa sala Host/Relay a partir de um convite `#room=...&t=...&k=...` com P2P habilitado por padrão.
    ///
    /// # Errors
    ///
    /// Convite inválido ou sem chave `k`, ou runtime indisponível.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn join_link(&mut self, raw_url: &str, display_name: &str) -> anyhow::Result<()> {
        self.join_link_with_p2p(raw_url, display_name, GuestP2pOptions::default())
    }

    /// Entra numa sala Host/Relay com configuração explícita de P2P (`allow_p2p`, `stun_servers`).
    ///
    /// # Errors
    ///
    /// Convite inválido ou sem chave `k` / `#h=` malformado, ou runtime indisponível.
    pub fn join_link_with_p2p(
        &mut self,
        raw_url: &str,
        display_name: &str,
        p2p: GuestP2pOptions,
    ) -> anyhow::Result<()> {
        let parsed = InviteLink::parse(raw_url)?;
        let Some(key) = parsed.key.as_deref() else {
            anyhow::bail!("invite link without E2EE key");
        };
        let room_key = RoomKey::from_base64url(key)?;
        let host_public_key = parsed.host_public_key()?;
        let has_host_key = host_public_key.is_some();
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
            host_public_key,
            allow_p2p: p2p.allow_p2p,
            stun_servers: p2p.stun_servers,
            host_identity: None,
        };
        let (cmd_rx, sink) = self.begin(None, None);
        self.can_toggle_p2p = has_host_key;
        self.p2p_enabled = has_host_key && p2p.allow_p2p;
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

    /// O arquivo da aba da sala mudou no disco (só Host): a sala recebe o diff de linhas contra o
    /// estado atual (como o watcher da CLI) e a base local passa a ser o texto do disco.
    pub fn push_external_source(&mut self, text: &str) {
        if !self.is_host() || text == self.synced_text {
            return;
        }
        let Some(tx) = &self.cmd_tx else { return };
        let seq = self.push_seq + 1;
        let cmd = BridgeCommand::PushExternalSource {
            text: text.to_string(),
            seq,
        };
        if tx.try_send(cmd).is_ok() {
            self.push_seq = seq;
            self.synced_text = text.to_string();
        }
    }

    /// Publica uma mudança de cor/collapse do layout local.
    pub fn push_local_style(&self, change: StyleChange) {
        if !self.can_publish() {
            return;
        }
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.try_send(BridgeCommand::PushStyle(change));
        }
    }

    /// Publica a presença local (cursor, seleção, arrasto, câmera). Repetida ou dentro de
    /// [`AWARENESS_THROTTLE_MS`] desde o último envio = ignorada (a UI chama a cada tick).
    pub fn push_local_awareness(&mut self, draft: AwarenessDraft) {
        self.push_local_awareness_at(draft, Instant::now());
    }

    /// Igual a [`Self::push_local_awareness`] com o relógio injetado; `true` se enviou.
    pub(crate) fn push_local_awareness_at(&mut self, draft: AwarenessDraft, now: Instant) -> bool {
        if !self.active || self.last_awareness.as_ref() == Some(&draft) {
            return false;
        }
        let throttle = Duration::from_millis(AWARENESS_THROTTLE_MS);
        if self
            .awareness_sent_at
            .is_some_and(|t| now.duration_since(t) < throttle)
        {
            return false;
        }
        let Some(tx) = &self.cmd_tx else { return false };
        if tx
            .try_send(BridgeCommand::PushAwareness(draft.clone()))
            .is_err()
        {
            return false;
        }
        self.last_awareness = Some(draft);
        self.awareness_sent_at = Some(now);
        true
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
        self.transport_status = TransportStatus::Ws;
        self.p2p_enabled = false;
        self.can_toggle_p2p = false;
        self.direct_room = false;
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
                CollabEvent::TransportStatusChanged(status) => {
                    self.transport_status = *status;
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
