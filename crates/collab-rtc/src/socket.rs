//! Dual-stack UDP socket binding, address normalization, and primary interface discovery.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6};

use socket2::{Domain, Protocol, Socket, Type};
use tokio::net::UdpSocket;

use crate::constants::{
    BIND_DUAL_STACK_ADDR, BIND_IPV4_FALLBACK_ADDR, LAN_PROBE_TARGET_V4, LAN_PROBE_TARGET_V6,
};
use crate::error::CollabRtcError;

/// Single ephemeral UDP socket preferring dual-stack IPv4+IPv6 with graceful IPv4 fallback.
#[derive(Debug)]
pub struct DualStackUdpSocket {
    inner: UdpSocket,
    dual_stack: bool,
    local_port: u16,
}

impl DualStackUdpSocket {
    /// Binds an ephemeral UDP socket on `[::]:0` with `IPV6_V6ONLY = false` when supported,
    /// gracefully falling back to `0.0.0.0:0` on IPv4-only environments.
    ///
    /// # Errors
    ///
    /// Returns [`CollabRtcError::Io`] if both dual-stack IPv6 and IPv4 fallback binds fail.
    pub async fn bind_ephemeral() -> Result<Self, CollabRtcError> {
        if let Ok(sock) = try_bind_dual_stack_v6() {
            let port = sock.local_addr()?.port();
            return Ok(Self {
                inner: sock,
                dual_stack: true,
                local_port: port,
            });
        }

        let inner = UdpSocket::bind(BIND_IPV4_FALLBACK_ADDR).await?;
        let port = inner.local_addr()?.port();
        Ok(Self {
            inner,
            dual_stack: false,
            local_port: port,
        })
    }

    /// Returns `true` if the underlying socket is bound dual-stack (`[::]:port` accepting IPv4+IPv6).
    #[must_use]
    pub const fn is_dual_stack(&self) -> bool {
        self.dual_stack
    }

    /// Returns the ephemeral UDP port bound by this socket.
    #[must_use]
    pub const fn local_port(&self) -> u16 {
        self.local_port
    }

    /// Returns the underlying local socket address reported by the OS.
    ///
    /// # Errors
    ///
    /// Returns [`CollabRtcError::Io`] if querying `local_addr` fails.
    pub fn local_addr(&self) -> Result<SocketAddr, CollabRtcError> {
        Ok(self.inner.local_addr()?)
    }

    /// Discovers local host candidate socket addresses for this bound port.
    ///
    /// Probes outbound LAN interfaces without transmitting any packets, and includes loopback
    /// addresses when `include_loopback` is `true` (or as fallback when no LAN interface exists).
    #[must_use]
    pub fn local_host_addrs(&self, include_loopback: bool) -> Vec<SocketAddr> {
        let mut addrs = Vec::new();

        if let Some(v4) = probe_lan_ip(false) {
            push_unique(&mut addrs, SocketAddr::new(v4, self.local_port));
        }
        if self.dual_stack
            && let Some(v6) = probe_lan_ip(true)
        {
            push_unique(&mut addrs, SocketAddr::new(v6, self.local_port));
        }

        if include_loopback || addrs.is_empty() {
            push_unique(
                &mut addrs,
                SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), self.local_port),
            );
            if self.dual_stack && include_loopback {
                push_unique(
                    &mut addrs,
                    SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), self.local_port),
                );
            }
        }

        addrs
    }

    /// Receives a single UDP datagram and canonicalizes IPv4-mapped IPv6 source addresses
    /// (`::ffff:a.b.c.d`) back into [`SocketAddr::V4`].
    ///
    /// # Errors
    ///
    /// Returns [`CollabRtcError::Io`] on socket receive failure.
    pub async fn recv_from(&self, buf: &mut [u8]) -> Result<(usize, SocketAddr), CollabRtcError> {
        let (len, raw_src) = self.inner.recv_from(buf).await?;
        Ok((len, canonicalize_addr(raw_src)))
    }

    /// Sends a UDP datagram to `target`, mapping [`SocketAddr::V4`] to IPv4-mapped IPv6 when
    /// sending on a dual-stack `[::]` socket.
    ///
    /// # Errors
    ///
    /// Returns [`CollabRtcError::Io`] if the socket cannot transmit to `target`.
    pub async fn send_to(&self, buf: &[u8], target: SocketAddr) -> Result<usize, CollabRtcError> {
        let mapped = self.map_outbound_addr(target)?;
        Ok(self.inner.send_to(buf, mapped).await?)
    }

    /// Selects the local candidate address matching `src`'s IP family and loopback scope so
    /// `str0m`'s ICE agent recognizes incoming STUN checks against a valid local host candidate.
    #[must_use]
    pub fn destination_for_source(
        &self,
        src: SocketAddr,
        host_addrs: &[SocketAddr],
    ) -> Option<SocketAddr> {
        let want_v4 = src.is_ipv4();
        let want_loopback = src.ip().is_loopback();

        host_addrs
            .iter()
            .copied()
            .find(|a| a.is_ipv4() == want_v4 && a.ip().is_loopback() == want_loopback)
            .or_else(|| host_addrs.iter().copied().find(|a| a.is_ipv4() == want_v4))
    }

    /// Picks the best local base host candidate matching `mapped`'s IP family for `Candidate::server_reflexive`.
    #[must_use]
    pub fn base_addr_for_srflx(
        &self,
        mapped: SocketAddr,
        host_addrs: &[SocketAddr],
    ) -> Option<SocketAddr> {
        let want_v4 = mapped.is_ipv4();
        host_addrs
            .iter()
            .copied()
            .find(|a| a.is_ipv4() == want_v4 && !a.ip().is_loopback())
            .or_else(|| host_addrs.iter().copied().find(|a| a.is_ipv4() == want_v4))
    }

    fn map_outbound_addr(&self, target: SocketAddr) -> io::Result<SocketAddr> {
        let canonical = canonicalize_addr(target);
        if self.dual_stack {
            match canonical {
                SocketAddr::V4(v4) => Ok(SocketAddr::V6(SocketAddrV6::new(
                    v4.ip().to_ipv6_mapped(),
                    v4.port(),
                    0,
                    0,
                ))),
                SocketAddr::V6(_) => Ok(canonical),
            }
        } else {
            match canonical {
                SocketAddr::V4(_) => Ok(canonical),
                SocketAddr::V6(_) => Err(io::Error::new(
                    io::ErrorKind::AddrNotAvailable,
                    "cannot send IPv6 packet on IPv4-only fallback socket",
                )),
            }
        }
    }
}

/// Converts IPv4-mapped IPv6 addresses (`::ffff:a.b.c.d`) into canonical [`SocketAddr::V4`].
#[must_use]
pub fn canonicalize_addr(addr: SocketAddr) -> SocketAddr {
    SocketAddr::new(addr.ip().to_canonical(), addr.port())
}

fn try_bind_dual_stack_v6() -> io::Result<UdpSocket> {
    let sock = Socket::new(Domain::IPV6, Type::DGRAM, Some(Protocol::UDP))?;
    sock.set_only_v6(false)?;
    sock.set_nonblocking(true)?;
    let bind_addr: SocketAddr = BIND_DUAL_STACK_ADDR
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid dual-stack bind addr"))?;
    sock.bind(&bind_addr.into())?;
    let std_sock: std::net::UdpSocket = sock.into();
    UdpSocket::from_std(std_sock)
}

fn probe_lan_ip(ipv6: bool) -> Option<IpAddr> {
    let (bind_addr, probe_target) = if ipv6 {
        (BIND_DUAL_STACK_ADDR, LAN_PROBE_TARGET_V6)
    } else {
        (BIND_IPV4_FALLBACK_ADDR, LAN_PROBE_TARGET_V4)
    };
    let sock = std::net::UdpSocket::bind(bind_addr).ok()?;
    sock.connect(probe_target).ok()?;
    let ip = sock.local_addr().ok()?.ip().to_canonical();
    if ip.is_unspecified() || ip.is_loopback() {
        return None;
    }
    if ipv6 {
        // Avoid link-local fe80:: without zone-id in ICE SDP candidates.
        if let IpAddr::V6(v6) = ip
            && v6.is_unicast_link_local()
        {
            return None;
        }
    }
    Some(ip)
}

fn push_unique(addrs: &mut Vec<SocketAddr>, addr: SocketAddr) {
    if !addrs.contains(&addr) {
        addrs.push(addr);
    }
}
