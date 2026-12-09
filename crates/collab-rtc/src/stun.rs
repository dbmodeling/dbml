//! Minimal RFC 5389 STUN Binding Request / Response codec and packet classifier.
//!
//! Coexists on the same UDP socket with `str0m` DTLS/ICE packets per RFC 7983 demultiplexing:
//! our own STUN discovery transactions are matched in `O(1)` by 96-bit transaction ID, while
//! peer ICE Binding Requests expose `USERNAME` (`<local_ufrag>:<remote_ufrag>`) for `O(1)`
//! routing to the target [`str0m::Rtc`] instance.

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::{Duration, Instant};

use crate::constants::{
    STUN_ATTEMPT_TIMEOUT_MS, STUN_ATTR_HEADER_LEN, STUN_ATTR_MAPPED_ADDRESS, STUN_ATTR_USERNAME,
    STUN_ATTR_XOR_MAPPED_ADDRESS, STUN_DEFAULT_PORT, STUN_DISCOVERY_ATTEMPTS, STUN_FAMILY_IPV4,
    STUN_FAMILY_IPV6, STUN_HEADER_LEN, STUN_HEADER_TOP_BITS_MASK, STUN_IPV4_ADDR_ATTR_LEN,
    STUN_IPV6_ADDR_ATTR_LEN, STUN_MAGIC_COOKIE, STUN_MAGIC_COOKIE_U16_HI, STUN_MAX_PENDING_QUERIES,
    STUN_SCHEME_PREFIX, STUN_TXID_LEN, STUN_TXID_OFFSET, STUN_TYPE_BINDING_ERROR,
    STUN_TYPE_BINDING_REQUEST, STUN_TYPE_BINDING_SUCCESS,
};
use crate::error::CollabRtcError;
use crate::socket::DualStackUdpSocket;

/// 96-bit RFC 5389 STUN transaction identifier.
pub type StunTxId = [u8; STUN_TXID_LEN];

/// Parsed STUN header metadata referencing the attribute slice within the packet buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StunHeader<'a> {
    /// STUN message type (`0x0001` request, `0x0101` success response, `0x0111` error response).
    pub msg_type: u16,
    /// 96-bit STUN transaction identifier.
    pub tx_id: StunTxId,
    /// Validated attribute bytes (`msg_len` bytes immediately following the 20-byte header).
    pub attrs: &'a [u8],
}

/// Generates a fresh cryptographic random 96-bit STUN transaction ID.
///
/// # Errors
///
/// Returns [`CollabRtcError::EntropyUnavailable`] if the OS RNG fails.
pub fn generate_tx_id() -> Result<StunTxId, CollabRtcError> {
    let mut tx_id = [0u8; STUN_TXID_LEN];
    getrandom::fill(&mut tx_id).map_err(|e| CollabRtcError::EntropyUnavailable(e.to_string()))?;
    Ok(tx_id)
}

/// Encodes a 20-byte RFC 5389 STUN Binding Request carrying `tx_id`.
#[must_use]
pub fn build_binding_request(tx_id: StunTxId) -> [u8; STUN_HEADER_LEN] {
    let mut buf = [0u8; STUN_HEADER_LEN];
    buf[0..2].copy_from_slice(&STUN_TYPE_BINDING_REQUEST.to_be_bytes());
    buf[2..4].copy_from_slice(&0u16.to_be_bytes());
    buf[4..8].copy_from_slice(&STUN_MAGIC_COOKIE);
    buf[STUN_TXID_OFFSET..STUN_HEADER_LEN].copy_from_slice(&tx_id);
    buf
}

/// Returns `true` when `buf` looks like an RFC 5389 / RFC 7983 STUN packet (`00` top bits,
/// length `>= 20`, and magic cookie `0x2112A442`).
#[must_use]
pub fn is_stun_packet(buf: &[u8]) -> bool {
    buf.len() >= STUN_HEADER_LEN
        && (buf[0] & STUN_HEADER_TOP_BITS_MASK) == 0
        && buf[4..8] == STUN_MAGIC_COOKIE
}

/// Parses and bounds-checks an RFC 5389 STUN header and its attribute payload slice.
#[must_use]
pub fn parse_stun_header(buf: &[u8]) -> Option<StunHeader<'_>> {
    if !is_stun_packet(buf) {
        return None;
    }
    let msg_type = u16::from_be_bytes([buf[0], buf[1]]);
    let msg_len = usize::from(u16::from_be_bytes([buf[2], buf[3]]));
    if !msg_len.is_multiple_of(4) {
        return None;
    }
    let end = STUN_HEADER_LEN.checked_add(msg_len)?;
    if end > buf.len() {
        return None;
    }
    let mut tx_id = [0u8; STUN_TXID_LEN];
    tx_id.copy_from_slice(&buf[STUN_TXID_OFFSET..STUN_HEADER_LEN]);
    Some(StunHeader {
        msg_type,
        tx_id,
        attrs: &buf[STUN_HEADER_LEN..end],
    })
}

/// Extracts `<local_ufrag>` from the `USERNAME` (`0x0006`) attribute of an incoming ICE STUN
/// Binding Request (`0x0001`), enabling `O(1)` routing across active `Rtc` peers.
#[must_use]
pub fn extract_stun_local_ufrag(buf: &[u8]) -> Option<&str> {
    let header = parse_stun_header(buf)?;
    if header.msg_type != STUN_TYPE_BINDING_REQUEST {
        return None;
    }
    for (attr_type, val) in StunAttrIter::new(header.attrs) {
        if attr_type == STUN_ATTR_USERNAME {
            let username = std::str::from_utf8(val).ok()?;
            let (local_ufrag, _remote_ufrag) = username.split_once(':')?;
            return (!local_ufrag.is_empty()).then_some(local_ufrag);
        }
    }
    None
}

/// Parses an RFC 5389 STUN Binding Response (`0x0101` or `0x0111`) matching `expected_tx_id`.
///
/// Prefers `XOR-MAPPED-ADDRESS` (`0x0020`) and falls back to `MAPPED-ADDRESS` (`0x0001`).
/// Returns `Ok(None)` when the STUN server returned a Binding Error Response or omitted a
/// mapped-address attribute.
///
/// # Errors
///
/// Returns [`CollabRtcError::Stun`] if `buf` is malformed, truncated, or carries a mismatched
/// transaction ID.
pub fn parse_binding_response(
    buf: &[u8],
    expected_tx_id: StunTxId,
) -> Result<Option<SocketAddr>, CollabRtcError> {
    let header = parse_stun_header(buf)
        .ok_or_else(|| CollabRtcError::Stun("invalid or truncated STUN header".into()))?;
    if header.tx_id != expected_tx_id {
        return Err(CollabRtcError::Stun(
            "STUN response transaction ID mismatch".into(),
        ));
    }
    if header.msg_type == STUN_TYPE_BINDING_ERROR {
        return Ok(None);
    }
    if header.msg_type != STUN_TYPE_BINDING_SUCCESS {
        return Err(CollabRtcError::Stun(format!(
            "unexpected STUN message type 0x{:04x}",
            header.msg_type
        )));
    }

    let mut xor_mapped = None;
    let mut legacy_mapped = None;

    for (attr_type, val) in StunAttrIter::new(header.attrs) {
        match attr_type {
            STUN_ATTR_XOR_MAPPED_ADDRESS if xor_mapped.is_none() => {
                xor_mapped = decode_xor_mapped_address(val, &header.tx_id);
            }
            STUN_ATTR_MAPPED_ADDRESS if legacy_mapped.is_none() => {
                legacy_mapped = decode_mapped_address(val);
            }
            _ => {}
        }
    }

    Ok(xor_mapped.or(legacy_mapped))
}

/// Normalizes a STUN server URI (e.g., `"stun:stun.cloudflare.com:3478"` or `"127.0.0.1:3478"`)
/// into a `host:port` string suitable for `tokio::net::lookup_host`.
///
/// # Errors
///
/// Returns [`CollabRtcError::Stun`] if the entry is empty or uses a non-`stun:` scheme.
pub fn parse_stun_server_host_port(raw: &str) -> Result<String, CollabRtcError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CollabRtcError::Stun("empty STUN server URI".into()));
    }
    let without_scheme = if trimmed.len() >= STUN_SCHEME_PREFIX.len()
        && trimmed[..STUN_SCHEME_PREFIX.len()].eq_ignore_ascii_case(STUN_SCHEME_PREFIX)
    {
        &trimmed[STUN_SCHEME_PREFIX.len()..]
    } else if trimmed.contains("://") || (trimmed.contains(':') && has_unknown_scheme(trimmed)) {
        return Err(CollabRtcError::Stun(format!(
            "unsupported STUN server URI: {trimmed}"
        )));
    } else {
        trimmed
    };

    let host_port = without_scheme
        .split('?')
        .next()
        .unwrap_or(without_scheme)
        .trim();
    if host_port.is_empty() {
        return Err(CollabRtcError::Stun("missing STUN server host".into()));
    }

    if host_port.starts_with('[') {
        if host_port.contains("]:") {
            return Ok(host_port.to_string());
        }
        return Ok(format!("{host_port}:{STUN_DEFAULT_PORT}"));
    }

    if host_port.contains(':') {
        Ok(host_port.to_string())
    } else {
        Ok(format!("{host_port}:{STUN_DEFAULT_PORT}"))
    }
}

fn has_unknown_scheme(raw: &str) -> bool {
    let Some((prefix, rest)) = raw.split_once(':') else {
        return false;
    };
    !prefix.starts_with('[') && rest.parse::<u16>().is_err() && !rest.contains(']')
}

/// Tracks outstanding STUN `srflx` discovery transactions sharing the Host/Guest UDP socket.
#[derive(Debug, Default)]
pub struct PendingStunQueries {
    pending: HashMap<StunTxId, tokio::sync::oneshot::Sender<Option<SocketAddr>>>,
}

impl PendingStunQueries {
    /// Creates an empty pending STUN transaction table.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a new transaction ID if under [`STUN_MAX_PENDING_QUERIES`].
    ///
    /// # Errors
    ///
    /// Returns [`CollabRtcError::CapacityExceeded`] if too many STUN queries are in flight.
    pub fn insert(
        &mut self,
        tx_id: StunTxId,
        reply: tokio::sync::oneshot::Sender<Option<SocketAddr>>,
    ) -> Result<(), CollabRtcError> {
        if self.pending.len() >= STUN_MAX_PENDING_QUERIES {
            return Err(CollabRtcError::CapacityExceeded);
        }
        self.pending.insert(tx_id, reply);
        Ok(())
    }

    /// Removes an expired or cancelled STUN transaction ID.
    pub fn remove(&mut self, tx_id: &StunTxId) {
        self.pending.remove(tx_id);
    }

    /// Attempts to consume an incoming UDP packet as a response to one of our STUN queries.
    ///
    /// Returns `Some(mapped_opt)` when the datagram matched one of our outstanding transaction IDs
    /// and was consumed by the STUN client (`Some(addr)` on valid `XOR-MAPPED-ADDRESS` /
    /// `MAPPED-ADDRESS`, `None` on error/missing attribute); returns `None` when the packet belongs
    /// to WebRTC peers (ICE STUN, DTLS, or RTP/RTCP).
    pub fn try_handle_packet(&mut self, buf: &[u8]) -> Option<Option<SocketAddr>> {
        let header = parse_stun_header(buf)?;
        if !matches!(
            header.msg_type,
            STUN_TYPE_BINDING_SUCCESS | STUN_TYPE_BINDING_ERROR
        ) {
            return None;
        }
        let reply = self.pending.remove(&header.tx_id)?;
        let mapped = parse_binding_response(buf, header.tx_id).ok().flatten();
        let _ = reply.send(mapped);
        Some(mapped)
    }
}

/// Outcome of inspecting an incoming UDP packet against [`StunDiscovery`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StunPacketOutcome {
    /// Datagram did not match an active STUN client transaction (belongs to WebRTC peers).
    NotOurs,
    /// Datagram matched an active STUN client transaction and was consumed.
    Consumed {
        new_srflx: Option<(SocketAddr, SocketAddr)>,
        just_finished: bool,
    },
}

/// Shared asynchronous STUN `srflx` discovery state machine used by both Host and Guest actors.
#[derive(Debug)]
pub(crate) struct StunDiscovery {
    active: bool,
    targets: Vec<SocketAddr>,
    attempts_sent: usize,
    next_attempt_at: Option<Instant>,
    pending: PendingStunQueries,
    discovered: Vec<(SocketAddr, SocketAddr)>,
    resolved_families: HashSet<bool>,
}

impl StunDiscovery {
    #[must_use]
    pub fn new(enabled: bool) -> Self {
        Self {
            active: enabled,
            targets: Vec::new(),
            attempts_sent: 0,
            next_attempt_at: None,
            pending: PendingStunQueries::new(),
            discovered: Vec::new(),
            resolved_families: HashSet::new(),
        }
    }

    #[must_use]
    pub const fn is_done(&self) -> bool {
        !self.active
    }

    #[must_use]
    pub const fn next_deadline(&self) -> Option<Instant> {
        if self.active {
            self.next_attempt_at
        } else {
            None
        }
    }

    #[must_use]
    pub fn discovered(&self) -> &[(SocketAddr, SocketAddr)] {
        &self.discovered
    }

    pub fn set_targets(&mut self, targets: Vec<SocketAddr>, now: Instant) {
        if !self.active {
            return;
        }
        if targets.is_empty() {
            self.active = false;
            self.next_attempt_at = None;
            return;
        }
        self.targets = targets;
        self.next_attempt_at = Some(now);
    }

    /// Sends periodic STUN Binding Requests when due; returns `true` when discovery finishes.
    pub async fn drive_probes(&mut self, socket: &DualStackUdpSocket, now: Instant) -> bool {
        if !self.active || self.targets.is_empty() {
            return false;
        }
        let Some(next_at) = self.next_attempt_at else {
            return false;
        };
        if now < next_at {
            return false;
        }
        if self.attempts_sent >= STUN_DISCOVERY_ATTEMPTS {
            self.active = false;
            self.next_attempt_at = None;
            return true;
        }

        self.attempts_sent += 1;
        for &target in &self.targets {
            if self.resolved_families.contains(&target.is_ipv4()) {
                continue;
            }
            let Ok(tx_id) = generate_tx_id() else {
                continue;
            };
            let (tx, _rx) = tokio::sync::oneshot::channel();
            if self.pending.insert(tx_id, tx).is_err() {
                continue;
            }
            let req = build_binding_request(tx_id);
            if let Err(err) = socket.send_to(&req, target).await {
                tracing::debug!(%target, ?err, "failed sending STUN Binding Request");
                self.pending.remove(&tx_id);
            }
        }
        self.next_attempt_at = Some(now + Duration::from_millis(STUN_ATTEMPT_TIMEOUT_MS));
        false
    }

    /// Inspects an incoming UDP datagram; consumes STUN responses belonging to our transactions.
    pub fn try_handle_packet(
        &mut self,
        buf: &[u8],
        socket: &DualStackUdpSocket,
        host_addrs: &[SocketAddr],
    ) -> StunPacketOutcome {
        let Some(mapped_opt) = self.pending.try_handle_packet(buf) else {
            return StunPacketOutcome::NotOurs;
        };
        let Some(mapped) = mapped_opt else {
            return StunPacketOutcome::Consumed {
                new_srflx: None,
                just_finished: false,
            };
        };
        let Some(base) = socket.base_addr_for_srflx(mapped, host_addrs) else {
            return StunPacketOutcome::Consumed {
                new_srflx: None,
                just_finished: false,
            };
        };

        self.resolved_families.insert(mapped.is_ipv4());
        let new_srflx = if mapped == base {
            None
        } else {
            let pair = (mapped, base);
            if self.discovered.contains(&pair) {
                None
            } else {
                self.discovered.push(pair);
                Some(pair)
            }
        };

        let expected_families = usize::from(socket.is_dual_stack()) + 1;
        let just_finished = if self.active && self.resolved_families.len() >= expected_families {
            self.active = false;
            self.next_attempt_at = None;
            true
        } else {
            false
        };

        StunPacketOutcome::Consumed {
            new_srflx,
            just_finished,
        }
    }
}

/// Resolves configured `stun:` server URIs off the actor critical path.
pub(crate) fn spawn_stun_resolver_into<T, F>(
    servers: Vec<String>,
    cmd_tx: tokio::sync::mpsc::Sender<T>,
    map_fn: F,
) where
    T: Send + 'static,
    F: FnOnce(Vec<SocketAddr>) -> T + Send + 'static,
{
    tokio::spawn(async move {
        let mut resolved = Vec::new();
        for raw in servers {
            let Ok(host_port) = parse_stun_server_host_port(&raw) else {
                continue;
            };
            if let Ok(addrs) = tokio::net::lookup_host(host_port).await {
                for addr in addrs {
                    if !resolved.contains(&addr) {
                        resolved.push(addr);
                    }
                }
            }
        }
        let _ = cmd_tx.send(map_fn(resolved)).await;
    });
}

struct StunAttrIter<'a> {
    rest: &'a [u8],
}

impl<'a> StunAttrIter<'a> {
    const fn new(attrs: &'a [u8]) -> Self {
        Self { rest: attrs }
    }
}

impl<'a> Iterator for StunAttrIter<'a> {
    type Item = (u16, &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        if self.rest.len() < STUN_ATTR_HEADER_LEN {
            return None;
        }
        let attr_type = u16::from_be_bytes([self.rest[0], self.rest[1]]);
        let attr_len = usize::from(u16::from_be_bytes([self.rest[2], self.rest[3]]));
        let value_start = STUN_ATTR_HEADER_LEN;
        let value_end = value_start.checked_add(attr_len)?;
        if value_end > self.rest.len() {
            self.rest = &[];
            return None;
        }
        let val = &self.rest[value_start..value_end];
        let padded_len = attr_len.next_multiple_of(4);
        let next_start = value_start.saturating_add(padded_len).min(self.rest.len());
        self.rest = &self.rest[next_start..];
        Some((attr_type, val))
    }
}

fn decode_xor_mapped_address(val: &[u8], tx_id: &StunTxId) -> Option<SocketAddr> {
    let family = *val.get(1)?;
    let x_port = u16::from_be_bytes([*val.get(2)?, *val.get(3)?]);
    let port = x_port ^ STUN_MAGIC_COOKIE_U16_HI;
    match family {
        STUN_FAMILY_IPV4 if val.len() >= STUN_IPV4_ADDR_ATTR_LEN => {
            let mut ip_bytes = [0u8; 4];
            for (dst, (raw, cookie)) in ip_bytes
                .iter_mut()
                .zip(val[4..8].iter().zip(STUN_MAGIC_COOKIE.iter()))
            {
                *dst = raw ^ cookie;
            }
            Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::from(ip_bytes)), port))
        }
        STUN_FAMILY_IPV6 if val.len() >= STUN_IPV6_ADDR_ATTR_LEN => {
            let mut ip_bytes = [0u8; 16];
            for (idx, dst) in ip_bytes.iter_mut().enumerate() {
                let mask = if idx < 4 {
                    STUN_MAGIC_COOKIE[idx]
                } else {
                    tx_id[idx - 4]
                };
                *dst = val[4 + idx] ^ mask;
            }
            Some(SocketAddr::new(IpAddr::V6(Ipv6Addr::from(ip_bytes)), port))
        }
        _ => None,
    }
}

fn decode_mapped_address(val: &[u8]) -> Option<SocketAddr> {
    let family = *val.get(1)?;
    let port = u16::from_be_bytes([*val.get(2)?, *val.get(3)?]);
    match family {
        STUN_FAMILY_IPV4 if val.len() >= STUN_IPV4_ADDR_ATTR_LEN => {
            let ip = Ipv4Addr::new(val[4], val[5], val[6], val[7]);
            Some(SocketAddr::new(IpAddr::V4(ip), port))
        }
        STUN_FAMILY_IPV6 if val.len() >= STUN_IPV6_ADDR_ATTR_LEN => {
            let mut ip_bytes = [0u8; 16];
            ip_bytes.copy_from_slice(&val[4..20]);
            Some(SocketAddr::new(IpAddr::V6(Ipv6Addr::from(ip_bytes)), port))
        }
        _ => None,
    }
}
