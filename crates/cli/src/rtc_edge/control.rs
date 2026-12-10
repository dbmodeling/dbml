//! Canal de controle do `dbml rtc-edge`: linha de configuração (stdin), comandos (stdin) e eventos
//! (stdout), todos JSON de uma linha.
//!
//! - **stdin, linha 1:** [`EdgeConfig`] com os segredos (token efêmero do edge, chave da sala, chave
//!   privada do Host, tokens dos papéis). Nunca por argv nem variável de ambiente.
//! - **stdin, linhas seguintes:** [`EdgeCommand`] (`create_direct_invite`, `accept_answer`, ...).
//! - **stdout:** [`EdgeEvent`] (`listening`, `transport`, `reconcile`, `direct_invite`, ...). Diagnósticos
//!   vão para o stderr; o stdout carrega só estes eventos.

use collab::signal::{HostIdentity, HostPublicKey};
use collab::{InviteLink, PeerRole, RoomKey};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use crate::constants::{RTC_EDGE_ERR_BAD_CONFIG, RTC_EDGE_MIN_TOKEN_LEN};

/// Papel do processo: define de que lado da sala o edge fica.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum EdgeMode {
    /// Convidado de uma sala já hospedada (WS de sinalização + upgrade RTC + fallback WS).
    Guest,
    /// Host de uma sala registrada num relay: aceita `DataChannel`s e faz a ponte com o relay.
    Host,
    /// Host da sala direta sem servidor (D14): hub local + links RTC admitidos por `ClientHello`.
    DirectHost,
    /// Convidado da sala direta: consome o convite, emite o código de resposta.
    DirectGuest,
}

/// Tokens por papel da sala direta (o edge guarda só os hashes no hub).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomTokens {
    /// Token do Host (a extensão conecta com ele ao WS local).
    pub host: String,
    /// Token do Editor (vai nos convites diretos de Editor).
    pub editor: String,
    /// Token do Viewer (vai nos convites diretos de Viewer).
    pub viewer: String,
}

/// Linha de configuração enviada pela extensão no stdin.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EdgeConfig {
    /// Papel do processo.
    pub mode: EdgeMode,
    /// Token efêmero que o WS local exige (`?edge_token=`), gerado pela extensão.
    pub edge_token: String,
    /// Identificador da sala (`guest`, `host`, `direct-host`; `guest` aceita vir do convite).
    #[serde(default)]
    pub room_id: Option<String>,
    /// Chave E2EE da sala em base64url (`#k=`).
    #[serde(default)]
    pub room_key: Option<String>,
    /// Link de convite completo (`guest`: fonte de sala, chave e `#h=`; `direct-guest`: obrigatório).
    #[serde(default)]
    pub invite: Option<String>,
    /// URL `ws(s)://.../ws/room/<id>` do relay ou do Host (`guest`, `host`).
    #[serde(default)]
    pub ws_url: Option<String>,
    /// Chave pública P-256 do Host (`#h=`), quando o convidado a conhece fora do convite.
    #[serde(default)]
    pub host_key: Option<String>,
    /// Chave privada P-256 do Host (32 bytes em base64url); sem ela o edge gera uma e a anuncia.
    #[serde(default)]
    pub host_private_key: Option<String>,
    /// Tokens por papel (`direct-host`).
    #[serde(default)]
    pub tokens: Option<RoomTokens>,
    /// Servidores STUN; `None` usa os padrões e `[]` desliga o STUN.
    #[serde(default)]
    pub stun_servers: Option<Vec<String>>,
    /// Preferência do convidado (`collab.p2p.allowAsGuest`).
    #[serde(default = "default_allow_p2p")]
    pub allow_p2p: bool,
    /// Origem usada nos convites diretos emitidos (`direct-host`); vazio gera só o fragmento.
    #[serde(default)]
    pub base_url: Option<String>,
}

const fn default_allow_p2p() -> bool {
    true
}

impl std::fmt::Debug for EdgeConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EdgeConfig")
            .field("mode", &self.mode)
            .finish_non_exhaustive()
    }
}

/// Configuração validada de cada modo (segredos já decodificados).
pub enum ResolvedConfig {
    /// Convidado de sala hospedada.
    Guest {
        /// WebSocket remoto.
        ws_url: String,
        /// Sala.
        room_id: String,
        /// Chave E2EE (`None` desliga o P2P).
        room_key: Option<RoomKey>,
        /// Chave pública do Host (`None` desliga o P2P).
        host_key: Option<HostPublicKey>,
        /// Servidores STUN.
        stun: Vec<String>,
        /// Preferência local de P2P.
        allow_p2p: bool,
    },
    /// Host via relay.
    Host {
        /// WebSocket do relay.
        ws_url: String,
        /// Sala.
        room_id: String,
        /// Chave E2EE.
        room_key: RoomKey,
        /// Identidade P-256 do Host.
        identity: HostIdentity,
        /// Servidores STUN.
        stun: Vec<String>,
    },
    /// Host da sala direta.
    DirectHost {
        /// Sala.
        room_id: String,
        /// Chave E2EE.
        room_key: RoomKey,
        /// Identidade P-256 do Host.
        identity: HostIdentity,
        /// Tokens por papel.
        tokens: RoomTokens,
        /// Servidores STUN.
        stun: Vec<String>,
        /// Origem dos links de convite.
        base_url: String,
    },
    /// Convidado da sala direta.
    DirectGuest {
        /// Convite (offer + assinatura + `#h=` + chave).
        invite: Box<InviteLink>,
        /// Servidores STUN.
        stun: Vec<String>,
    },
}

impl ResolvedConfig {
    /// Chave pública anunciada no evento `listening` (modos Host).
    #[must_use]
    pub fn host_public_key(&self) -> Option<String> {
        match self {
            Self::Host { identity, .. } | Self::DirectHost { identity, .. } => {
                Some(identity.public_key().to_base64url())
            }
            _ => None,
        }
    }
}

fn require<T>(value: Option<T>, field: &str, mode: EdgeMode) -> anyhow::Result<T> {
    value.ok_or_else(|| anyhow::anyhow!("o campo `{field}` é obrigatório no modo {mode:?}"))
}

fn decode_identity(private_key: Option<&str>) -> anyhow::Result<HostIdentity> {
    use base64::Engine as _;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let Some(encoded) = private_key else {
        return HostIdentity::generate().map_err(|e| anyhow::anyhow!("identidade do Host: {e}"));
    };
    let raw = URL_SAFE_NO_PAD
        .decode(encoded.trim())
        .map_err(|_| anyhow::anyhow!("`host_private_key` não é base64url"))?;
    let scalar: [u8; collab::constants::P256_SCALAR_LEN] = raw
        .try_into()
        .map_err(|_| anyhow::anyhow!("`host_private_key` precisa de 32 bytes"))?;
    HostIdentity::from_bytes(&scalar).map_err(|e| anyhow::anyhow!("`host_private_key`: {e}"))
}

fn stun_list(configured: Option<Vec<String>>) -> Vec<String> {
    configured.unwrap_or_else(|| {
        collab::constants::DEFAULT_STUN_SERVERS
            .iter()
            .map(|s| (*s).to_string())
            .collect()
    })
}

impl EdgeConfig {
    /// Valida o token efêmero e decodifica os segredos do modo escolhido.
    ///
    /// # Errors
    ///
    /// Erro descritivo (sem ecoar segredos) se faltar campo, houver base64 inválido ou o token do
    /// edge for curto demais.
    pub fn resolve(self) -> anyhow::Result<ResolvedConfig> {
        anyhow::ensure!(
            self.edge_token.len() >= RTC_EDGE_MIN_TOKEN_LEN,
            "`edge_token` precisa de ao menos {RTC_EDGE_MIN_TOKEN_LEN} caracteres"
        );
        let mode = self.mode;
        let stun = stun_list(self.stun_servers);
        match mode {
            EdgeMode::Guest => {
                let invite = self
                    .invite
                    .as_deref()
                    .map(|raw| {
                        InviteLink::parse(raw).map_err(|_| anyhow::anyhow!("convite inválido"))
                    })
                    .transpose()?;
                let room_id = self
                    .room_id
                    .or_else(|| invite.as_ref().map(|l| l.room_id.clone()));
                let key_b64 = self
                    .room_key
                    .or_else(|| invite.as_ref().and_then(|l| l.key.clone()));
                let host_b64 = self
                    .host_key
                    .or_else(|| invite.as_ref().and_then(|l| l.host_key.clone()));
                let room_key = key_b64
                    .as_deref()
                    .map(|k| {
                        RoomKey::from_base64url(k)
                            .map_err(|_| anyhow::anyhow!("`room_key` inválida"))
                    })
                    .transpose()?;
                let host_key = host_b64
                    .as_deref()
                    .map(|k| {
                        HostPublicKey::from_base64url(k)
                            .map_err(|_| anyhow::anyhow!("`host_key` inválida"))
                    })
                    .transpose()?;
                Ok(ResolvedConfig::Guest {
                    ws_url: require(self.ws_url, "ws_url", mode)?,
                    room_id: require(room_id, "room_id", mode)?,
                    room_key,
                    host_key,
                    stun,
                    allow_p2p: self.allow_p2p,
                })
            }
            EdgeMode::Host | EdgeMode::DirectHost => {
                let room_key = RoomKey::from_base64url(&require(self.room_key, "room_key", mode)?)
                    .map_err(|_| anyhow::anyhow!("`room_key` inválida"))?;
                let identity = decode_identity(self.host_private_key.as_deref())?;
                let room_id = require(self.room_id, "room_id", mode)?;
                if mode == EdgeMode::Host {
                    return Ok(ResolvedConfig::Host {
                        ws_url: require(self.ws_url, "ws_url", mode)?,
                        room_id,
                        room_key,
                        identity,
                        stun,
                    });
                }
                Ok(ResolvedConfig::DirectHost {
                    room_id,
                    room_key,
                    identity,
                    tokens: require(self.tokens, "tokens", mode)?,
                    stun,
                    base_url: self.base_url.unwrap_or_default(),
                })
            }
            EdgeMode::DirectGuest => {
                let raw = require(self.invite, "invite", mode)?;
                let invite =
                    InviteLink::parse(&raw).map_err(|_| anyhow::anyhow!("convite inválido"))?;
                anyhow::ensure!(
                    invite.offer.is_some() && invite.offer_sig.is_some(),
                    "o convite direto precisa de `#o=` e `#os=`"
                );
                Ok(ResolvedConfig::DirectGuest {
                    invite: Box::new(invite),
                    stun,
                })
            }
        }
    }
}

/// Estado do caminho de dados exposto à extensão (`Direto (P2P)` / `Conectando direto…` / `Via relay`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TransportStatus {
    /// Dados pelo WebSocket.
    Ws,
    /// Upgrade para RTC em andamento.
    Connecting,
    /// Dados pelo `DataChannel`.
    Rtc,
}

/// Evento emitido no stdout (uma linha JSON, campo `event` como discriminante).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum EdgeEvent {
    /// O WS local está de pé; a extensão conecta em `ws://127.0.0.1:<port>/?edge_token=...`.
    Listening {
        /// Porta efêmera em loopback.
        port: u16,
        /// Modo em execução.
        mode: EdgeMode,
        /// Chave pública `#h=` do Host (modos Host), para os convites.
        #[serde(skip_serializing_if = "Option::is_none")]
        host_key: Option<String>,
    },
    /// O caminho de dados mudou.
    Transport {
        /// Novo estado.
        via: TransportStatus,
    },
    /// O caminho mudou: a extensão deve mandar `SyncStep1` (reconciliação convergente, §3.1).
    Reconcile,
    /// Convite direto emitido (`direct-host`).
    DirectInvite {
        /// Link completo com `#o=`/`#os=`.
        link: String,
        /// Identificador (uso único) do convite.
        upgrade_id: String,
        /// Papel que o token do link concede.
        role: PeerRole,
        /// Validade restante, em ms.
        expires_in_ms: u64,
    },
    /// Código de resposta pronto para devolver ao Host (`direct-guest`).
    DirectAnswer {
        /// `dbml-answer:<...>`.
        code: String,
        /// Convite respondido.
        upgrade_id: String,
    },
    /// O Host aceitou uma resposta (`direct-host`).
    DirectAccepted {
        /// Link RTC que está abrindo.
        link_id: String,
    },
    /// O link direto caiu (ou não abriu) e está sendo recriado com o material já trocado, sem
    /// nova troca manual (`direct-guest`).
    DirectReconnecting {
        /// Tentativa em curso (1-based).
        attempt: u32,
        /// Total de tentativas.
        max: u32,
    },
    /// O link RTC da sala direta terminou (sem canal de sinalização: só com convite novo).
    DirectClosed {
        /// Motivo estático.
        reason: String,
    },
    /// Falha recuperável ou fatal; `code` é estável (`RTC_EDGE_ERR_*`).
    Error {
        /// Código estável.
        code: String,
        /// Mensagem curta para log.
        message: String,
    },
}

impl EdgeEvent {
    /// Atalho para um evento `error`.
    #[must_use]
    pub fn error(code: &str, message: impl Into<String>) -> Self {
        Self::Error {
            code: code.to_string(),
            message: message.into(),
        }
    }

    /// Erro de configuração (emitido antes de o processo sair com falha).
    #[must_use]
    pub fn bad_config(message: impl Into<String>) -> Self {
        Self::error(RTC_EDGE_ERR_BAD_CONFIG, message)
    }
}

/// Comando enviado pela extensão no stdin depois da configuração.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum EdgeCommand {
    /// Emite um convite direto (`direct-host`).
    CreateDirectInvite {
        /// Papel do convidado; ausente usa Editor.
        #[serde(default)]
        role: Option<PeerRole>,
    },
    /// Aceita o código de resposta colado pelo Host (`direct-host`).
    AcceptAnswer {
        /// `dbml-answer:<...>`.
        code: String,
    },
    /// "Forçar via relay": volta ao WS e desliga o P2P na sessão (`guest`).
    ForceRelay,
    /// Liga ou desliga o P2P (`guest`, `host`).
    SetP2pEnabled {
        /// Novo valor da preferência.
        enabled: bool,
    },
}

/// Emissor de eventos para a task que escreve no stdout.
#[derive(Clone)]
pub struct EdgeEvents {
    tx: mpsc::UnboundedSender<EdgeEvent>,
}

impl EdgeEvents {
    /// Cria o emissor e o receptor que a task de escrita consome.
    #[must_use]
    pub fn channel() -> (Self, mpsc::UnboundedReceiver<EdgeEvent>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (Self { tx }, rx)
    }

    /// Enfileira o evento; se a escrita já terminou o evento é descartado.
    pub fn emit(&self, event: EdgeEvent) {
        let _ = self.tx.send(event);
    }
}
