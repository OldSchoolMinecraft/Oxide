//! Peer-to-peer connections for Oxide: a player opens their world to friends without a server.
//!
//! The host makes an [`Invite`]; whoever holds it can [`connect`]. Each connection is QUIC with
//! TLS 1.3, in which both sides prove an ed25519 key, so nobody between them reads or changes
//! anything. It carries [`Stream`]s and small unreliable datagrams.
//!
//! The packets go straight between the two when both allow it and their routers let them, and
//! through a [`relay`] otherwise. Without a relay, a meeting server can tell the two of each other
//! so that both open their routers at once; it never sees their packets. The path is chosen beneath QUIC and may change at any time
//! without the connection noticing. Two players of whom one does not allow a direct connection
//! never learn each other's address.
//!
//! Nothing here prints or logs, least of all an address or an invite.

mod driver;
mod endpoint;
mod gate;
mod guest_side;
mod host_side;
mod identity;
mod invite;
pub mod nat;
mod peer;
pub mod relay;
mod relay_link;
mod secret;
mod sockets;
mod stream;
#[cfg(test)]
mod tests;
mod tls;
mod wire;

pub use endpoint::{Host, HostStatus, Options, RelayState, Stage, connect};
pub use identity::{Identity, PublicKey};
pub use invite::Invite;
pub use peer::{PathKind, Peer};
pub use stream::Stream;

use std::sync::{Mutex, MutexGuard, PoisonError};

/// Locks, also after another thread panicked with the lock held: what is guarded here is always
/// left whole, and one panic must not become many.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
