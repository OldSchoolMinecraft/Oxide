//! One UDP port for IPv4 and IPv6 alike.
//!
//! Linux and macOS give both through one IPv6 socket; Windows needs a socket for each. Which it
//! is gets tried out, since the standard library has no say in it.

use crate::secret::random;
use anyhow::{Context, Result, bail};
use std::{
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket},
    sync::Arc,
    time::Duration,
};

pub(crate) struct Sockets {
    /// The one for IPv4, which may carry IPv6 as well.
    v4: Option<Arc<UdpSocket>>,
    v6: Option<Arc<UdpSocket>>,
    port: u16,
}

impl Sockets {
    /// `port` 0 takes any that is free.
    pub fn bind(port: u16) -> Result<Self> {
        for _ in 0..16 {
            let Ok(v6) = UdpSocket::bind((Ipv6Addr::UNSPECIFIED, port)) else {
                // No IPv6 here, or the port is taken, which the next line finds out.
                let v4 = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port))
                    .with_context(|| format!("UDP port {port} is in use"))?;
                let port = v4.local_addr()?.port();
                return Ok(Self {
                    v4: Some(Arc::new(v4)),
                    v6: None,
                    port,
                });
            };
            let got = v6.local_addr()?.port();
            let v6 = Arc::new(v6);
            if let Ok(v4) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, got)) {
                return Ok(Self {
                    v4: Some(Arc::new(v4)),
                    v6: Some(v6),
                    port: got,
                });
            }
            if carries_v4(&v6, got) {
                return Ok(Self {
                    v4: None,
                    v6: Some(v6),
                    port: got,
                });
            }
            if port != 0 {
                break;
            }
        }
        bail!("UDP port {port} is in use")
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn has_v6(&self) -> bool {
        self.v6.is_some()
    }

    /// Every socket there is to read from.
    pub fn all(&self) -> impl Iterator<Item = &Arc<UdpSocket>> {
        self.v4.iter().chain(&self.v6)
    }

    /// A packet that cannot be sent is a packet lost, as UDP packets are.
    pub fn send(&self, packet: &[u8], to: SocketAddr) {
        let _ = match (to.ip(), &self.v4, &self.v6) {
            (IpAddr::V4(_), Some(v4), _) => v4.send_to(packet, to),
            (IpAddr::V4(ip), None, Some(v6)) => v6.send_to(
                packet,
                SocketAddr::new(ip.to_ipv6_mapped().into(), to.port()),
            ),
            (IpAddr::V6(_), _, Some(v6)) => v6.send_to(packet, to),
            _ => return,
        };
    }

    /// Wakes whoever waits for a packet, by sending one.
    pub fn poke(&self) {
        if self.v4.is_some() {
            self.send(&[], (Ipv4Addr::LOCALHOST, self.port).into());
        }
        if self.v6.is_some() {
            self.send(&[], (Ipv6Addr::LOCALHOST, self.port).into());
        }
    }
}

/// An IPv4 address read from an IPv6 socket, as the IPv4 address it is.
pub(crate) fn plain(address: SocketAddr) -> SocketAddr {
    SocketAddr::new(address.ip().to_canonical(), address.port())
}

/// Whether anybody could be at `address`. Peers and relays may claim anything.
pub(crate) fn possible(address: SocketAddr) -> bool {
    let ip = match address.ip().to_canonical() {
        IpAddr::V4(ip) => !(ip.is_unspecified() || ip.is_multicast() || ip.is_broadcast()),
        // A link-local address means nothing without the interface it is on.
        IpAddr::V6(ip) => !(ip.is_unspecified() || ip.is_multicast() || ip.is_unicast_link_local()),
    };
    ip && address.port() != 0
}

/// Whether an error of `recv_from` says nothing about the socket: that no packet came in time,
/// or, on Windows, something about a single packet. There a packet that is too large is an error,
/// and so is one of ours that found nobody at its address. Strangers can cause as many of these
/// as they like, so they must not slow the reading down.
pub(crate) fn passing(error: &io::Error) -> bool {
    const WSAEMSGSIZE: i32 = 10040;
    const WSAENETRESET: i32 = 10052;
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock
            | io::ErrorKind::TimedOut
            | io::ErrorKind::Interrupted
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionRefused
    ) || cfg!(windows) && matches!(error.raw_os_error(), Some(WSAEMSGSIZE | WSAENETRESET))
}

/// One socket for both, if the system has that, and for IPv4 otherwise. Also whether it is an
/// IPv6 one, which wants IPv4 addresses mapped.
pub(crate) fn bind_both(port: u16) -> (io::Result<UdpSocket>, bool) {
    if let Ok(socket) = UdpSocket::bind((Ipv6Addr::UNSPECIFIED, port))
        && let Ok(address) = socket.local_addr()
        && carries_v4(&socket, address.port())
    {
        return (Ok(socket), true);
    }
    (UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port)), false)
}

/// Whether an IPv6 socket carries IPv4 too: it does if it hears from itself there.
fn carries_v4(socket: &UdpSocket, port: u16) -> bool {
    let word = random::<16>();
    let itself = SocketAddr::new(Ipv4Addr::LOCALHOST.to_ipv6_mapped().into(), port);
    if socket
        .set_read_timeout(Some(Duration::from_millis(250)))
        .is_err()
        || socket.send_to(&word, itself).is_err()
    {
        return false;
    }
    let mut buffer = [0; 64];
    // Others may already send here, but not many this early.
    (0..32).any(
        |_| matches!(socket.recv_from(&mut buffer), Ok((length, _)) if buffer[..length] == word),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_about_one_packet_are_no_trouble() {
        for kind in [
            io::ErrorKind::WouldBlock,
            io::ErrorKind::TimedOut,
            io::ErrorKind::ConnectionReset,
        ] {
            assert!(passing(&kind.into()));
        }
        assert!(!passing(&io::ErrorKind::NotConnected.into()));
        // WSAECONNRESET and WSAEMSGSIZE.
        #[cfg(windows)]
        for code in [10054, 10040] {
            assert!(passing(&io::Error::from_raw_os_error(code)));
        }
    }
}
