//! Shared `str0m` single-mutation helpers, `DataChannel` configs, and mDNS `.local` candidate filters.

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use str0m::change::{SdpOffer, SdpPendingOffer};
use str0m::channel::{ChannelConfig, ChannelId, Reliability};
use str0m::net::Transmit;
use str0m::{Candidate, Event, Output, Rtc, RtcConfig};

use crate::constants::{
    CANDIDATE_HOST_TOKEN_INDEX, ICE_TRANSPORT_UDP, MAX_RTC_SLEEP_SECS, MDNS_LOCAL_SUFFIX,
    PRESENCE_CHANNEL_LABEL, RTC_SCTP_MAX_BUFFERED_AMOUNT, SDP_ATTR_PREFIX, SDP_ICE_UFRAG_PREFIX,
    SYNC_CHANNEL_LABEL,
};
use crate::error::CollabRtcError;

/// Outcomes collected while draining [`Rtc::poll_output`] to `Output::Timeout`.
#[derive(Debug)]
pub(crate) struct DrainedRtc {
    pub transmits: Vec<Transmit>,
    pub events: Vec<Event>,
    pub next_timeout: Instant,
}

/// Builds a full-ICE `RtcConfig` (never ICE-lite) sized for `RTC_BUFFERED_HIGH_WATER` backpressure,
/// com o provedor DTLS de prazo longo (ver [`crate::dtls_provider`]).
#[must_use]
pub(crate) fn build_rtc_config() -> RtcConfig {
    RtcConfig::new()
        .set_ice_lite(false)
        .set_sctp_max_buffered_amount(RTC_SCTP_MAX_BUFFERED_AMOUNT)
        .set_crypto_provider(crate::dtls_provider::crypto_provider())
}

/// Adds local host and server-reflexive candidates to `rtc`.
pub(crate) fn add_local_candidates(
    rtc: &mut Rtc,
    host_addrs: &[SocketAddr],
    srflx_addrs: &[(SocketAddr, SocketAddr)],
) -> Vec<Candidate> {
    let mut added = Vec::new();
    for &addr in host_addrs {
        if let Ok(cand) = Candidate::host(addr, ICE_TRANSPORT_UDP)
            && let Some(c) = rtc.add_local_candidate(cand)
        {
            added.push(c.clone());
        }
    }
    for &(srflx_addr, base_addr) in srflx_addrs {
        if let Ok(cand) = Candidate::server_reflexive(srflx_addr, base_addr, ICE_TRANSPORT_UDP)
            && let Some(c) = rtc.add_local_candidate(cand)
        {
            added.push(c.clone());
        }
    }
    added
}

/// Configures `"sync"` (reliable, ordered) and `"presence"` (unordered, `maxRetransmits: 0`)
/// `DataChannels` on `rtc` and builds the initial SDP offer.
pub(crate) fn create_initial_offer_with_channels(
    rtc: &mut Rtc,
) -> Option<(ChannelId, ChannelId, SdpOffer, SdpPendingOffer)> {
    let mut changes = rtc.sdp_api();
    let sync_cid = changes.add_channel_with_config(sync_channel_config());
    let presence_cid = changes.add_channel_with_config(presence_channel_config());
    let (offer, pending) = changes.apply()?;
    Some((sync_cid, presence_cid, offer, pending))
}

/// Canal `"sync"`: confiável e ordenado.
pub(crate) fn sync_channel_config() -> ChannelConfig {
    ChannelConfig {
        label: SYNC_CHANNEL_LABEL.to_string(),
        ordered: true,
        reliability: Reliability::Reliable,
        ..Default::default()
    }
}

/// Canal `"presence"`: sem ordem e sem retransmissão (`maxRetransmits: 0`).
pub(crate) fn presence_channel_config() -> ChannelConfig {
    ChannelConfig {
        label: PRESENCE_CHANNEL_LABEL.to_string(),
        ordered: false,
        reliability: Reliability::MaxRetransmits { retransmits: 0 },
        ..Default::default()
    }
}

/// Gera um certificado DTLS autoassinado pelo provedor do crate (guardado para recriar o `Rtc`
/// com o mesmo fingerprint nas retentativas da sala direta).
///
/// # Errors
///
/// [`CollabRtcError::InvalidConfig`] se o provedor não conseguir gerar o certificado.
pub(crate) fn generate_dtls_cert() -> Result<str0m::crypto::dtls::DtlsCert, CollabRtcError> {
    crate::dtls_provider::crypto_provider()
        .dtls_provider
        .generate_certificate()
        .ok_or(CollabRtcError::InvalidConfig(
            "could not generate a DTLS certificate",
        ))
}

/// Drains `rtc.poll_output()` until `Output::Timeout`, upholding `str0m`'s single-mutation invariant.
///
/// # Errors
///
/// Returns [`CollabRtcError::Rtc`] if `str0m` reports a fatal DTLS, ICE, or SCTP error.
pub(crate) fn drain_rtc_outputs(rtc: &mut Rtc) -> Result<DrainedRtc, CollabRtcError> {
    let mut transmits = Vec::new();
    let mut events = Vec::new();
    let next_timeout = loop {
        match rtc.poll_output()? {
            Output::Timeout(at) => break at,
            Output::Transmit(tx) => transmits.push(tx),
            Output::Event(ev) => events.push(ev),
        }
    };
    Ok(DrainedRtc {
        transmits,
        events,
        next_timeout,
    })
}

/// Drives a single incoming UDP datagram through `rtc` and drains all resulting outputs.
#[cfg(test)]
pub(crate) fn receive_udp_and_drain(
    rtc: &mut Rtc,
    now: Instant,
    src: SocketAddr,
    dst: SocketAddr,
    payload: &[u8],
) -> Result<DrainedRtc, CollabRtcError> {
    let recv = str0m::net::Receive::new(str0m::net::Protocol::Udp, src, dst, payload)?;
    rtc.handle_input(str0m::Input::Receive(now, recv))?;
    drain_rtc_outputs(rtc)
}

/// Returns `true` when `candidate` carries an mDNS obfuscated `.local` host address emitted by
/// web browsers (RFC 8828 / mDNS ICE).
#[must_use]
pub fn is_mdns_local_candidate(candidate: &str) -> bool {
    let normalized = candidate.trim();
    let normalized = normalized
        .strip_prefix(SDP_ATTR_PREFIX)
        .unwrap_or(normalized);
    let mut tokens = normalized.split_ascii_whitespace();
    let Some(host) = tokens.nth(CANDIDATE_HOST_TOKEN_INDEX) else {
        return false;
    };
    let bare = host.trim_end_matches('.');
    bare.len() >= MDNS_LOCAL_SUFFIX.len()
        && bare[bare.len() - MDNS_LOCAL_SUFFIX.len()..].eq_ignore_ascii_case(MDNS_LOCAL_SUFFIX)
}

/// Parses a remote ICE candidate string into [`str0m::Candidate`], discarding empty lines and
/// browser `.local` (mDNS) candidates cleanly (`Ok(None)`).
///
/// # Errors
///
/// Returns [`CollabRtcError::Ice`] if a non-`.local`, non-empty candidate string is malformed.
pub fn parse_remote_candidate(candidate: &str) -> Result<Option<Candidate>, CollabRtcError> {
    let trimmed = candidate.trim();
    if trimmed.is_empty() || is_mdns_local_candidate(trimmed) {
        return Ok(None);
    }
    let normalized = trimmed.strip_prefix(SDP_ATTR_PREFIX).unwrap_or(trimmed);
    let parsed = Candidate::from_sdp_string(normalized)?;
    Ok(Some(parsed))
}

/// Extracts the session/media `a=ice-ufrag:<ufrag>` value from an SDP offer or answer string.
#[must_use]
pub fn extract_sdp_ice_ufrag(sdp: &str) -> Option<&str> {
    for line in sdp.lines() {
        let trimmed = line.trim();
        if let Some(ufrag) = trimmed.strip_prefix(SDP_ICE_UFRAG_PREFIX)
            && !ufrag.is_empty()
        {
            return Some(ufrag);
        }
    }
    None
}

/// Converts a `str0m` timeout into a bounded Tokio sleep deadline, returning `None` for far-future
/// sentinel timeouts (`not_happening()`).
#[must_use]
pub(crate) fn clamp_tokio_deadline(now: Instant, target: Instant) -> Option<tokio::time::Instant> {
    let delta = target.saturating_duration_since(now);
    if delta > Duration::from_secs(MAX_RTC_SLEEP_SECS) {
        return None;
    }
    Some(tokio::time::Instant::from_std(now + delta))
}

/// Returns the earliest `Instant` among two optional deadlines.
#[must_use]
pub(crate) fn min_opt_instant(a: Option<Instant>, b: Option<Instant>) -> Option<Instant> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (Some(x), None) | (None, Some(x)) => Some(x),
        (None, None) => None,
    }
}

/// Sleeps until `deadline` when `Some`, or pends forever when `None`.
pub(crate) async fn sleep_until_opt(deadline: Option<tokio::time::Instant>) {
    match deadline {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}
