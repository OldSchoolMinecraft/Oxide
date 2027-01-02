//! The invite: one line of text by which a friend finds a host and shows they were asked.

use crate::{
    identity::PublicKey,
    secret::Secret,
    wire::{self, Reader},
};
use anyhow::{Context, Error, Result, bail};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::digest;
use std::{fmt, net::SocketAddr, str::FromStr};

const PREFIX: &str = "OXP1-";
/// Far above the longest invite there can be.
const MAX_TEXT: usize = 1024;
const CHECKSUM: usize = 4;
/// The host lets guests connect to it directly.
const FLAG_DIRECT: u8 = 1;
/// The host is at the meeting server too. Which one is not said: each game knows its own, so that
/// no invite can send a guest to another.
const FLAG_MEETS: u8 = 2;

/// Everything a guest needs to join a host. Its text form holds the secret, so whoever reads it
/// can join; `Debug` leaves the secret and the addresses out.
#[derive(Clone)]
pub struct Invite {
    /// The host's key. A connection to anybody else is refused.
    pub host: PublicKey,
    pub(crate) direct: bool,
    pub(crate) secret: Secret,
    /// The relay both meet at, `host:port`.
    pub(crate) relay: Option<String>,
    /// Where the host is, if there is no relay to say so.
    pub(crate) addresses: Vec<SocketAddr>,
    /// Whether the host can also be asked for at the meeting server; never with a relay.
    pub(crate) meets: bool,
}

impl Invite {
    /// Whether the guest meets the host through a relay rather than at its address.
    pub fn uses_relay(&self) -> bool {
        self.relay.is_some()
    }

    /// The relay they meet at, as `host:port`: whoever runs it sees the guest's address, and
    /// it may well be the host.
    pub fn relay(&self) -> Option<&str> {
        self.relay.as_deref()
    }

    /// Whether the host allows direct connections, in which the two see each other's address.
    pub fn allows_direct(&self) -> bool {
        self.direct
    }

    fn read(bytes: &[u8]) -> Option<Self> {
        let mut reader = Reader(bytes);
        let flags = reader.byte()?;
        let host = PublicKey(reader.array()?);
        let secret = Secret::new(reader.array()?);
        let length = usize::from(reader.byte()?);
        let relay = std::str::from_utf8(reader.take(length)?).ok()?;
        let relay = match relay {
            "" => None,
            relay => Some(relay_name(relay).ok().filter(|name| name == relay)?),
        };
        let addresses = reader.addresses()?;
        let meets = flags & FLAG_MEETS != 0;
        let whole = reader.0.is_empty()
            && relay.is_some() == addresses.is_empty()
            && !(meets && relay.is_some());
        (whole && flags & !(FLAG_DIRECT | FLAG_MEETS) == 0).then_some(Self {
            host,
            direct: flags & FLAG_DIRECT != 0,
            secret,
            relay,
            addresses,
            meets,
        })
    }
}

impl PartialEq for Invite {
    fn eq(&self, other: &Self) -> bool {
        self.host == other.host
            && self.direct == other.direct
            && self.secret.bytes() == other.secret.bytes()
            && self.relay == other.relay
            && self.addresses == other.addresses
            && self.meets == other.meets
    }
}

impl Eq for Invite {}

impl fmt::Debug for Invite {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Invite")
            .field("host", &self.host)
            .field("relay", &self.relay.is_some())
            .finish_non_exhaustive()
    }
}

impl fmt::Display for Invite {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let direct = if self.direct { FLAG_DIRECT } else { 0 };
        let meets = if self.meets { FLAG_MEETS } else { 0 };
        let mut bytes = vec![direct | meets];
        bytes.extend_from_slice(&self.host.0);
        bytes.extend_from_slice(&self.secret.bytes());
        let relay = self.relay.as_deref().unwrap_or_default();
        bytes.push(relay.len() as u8); // relay_name allows at most 255
        bytes.extend_from_slice(relay.as_bytes());
        wire::put_addresses(&mut bytes, &self.addresses);
        bytes.extend_from_slice(&checksum(&bytes));
        write!(formatter, "{PREFIX}{}", URL_SAFE_NO_PAD.encode(bytes))
    }
}

impl FromStr for Invite {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        if text.len() > 2 * MAX_TEXT {
            bail!("This is not an Oxide invite");
        }
        // Chat programs wrap long lines, so white space inside it goes too.
        let text: String = text.split_whitespace().collect();
        let Some(code) = text.strip_prefix(PREFIX) else {
            if text.starts_with("OXP") {
                bail!("This invite was made by a different version of Oxide");
            }
            bail!("This is not an Oxide invite");
        };
        const MISTYPED: &str = "The invite is incomplete or mistyped";
        if text.len() > MAX_TEXT {
            bail!(MISTYPED);
        }
        let bytes = URL_SAFE_NO_PAD.decode(code).ok().context(MISTYPED)?;
        let (bytes, sum) = bytes
            .len()
            .checked_sub(CHECKSUM)
            .and_then(|at| bytes.split_at_checked(at))
            .context(MISTYPED)?;
        if sum != checksum(bytes) {
            bail!(MISTYPED);
        }
        Self::read(bytes).context("This invite is damaged")
    }
}

/// Tells typing errors apart from an invite that no longer works. It protects nothing: the key
/// and the secret do that.
fn checksum(bytes: &[u8]) -> [u8; CHECKSUM] {
    let mut sum = [0; CHECKSUM];
    sum.copy_from_slice(&digest::digest(&digest::SHA256, bytes).as_ref()[..CHECKSUM]);
    sum
}

/// A relay's `host:port` as invites carry it; without a port it gets the usual one.
pub(crate) fn relay_name(text: &str) -> Result<String> {
    const WRONG: &str = "The relay must be given as host:port";
    let text = text.trim();
    let (host, port) = if let Some(rest) = text.strip_prefix('[') {
        let (host, rest) = rest.split_once(']').context(WRONG)?;
        if host.parse::<std::net::Ipv6Addr>().is_err() {
            bail!(WRONG);
        }
        let port = match rest {
            "" => None,
            rest => Some(rest.strip_prefix(':').context(WRONG)?),
        };
        (format!("[{host}]"), port)
    } else {
        let (host, port) = match text.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (text, None),
        };
        let fits = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-';
        if host.is_empty() || !host.bytes().all(fits) {
            bail!(WRONG);
        }
        (host.to_owned(), port)
    };
    let port = match port {
        None => crate::relay::DEFAULT_PORT,
        Some(port) => port.parse().ok().filter(|port| *port != 0).context(WRONG)?,
    };
    let name = format!("{host}:{port}");
    if name.len() > 255 {
        bail!(WRONG);
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secret::random;

    fn example() -> Invite {
        Invite {
            host: PublicKey([7; 32]),
            direct: true,
            secret: Secret::new([0xAB; 16]),
            relay: Some("relay.example.org:25571".into()),
            addresses: Vec::new(),
            meets: false,
        }
    }

    #[test]
    fn text_and_back() {
        let relayed = example();
        let direct = Invite {
            relay: None,
            addresses: vec![
                "192.0.2.1:7".parse().unwrap(),
                "[2001:db8::7]:8".parse().unwrap(),
            ],
            ..example()
        };
        let met = Invite {
            meets: true,
            ..direct.clone()
        };
        for invite in [relayed, direct, met] {
            let text = invite.to_string();
            assert_eq!(text.parse::<Invite>().unwrap(), invite);
            let (first, second) = text.split_at(60);
            assert_eq!(
                format!(" \n{first}\r\n {second}\n")
                    .parse::<Invite>()
                    .unwrap(),
                invite
            );
            let shown = format!("{invite:?}");
            assert!(!shown.contains("171") && !shown.contains("ab") && !shown.contains("192"));
        }
    }

    #[test]
    fn typing_errors_are_told_of() {
        let text = example().to_string();
        for at in PREFIX.len()..text.len() {
            let mut bytes = text.clone().into_bytes();
            bytes[at] = if bytes[at] == b'A' { b'B' } else { b'A' };
            assert!(String::from_utf8(bytes).unwrap().parse::<Invite>().is_err());
            assert!(text[..at].parse::<Invite>().is_err());
        }
        for text in [
            "",
            "OXP1-",
            "OXP2-AAAA",
            "hello",
            "OXP1-é",
            "OXP1-====",
            "é",
        ] {
            assert!(text.parse::<Invite>().is_err());
        }
        assert!("A".repeat(1 << 20).parse::<Invite>().is_err());
    }

    #[test]
    fn right_checksums_do_not_make_right_invites() {
        for _ in 0..100_000 {
            let random = random::<120>();
            let mut bytes = random[1..1 + usize::from(random[0]) % 110].to_vec();
            if bytes.len() > 50 {
                bytes[49] %= 40;
            }
            let _ = Invite::read(&bytes);
            bytes.extend_from_slice(&checksum(&bytes));
            let _ = format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(bytes)).parse::<Invite>();
        }
    }

    #[test]
    fn relay_names() {
        for (given, kept) in [
            ("relay.example.org", "relay.example.org:25571"),
            (" 192.0.2.1:7 ", "192.0.2.1:7"),
            ("[::1]:9", "[::1]:9"),
            ("[::1]", "[::1]:25571"),
        ] {
            assert_eq!(relay_name(given).unwrap(), kept);
        }
        for wrong in [
            "",
            ":7",
            "a:0",
            "a:b",
            "a b:7",
            "::1",
            "[::1",
            "[x]:7",
            "http://a/",
        ] {
            assert!(relay_name(wrong).is_err(), "{wrong}");
        }
    }
}
