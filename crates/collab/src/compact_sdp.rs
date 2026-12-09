//! SDP compacto da sala direta sem servidor (D14): só os campos variáveis de um SDP de
//! `DataChannel`, serializados em `postcard`, cifrados com `AES-256-GCM` (AAD `[0x05] ‖ room_id`) e
//! codificados em base64url.
//!
//! O perfil de mídia é fixo (somente `m=application ... webrtc-datachannel`, SCTP porta 5000), então
//! o SDP completo é reconstruído por um template com CRLF. Este módulo é puro: sem IO nem relógio.
//!
//! Layout binário (compatível byte a byte com `packages/collab-protocol/src/compact-sdp.ts`):
//!
//! ```text
//! version:u8  ice_ufrag:str  ice_pwd:str  mid:str  fingerprint:[u8;32]  setup:varint
//! candidates:varint-len ( kind:varint  ip:varint-tag(0=v4,1=v6)+4|16 bytes  port:varint  priority:varint )*
//! ```

use std::fmt::Write as _;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::constants::{
    AES_GCM_TAG_LEN, COMPACT_SDP_VERSION, DIRECT_ANSWER_PREFIX, DTLS_FINGERPRINT_LEN, FRAME_SIGNAL,
    MAX_COMPACT_CANDIDATES, MAX_COMPACT_ICE_FIELD_BYTES, MAX_COMPACT_MID_BYTES,
    MAX_COMPACT_SDP_B64_CHARS, MAX_COMPACT_SDP_HARD_B64_CHARS, NONCE_LEN, SDP_CONCEALED_RADDR_V4,
    SDP_CONCEALED_RADDR_V6, SDP_CRLF, SDP_END_OF_CANDIDATES, SDP_FINGERPRINT_ALGO,
    SDP_MAX_MESSAGE_SIZE, SDP_MEDIA_LINE, SDP_SCTP_PORT, SDP_SETUP_ACTIVE, SDP_SETUP_ACTPASS,
    SDP_SETUP_PASSIVE, UPGRADE_ID_BYTES_LEN,
};
use crate::crypto::{NonceGenerator, RoomKey};
use crate::error::CollabError;
use crate::signal::{HostIdentity, HostPublicKey};

const SDP_LINE_CANDIDATE: &str = "a=candidate:";
const SDP_LINE_ICE_UFRAG: &str = "a=ice-ufrag:";
const SDP_LINE_ICE_PWD: &str = "a=ice-pwd:";
const SDP_LINE_FINGERPRINT: &str = "a=fingerprint:";
const SDP_LINE_SETUP: &str = "a=setup:";
const SDP_LINE_MID: &str = "a=mid:";
const SDP_LINE_GROUP_BUNDLE: &str = "a=group:BUNDLE ";
const SDP_LINE_SCTP_PORT: &str = "a=sctp-port:";
const SDP_LINE_MAX_MESSAGE_SIZE: &str = "a=max-message-size:";
const SDP_CANDIDATE_TYPE_HOST: &str = "host";
const SDP_CANDIDATE_TYPE_SRFLX: &str = "srflx";
const SDP_CANDIDATE_TYPE_PRFLX: &str = "prflx";
const SDP_LINE_MEDIA_PREFIX: &str = "m=";
const SDP_MEDIA_APPLICATION: &str = "m=application";
const SDP_DATACHANNEL_FORMAT: &str = "webrtc-datachannel";
const SDP_TRANSPORT_UDP: &str = "udp";
const SDP_CANDIDATE_COMPONENT_RTP: &str = "1";
const SDP_CANDIDATE_TYPE_TOKEN: &str = "typ";
const CANDIDATE_MIN_TOKENS: usize = 8;
const CANDIDATE_IDX_COMPONENT: usize = 1;
const CANDIDATE_IDX_PROTO: usize = 2;
const CANDIDATE_IDX_PRIORITY: usize = 3;
const CANDIDATE_IDX_IP: usize = 4;
const CANDIDATE_IDX_PORT: usize = 5;
const CANDIDATE_IDX_TYP_KEYWORD: usize = 6;
const CANDIDATE_IDX_TYPE: usize = 7;
const FINGERPRINT_SEPARATOR: char = ':';
const HEX_RADIX: u32 = 16;
const BASE64_BITS_PER_CHAR_NUM: usize = 4;
const BASE64_BITS_PER_CHAR_DEN: usize = 3;
const BASE64_UNPADDED_ROUNDING: usize = 2;
const SDP_ORIGIN_LINE: &str = "o=- 0 2 IN IP4 127.0.0.1";
const SDP_VERSION_LINE: &str = "v=0";
const SDP_SESSION_NAME_LINE: &str = "s=-";
const SDP_TIMING_LINE: &str = "t=0 0";
const SDP_CONNECTION_LINE: &str = "c=IN IP4 0.0.0.0";

/// Tipo de candidato ICE suportado no formato compacto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CandidateKind {
    /// Candidato de interface local.
    Host,
    /// Candidato refletido pelo servidor STUN.
    Srflx,
    /// Candidato descoberto por um check de conectividade.
    Prflx,
}

impl CandidateKind {
    const fn sdp_token(self) -> &'static str {
        match self {
            Self::Host => SDP_CANDIDATE_TYPE_HOST,
            Self::Srflx => SDP_CANDIDATE_TYPE_SRFLX,
            Self::Prflx => SDP_CANDIDATE_TYPE_PRFLX,
        }
    }

    fn from_sdp_token(token: &str) -> Option<Self> {
        match token {
            SDP_CANDIDATE_TYPE_HOST => Some(Self::Host),
            SDP_CANDIDATE_TYPE_SRFLX => Some(Self::Srflx),
            SDP_CANDIDATE_TYPE_PRFLX => Some(Self::Prflx),
            _ => None,
        }
    }
}

/// Endereço IP de um candidato (IPv4 ou IPv6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CompactIp {
    /// IPv4 (4 bytes).
    V4([u8; 4]),
    /// IPv6 (16 bytes).
    V6([u8; 16]),
}

impl From<IpAddr> for CompactIp {
    fn from(ip: IpAddr) -> Self {
        match ip {
            IpAddr::V4(v4) => Self::V4(v4.octets()),
            IpAddr::V6(v6) => Self::V6(v6.octets()),
        }
    }
}

impl From<CompactIp> for IpAddr {
    fn from(ip: CompactIp) -> Self {
        match ip {
            CompactIp::V4(b) => Self::V4(Ipv4Addr::from(b)),
            CompactIp::V6(b) => Self::V6(Ipv6Addr::from(b)),
        }
    }
}

/// Candidato ICE UDP componente 1 (tipo, IP, porta e prioridade).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompactCandidate {
    /// Tipo do candidato.
    pub kind: CandidateKind,
    /// Endereço IP.
    pub ip: CompactIp,
    /// Porta UDP.
    pub port: u16,
    /// Prioridade ICE.
    pub priority: u32,
}

/// Papel DTLS (`a=setup`) anunciado no SDP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CompactSetup {
    /// Offer: aceita qualquer papel.
    Actpass,
    /// Answer: o respondedor inicia o DTLS.
    Active,
    /// Answer: o respondedor aguarda o DTLS.
    Passive,
}

/// Lado do handshake SDP ao reconstruir o texto completo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SdpKind {
    /// Reconstrói um offer (`a=setup:actpass`).
    Offer,
    /// Reconstrói uma answer (`a=setup:active` ou `passive`).
    Answer,
}

/// Campos variáveis de um SDP de `DataChannel` (formato compacto da sala direta).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompactSdp {
    /// Versão do formato ([`COMPACT_SDP_VERSION`]).
    pub version: u8,
    /// `a=ice-ufrag`.
    pub ice_ufrag: String,
    /// `a=ice-pwd`.
    pub ice_pwd: String,
    /// `a=mid` (o `str0m` sorteia 3 caracteres; navegadores usam `0`).
    pub mid: String,
    /// Fingerprint DTLS `SHA-256`.
    pub fingerprint: [u8; DTLS_FINGERPRINT_LEN],
    /// `a=setup`.
    pub setup: CompactSetup,
    /// Até [`MAX_COMPACT_CANDIDATES`] candidatos.
    pub candidates: Vec<CompactCandidate>,
}

impl CompactSdp {
    /// Valida limites e coerência do perfil.
    ///
    /// # Errors
    ///
    /// Retorna [`CollabError::InvalidCompactSdp`] se algum campo estiver fora dos limites.
    pub fn validate(&self) -> Result<(), CollabError> {
        if self.version != COMPACT_SDP_VERSION {
            return Err(CollabError::InvalidCompactSdp("unsupported version"));
        }
        validate_token(&self.ice_ufrag, MAX_COMPACT_ICE_FIELD_BYTES)?;
        validate_token(&self.ice_pwd, MAX_COMPACT_ICE_FIELD_BYTES)?;
        validate_token(&self.mid, MAX_COMPACT_MID_BYTES)?;
        if self.candidates.len() > MAX_COMPACT_CANDIDATES {
            return Err(CollabError::InvalidCompactSdp("too many candidates"));
        }
        if self.candidates.iter().any(|c| c.port == 0) {
            return Err(CollabError::InvalidCompactSdp("candidate port is zero"));
        }
        Ok(())
    }

    /// Serializa em `postcard` (após [`Self::validate`]).
    ///
    /// # Errors
    ///
    /// Retorna [`CollabError::InvalidCompactSdp`] se inválido ou se a serialização falhar.
    pub fn to_postcard(&self) -> Result<Vec<u8>, CollabError> {
        self.validate()?;
        postcard::to_allocvec(self)
            .map_err(|_| CollabError::InvalidCompactSdp("postcard serialization failed"))
    }

    /// Decodifica de `postcard`, recusando bytes sobrando e campos inválidos.
    ///
    /// # Errors
    ///
    /// Retorna [`CollabError::InvalidCompactSdp`] para entrada truncada, com sobras ou inválida.
    pub fn from_postcard(bytes: &[u8]) -> Result<Self, CollabError> {
        let (value, rest) = postcard::take_from_bytes::<Self>(bytes)
            .map_err(|_| CollabError::InvalidCompactSdp("malformed postcard payload"))?;
        if !rest.is_empty() {
            return Err(CollabError::InvalidCompactSdp("trailing bytes"));
        }
        value.validate()?;
        Ok(value)
    }

    /// Extrai os campos variáveis de um SDP completo (Chrome, Firefox, Safari ou `str0m`).
    ///
    /// Candidatos TCP, componente RTCP, hostnames (`.local` mDNS) e tipos desconhecidos são
    /// descartados; se sobrarem mais que [`MAX_COMPACT_CANDIDATES`], ficam os de maior prioridade.
    ///
    /// # Errors
    ///
    /// Retorna [`CollabError::InvalidCompactSdp`] se faltar credencial ICE, fingerprint, `setup`
    /// ou `mid`, se o fingerprint não for `SHA-256` ou se não houver um `m=application` de
    /// `DataChannel` único.
    pub fn from_sdp(sdp: &str) -> Result<Self, CollabError> {
        let mut ufrag = None;
        let mut pwd = None;
        let mut mid = None;
        let mut fingerprint = None;
        let mut setup = None;
        let mut candidates: Vec<CompactCandidate> = Vec::new();
        let mut media_sections = 0usize;

        for raw in sdp.lines() {
            let line = raw.trim();
            if let Some(rest) = line.strip_prefix(SDP_LINE_MEDIA_PREFIX) {
                let is_datachannel = line.starts_with(SDP_MEDIA_APPLICATION)
                    && rest.contains(SDP_DATACHANNEL_FORMAT);
                if !is_datachannel {
                    return Err(CollabError::InvalidCompactSdp(
                        "only a webrtc-datachannel m-line is supported",
                    ));
                }
                media_sections += 1;
            } else if let Some(v) = line.strip_prefix(SDP_LINE_ICE_UFRAG) {
                ufrag.get_or_insert_with(|| v.trim().to_string());
            } else if let Some(v) = line.strip_prefix(SDP_LINE_ICE_PWD) {
                pwd.get_or_insert_with(|| v.trim().to_string());
            } else if let Some(v) = line.strip_prefix(SDP_LINE_MID) {
                mid.get_or_insert_with(|| v.trim().to_string());
            } else if let Some(v) = line.strip_prefix(SDP_LINE_FINGERPRINT) {
                if fingerprint.is_none() {
                    fingerprint = Some(parse_fingerprint(v)?);
                }
            } else if let Some(v) = line.strip_prefix(SDP_LINE_SETUP) {
                if setup.is_none() {
                    setup = Some(parse_setup(v.trim())?);
                }
            } else if let Some(v) = line.strip_prefix(SDP_LINE_CANDIDATE)
                && let Some(candidate) = parse_candidate_line(v)
            {
                candidates.push(candidate);
            }
        }

        if media_sections != 1 {
            return Err(CollabError::InvalidCompactSdp(
                "expected exactly one webrtc-datachannel m-line",
            ));
        }
        candidates.sort_by_key(|c| std::cmp::Reverse(c.priority));
        let mut unique: Vec<CompactCandidate> = Vec::with_capacity(candidates.len());
        for cand in candidates {
            if !unique
                .iter()
                .any(|u| u.ip == cand.ip && u.port == cand.port)
            {
                unique.push(cand);
            }
        }
        unique.truncate(MAX_COMPACT_CANDIDATES);
        let candidates = unique;

        let compact = Self {
            version: COMPACT_SDP_VERSION,
            ice_ufrag: ufrag.ok_or(CollabError::InvalidCompactSdp("missing ice-ufrag"))?,
            ice_pwd: pwd.ok_or(CollabError::InvalidCompactSdp("missing ice-pwd"))?,
            mid: mid.ok_or(CollabError::InvalidCompactSdp("missing mid"))?,
            fingerprint: fingerprint
                .ok_or(CollabError::InvalidCompactSdp("missing fingerprint"))?,
            setup: setup.ok_or(CollabError::InvalidCompactSdp("missing setup"))?,
            candidates,
        };
        compact.validate()?;
        Ok(compact)
    }

    /// Reconstrói o SDP completo (CRLF, `a=setup` coerente com `kind`, `a=end-of-candidates`).
    ///
    /// # Errors
    ///
    /// Retorna [`CollabError::InvalidCompactSdp`] se o compacto for inválido ou se `setup` não
    /// combinar com `kind` (offer exige `actpass`; answer proíbe `actpass`).
    pub fn to_sdp(&self, kind: SdpKind) -> Result<String, CollabError> {
        self.validate()?;
        match (kind, self.setup) {
            (SdpKind::Offer, CompactSetup::Actpass)
            | (SdpKind::Answer, CompactSetup::Active | CompactSetup::Passive) => {}
            (SdpKind::Offer, _) => {
                return Err(CollabError::InvalidCompactSdp(
                    "offer must use setup:actpass",
                ));
            }
            (SdpKind::Answer, CompactSetup::Actpass) => {
                return Err(CollabError::InvalidCompactSdp(
                    "answer must use setup:active or setup:passive",
                ));
            }
        }

        let mut lines: Vec<String> = vec![
            SDP_VERSION_LINE.into(),
            SDP_ORIGIN_LINE.into(),
            SDP_SESSION_NAME_LINE.into(),
            SDP_TIMING_LINE.into(),
            format!("{SDP_LINE_GROUP_BUNDLE}{}", self.mid),
            SDP_MEDIA_LINE.into(),
            SDP_CONNECTION_LINE.into(),
        ];
        for (idx, cand) in self.candidates.iter().enumerate() {
            lines.push(candidate_line(idx, cand));
        }
        lines.push(SDP_END_OF_CANDIDATES.into());
        lines.push(format!("{SDP_LINE_ICE_UFRAG}{}", self.ice_ufrag));
        lines.push(format!("{SDP_LINE_ICE_PWD}{}", self.ice_pwd));
        lines.push(format!(
            "{SDP_LINE_FINGERPRINT}{SDP_FINGERPRINT_ALGO} {}",
            format_fingerprint(&self.fingerprint)
        ));
        lines.push(format!("{SDP_LINE_SETUP}{}", setup_token(self.setup)));
        lines.push(format!("{SDP_LINE_MID}{}", self.mid));
        lines.push(format!("{SDP_LINE_SCTP_PORT}{SDP_SCTP_PORT}"));
        lines.push(format!("{SDP_LINE_MAX_MESSAGE_SIZE}{SDP_MAX_MESSAGE_SIZE}"));

        let mut out = String::new();
        for line in lines {
            out.push_str(&line);
            out.push_str(SDP_CRLF);
        }
        Ok(out)
    }

    /// Remove os candidatos de menor prioridade até o SDP cifrado caber em
    /// [`MAX_COMPACT_SDP_B64_CHARS`], sem nunca zerar a lista se couber ao menos um.
    ///
    /// `prefix_len` é a quantidade de bytes extras do plaintext (ex.: `upgrade_id` da answer).
    pub fn trim_candidates_to_budget(&mut self, prefix_len: usize) {
        self.candidates
            .sort_by_key(|c| std::cmp::Reverse(c.priority));
        while self.candidates.len() > 1 {
            let Ok(bytes) = postcard::to_allocvec(&*self) else {
                return;
            };
            if sealed_b64_len(bytes.len() + prefix_len) <= MAX_COMPACT_SDP_B64_CHARS {
                return;
            }
            self.candidates.pop();
        }
    }
}

/// Comprimento base64url sem padding de um frame cifrado (`[tag][nonce][ct][tag GCM]`) com
/// `plaintext_len` bytes de texto claro.
#[must_use]
pub const fn sealed_b64_len(plaintext_len: usize) -> usize {
    let wire = 1 + NONCE_LEN + plaintext_len + AES_GCM_TAG_LEN;
    (wire * BASE64_BITS_PER_CHAR_NUM + BASE64_UNPADDED_ROUNDING) / BASE64_BITS_PER_CHAR_DEN
}

fn seal_bytes(
    plaintext: &[u8],
    room_id: &str,
    key: &RoomKey,
    nonces: &NonceGenerator,
) -> Result<String, CollabError> {
    let frame = key.encrypt_frame(FRAME_SIGNAL, room_id, plaintext, nonces.next_nonce()?)?;
    let encoded = URL_SAFE_NO_PAD.encode(frame);
    if encoded.len() > MAX_COMPACT_SDP_HARD_B64_CHARS {
        return Err(CollabError::InvalidCompactSdp("sealed payload too large"));
    }
    Ok(encoded)
}

fn open_bytes(b64: &str, room_id: &str, key: &RoomKey) -> Result<Vec<u8>, CollabError> {
    let trimmed = b64.trim();
    if trimmed.len() > MAX_COMPACT_SDP_HARD_B64_CHARS {
        return Err(CollabError::InvalidCompactSdp("sealed payload too large"));
    }
    let frame = URL_SAFE_NO_PAD
        .decode(trimmed)
        .map_err(|_| CollabError::InvalidCompactSdp("invalid base64url"))?;
    let (raw_tag, plaintext) = key.decrypt_frame(&frame, room_id)?;
    if raw_tag != FRAME_SIGNAL {
        return Err(CollabError::InvalidCompactSdp(
            "unexpected sealed frame tag",
        ));
    }
    Ok(plaintext)
}

/// Deriva o `upgrade_id` (base64url dos primeiros 16 bytes do `SHA-256`) de um offer compacto.
#[must_use]
pub fn derive_direct_upgrade_id(compact_postcard: &[u8]) -> String {
    let digest = Sha256::digest(compact_postcard);
    URL_SAFE_NO_PAD.encode(&digest[..UPGRADE_ID_BYTES_LEN])
}

/// Convite direto emitido pelo Host: offer compacto cifrado (`#o=`) e assinatura (`#os=`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectOffer {
    /// Identificador do convite (derivado do offer; chave do PC pendente no Host).
    pub upgrade_id: String,
    /// Offer compacto cifrado em base64url (`#o=`).
    pub sealed_b64: String,
    /// Assinatura ECDSA P-256 (`"dbml-p2p-direct-v1" ‖ room_id ‖ upgrade_id ‖ SHA-256(compacto)`).
    pub sig_b64: String,
}

impl DirectOffer {
    /// Cifra e assina `compact` (offer, `setup:actpass`) com a identidade do Host.
    ///
    /// # Errors
    ///
    /// Retorna [`CollabError`] se o compacto for inválido, não for um offer ou a cifra falhar.
    pub fn seal(
        compact: &CompactSdp,
        identity: &HostIdentity,
        room_id: &str,
        key: &RoomKey,
        nonces: &NonceGenerator,
    ) -> Result<Self, CollabError> {
        if compact.setup != CompactSetup::Actpass {
            return Err(CollabError::InvalidCompactSdp(
                "offer must use setup:actpass",
            ));
        }
        let bytes = compact.to_postcard()?;
        let upgrade_id = derive_direct_upgrade_id(&bytes);
        let sig_b64 = identity.sign_direct_offer(room_id, &upgrade_id, &bytes);
        let sealed_b64 = seal_bytes(&bytes, room_id, key, nonces)?;
        Ok(Self {
            upgrade_id,
            sealed_b64,
            sig_b64,
        })
    }

    /// Abre o offer cifrado e verifica a assinatura do Host **antes** de devolver o compacto.
    ///
    /// # Errors
    ///
    /// Retorna [`CollabError::DecryptFailed`], [`CollabError::InvalidCompactSdp`] ou
    /// [`CollabError::InvalidSignature`] se algo foi adulterado.
    pub fn open_verified(
        sealed_b64: &str,
        sig_b64: &str,
        room_id: &str,
        key: &RoomKey,
        host_key: &HostPublicKey,
    ) -> Result<(String, CompactSdp), CollabError> {
        let bytes = open_bytes(sealed_b64, room_id, key)?;
        let upgrade_id = derive_direct_upgrade_id(&bytes);
        host_key.verify_direct_offer(room_id, &upgrade_id, &bytes, sig_b64)?;
        let compact = CompactSdp::from_postcard(&bytes)?;
        if compact.setup != CompactSetup::Actpass {
            return Err(CollabError::InvalidCompactSdp(
                "offer must use setup:actpass",
            ));
        }
        Ok((upgrade_id, compact))
    }
}

/// Resposta do convidado a um convite direto (`dbml-answer:<base64url>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectAnswer {
    /// `upgrade_id` do convite respondido (16 bytes em base64url).
    pub upgrade_id: String,
    /// Answer compacto (`setup:active` ou `passive`).
    pub sdp: CompactSdp,
}

impl DirectAnswer {
    /// Cifra a resposta e devolve o código completo com prefixo [`DIRECT_ANSWER_PREFIX`].
    ///
    /// # Errors
    ///
    /// Retorna [`CollabError`] se o `upgrade_id` não tiver 16 bytes, o compacto for inválido ou
    /// a cifra falhar.
    pub fn seal_code(
        &self,
        room_id: &str,
        key: &RoomKey,
        nonces: &NonceGenerator,
    ) -> Result<String, CollabError> {
        if self.sdp.setup == CompactSetup::Actpass {
            return Err(CollabError::InvalidCompactSdp(
                "answer must use setup:active or setup:passive",
            ));
        }
        let id_bytes = decode_upgrade_id(&self.upgrade_id)?;
        let mut plaintext = id_bytes.to_vec();
        plaintext.extend_from_slice(&self.sdp.to_postcard()?);
        let sealed = seal_bytes(&plaintext, room_id, key, nonces)?;
        Ok(format!("{DIRECT_ANSWER_PREFIX}{sealed}"))
    }

    /// Abre um código `dbml-answer:<base64url>` (autenticado pelo AES-GCM da sala).
    ///
    /// # Errors
    ///
    /// Retorna [`CollabError::InvalidCompactSdp`] sem o prefixo ou malformado e
    /// [`CollabError::DecryptFailed`] se a autenticação falhar.
    pub fn open_code(code: &str, room_id: &str, key: &RoomKey) -> Result<Self, CollabError> {
        let sealed = code
            .trim()
            .strip_prefix(DIRECT_ANSWER_PREFIX)
            .ok_or(CollabError::InvalidCompactSdp("missing answer prefix"))?;
        let plaintext = open_bytes(sealed, room_id, key)?;
        if plaintext.len() <= UPGRADE_ID_BYTES_LEN {
            return Err(CollabError::InvalidCompactSdp("answer payload too short"));
        }
        let (id_bytes, sdp_bytes) = plaintext.split_at(UPGRADE_ID_BYTES_LEN);
        let sdp = CompactSdp::from_postcard(sdp_bytes)?;
        if sdp.setup == CompactSetup::Actpass {
            return Err(CollabError::InvalidCompactSdp(
                "answer must use setup:active or setup:passive",
            ));
        }
        Ok(Self {
            upgrade_id: URL_SAFE_NO_PAD.encode(id_bytes),
            sdp,
        })
    }
}

fn decode_upgrade_id(upgrade_id: &str) -> Result<[u8; UPGRADE_ID_BYTES_LEN], CollabError> {
    URL_SAFE_NO_PAD
        .decode(upgrade_id)
        .ok()
        .and_then(|v| <[u8; UPGRADE_ID_BYTES_LEN]>::try_from(v).ok())
        .ok_or(CollabError::InvalidCompactSdp("invalid upgrade_id"))
}

fn validate_token(value: &str, max: usize) -> Result<(), CollabError> {
    let valid =
        !value.is_empty() && value.len() <= max && value.bytes().all(|b| b.is_ascii_graphic());
    if valid {
        Ok(())
    } else {
        Err(CollabError::InvalidCompactSdp("invalid ICE/mid token"))
    }
}

const fn setup_token(setup: CompactSetup) -> &'static str {
    match setup {
        CompactSetup::Actpass => SDP_SETUP_ACTPASS,
        CompactSetup::Active => SDP_SETUP_ACTIVE,
        CompactSetup::Passive => SDP_SETUP_PASSIVE,
    }
}

fn parse_setup(token: &str) -> Result<CompactSetup, CollabError> {
    match token {
        SDP_SETUP_ACTPASS => Ok(CompactSetup::Actpass),
        SDP_SETUP_ACTIVE => Ok(CompactSetup::Active),
        SDP_SETUP_PASSIVE => Ok(CompactSetup::Passive),
        _ => Err(CollabError::InvalidCompactSdp("unsupported setup value")),
    }
}

fn parse_fingerprint(value: &str) -> Result<[u8; DTLS_FINGERPRINT_LEN], CollabError> {
    let mut parts = value.split_ascii_whitespace();
    let algo = parts.next().unwrap_or_default();
    let hex = parts.next().unwrap_or_default();
    if !algo.eq_ignore_ascii_case(SDP_FINGERPRINT_ALGO) {
        return Err(CollabError::InvalidCompactSdp(
            "fingerprint must be sha-256",
        ));
    }
    let mut out = [0u8; DTLS_FINGERPRINT_LEN];
    let mut count = 0usize;
    for pair in hex.split(FINGERPRINT_SEPARATOR) {
        let byte = u8::from_str_radix(pair, HEX_RADIX)
            .ok()
            .filter(|_| pair.len() == 2)
            .ok_or(CollabError::InvalidCompactSdp("malformed fingerprint"))?;
        let slot = out
            .get_mut(count)
            .ok_or(CollabError::InvalidCompactSdp("fingerprint too long"))?;
        *slot = byte;
        count += 1;
    }
    if count != DTLS_FINGERPRINT_LEN {
        return Err(CollabError::InvalidCompactSdp("fingerprint too short"));
    }
    Ok(out)
}

fn format_fingerprint(fp: &[u8; DTLS_FINGERPRINT_LEN]) -> String {
    let mut out = String::with_capacity(DTLS_FINGERPRINT_LEN * 3);
    for (idx, byte) in fp.iter().enumerate() {
        if idx > 0 {
            out.push(FINGERPRINT_SEPARATOR);
        }
        let _ = write!(out, "{byte:02X}");
    }
    out
}

fn parse_candidate_line(rest: &str) -> Option<CompactCandidate> {
    let tokens: Vec<&str> = rest.split_ascii_whitespace().collect();
    if tokens.len() < CANDIDATE_MIN_TOKENS {
        return None;
    }
    // `rest` começa na foundation (índice 0), logo componente = 1 ... tipo = 7.
    let at = |idx: usize| tokens.get(idx).copied();
    if at(CANDIDATE_IDX_COMPONENT)? != SDP_CANDIDATE_COMPONENT_RTP
        || !at(CANDIDATE_IDX_PROTO)?.eq_ignore_ascii_case(SDP_TRANSPORT_UDP)
        || at(CANDIDATE_IDX_TYP_KEYWORD)? != SDP_CANDIDATE_TYPE_TOKEN
    {
        return None;
    }
    let priority: u32 = at(CANDIDATE_IDX_PRIORITY)?.parse().ok()?;
    let ip: IpAddr = at(CANDIDATE_IDX_IP)?.parse().ok()?;
    let port: u16 = at(CANDIDATE_IDX_PORT)?.parse().ok()?;
    let kind = CandidateKind::from_sdp_token(at(CANDIDATE_IDX_TYPE)?)?;
    (port != 0).then_some(CompactCandidate {
        kind,
        ip: ip.into(),
        port,
        priority,
    })
}

fn candidate_line(index: usize, cand: &CompactCandidate) -> String {
    let ip: IpAddr = cand.ip.into();
    let mut line = format!(
        "{SDP_LINE_CANDIDATE}{} {SDP_CANDIDATE_COMPONENT_RTP} {SDP_TRANSPORT_UDP} {} {ip} {} {SDP_CANDIDATE_TYPE_TOKEN} {}",
        index + 1,
        cand.priority,
        cand.port,
        cand.kind.sdp_token()
    );
    if cand.kind != CandidateKind::Host {
        let raddr = if ip.is_ipv4() {
            SDP_CONCEALED_RADDR_V4
        } else {
            SDP_CONCEALED_RADDR_V6
        };
        let _ = write!(line, " raddr {raddr} rport 0");
    }
    line
}

#[cfg(test)]
mod tests;
