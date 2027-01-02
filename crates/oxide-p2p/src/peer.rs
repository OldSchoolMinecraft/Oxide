//! One connection to another player, as the rest of the client sees it.

use crate::{
    driver::Waker,
    identity::PublicKey,
    lock,
    stream::{Pipe, Stream},
};
use anyhow::{Result, bail};
use std::{
    collections::VecDeque,
    fmt,
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

/// How many streams each side may have opened at once.
pub(crate) const MAX_STREAMS: usize = 32;
/// Datagrams waiting each way. They are for what is stale a moment later, so few.
const MAX_OUTGOING: usize = 64;
const MAX_INCOMING: usize = 256;
/// Bytes of a close reason.
const MAX_REASON: usize = 200;

/// How packets travel to a peer now. It may change at any time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathKind {
    /// Straight to the peer; each knows the other's address.
    Direct,
    /// Through the relay.
    Relay,
}

/// A stream between the caller and the driver.
pub(crate) struct Pipes {
    pub kind: u8,
    pub incoming: Arc<Pipe>,
    pub outgoing: Arc<Pipe>,
    /// Of those the other side opened; what we open is counted by the [`Stream`] itself.
    counted: Option<Counted>,
}

/// What the callers' side and the driver share about a connection.
pub(crate) struct Shared {
    key: PublicKey,
    waker: Arc<Waker>,
    state: Mutex<State>,
    streams_changed: Condvar,
    datagrams_changed: Condvar,
    relayed: AtomicBool,
    rtt_micros: AtomicU64,
    max_datagram: AtomicUsize,
    /// Streams this side opened that still exist.
    opened: Arc<AtomicUsize>,
    /// Streams the other side opened that the caller has yet to accept or to drop.
    theirs: Arc<AtomicUsize>,
}

#[derive(Default)]
struct State {
    /// Opened here, for the driver to open there.
    opening: Vec<Pipes>,
    /// Opened there, for the caller to accept.
    incoming: VecDeque<Pipes>,
    datagrams_out: VecDeque<Vec<u8>>,
    datagrams_in: VecDeque<Vec<u8>>,
    closed: Option<String>,
    /// The reason above is ours, and the other side is still to be told.
    tell: bool,
}

impl Shared {
    pub fn new(key: PublicKey, waker: Arc<Waker>) -> Arc<Self> {
        Arc::new(Self {
            key,
            waker,
            state: Mutex::default(),
            streams_changed: Condvar::new(),
            datagrams_changed: Condvar::new(),
            relayed: AtomicBool::new(false),
            rtt_micros: AtomicU64::new(0),
            max_datagram: AtomicUsize::new(0),
            opened: Arc::default(),
            theirs: Arc::default(),
        })
    }

    pub fn key(&self) -> PublicKey {
        self.key
    }

    pub fn closed(&self) -> Option<String> {
        lock(&self.state).closed.clone()
    }

    /// Ends the connection; the first reason given is the one that counts. `tell` if the other
    /// side does not know yet.
    pub fn close(&self, reason: &str, tell: bool) {
        {
            let mut state = lock(&self.state);
            if state.closed.is_some() {
                return;
            }
            state.closed = Some(clean_reason(reason));
            state.tell = tell;
            // Nobody will take these any more.
            state.incoming.clear();
            state.datagrams_out.clear();
        }
        self.streams_changed.notify_all();
        self.datagrams_changed.notify_all();
        self.waker.wake();
    }

    // For the driver.

    /// The reason to tell the other side, if this side ended the connection.
    pub fn to_tell(&self) -> Option<String> {
        let state = lock(&self.state);
        state.tell.then(|| state.closed.clone()).flatten()
    }

    pub fn take_opening(&self) -> Vec<Pipes> {
        std::mem::take(&mut lock(&self.state).opening)
    }

    pub fn put_back_opening(&self, pipes: Vec<Pipes>) {
        let mut state = lock(&self.state);
        let later = std::mem::replace(&mut state.opening, pipes);
        state.opening.extend(later);
    }

    /// Whether another stream may be handed over. QUIC's own limit counts only streams that are
    /// not over, and one can be over before the caller has seen it.
    pub fn takes_streams(&self) -> bool {
        self.theirs.load(Ordering::Relaxed) < MAX_STREAMS
    }

    /// Hands the caller a stream.
    pub fn opened_there(&self, kind: u8, incoming: Arc<Pipe>, outgoing: Arc<Pipe>) {
        let pipes = Pipes {
            kind,
            incoming,
            outgoing,
            counted: Some(Counted::new(&self.theirs)),
        };
        let mut state = lock(&self.state);
        if state.closed.is_none() {
            state.incoming.push_back(pipes);
            drop(state);
            self.streams_changed.notify_all();
        }
    }

    pub fn take_datagrams(&self) -> VecDeque<Vec<u8>> {
        std::mem::take(&mut lock(&self.state).datagrams_out)
    }

    pub fn put_datagram(&self, datagram: Vec<u8>) {
        let mut state = lock(&self.state);
        if state.closed.is_some() {
            return;
        }
        if state.datagrams_in.len() >= MAX_INCOMING {
            state.datagrams_in.pop_front();
        }
        state.datagrams_in.push_back(datagram);
        drop(state);
        self.datagrams_changed.notify_one();
    }

    pub fn note(&self, relayed: bool, rtt: Duration, max_datagram: usize) {
        self.relayed.store(relayed, Ordering::Relaxed);
        let micros = u64::try_from(rtt.as_micros()).unwrap_or(u64::MAX);
        self.rtt_micros.store(micros, Ordering::Relaxed);
        self.max_datagram.store(max_datagram, Ordering::Relaxed);
    }
}

/// One of the streams that are counted, until it is dropped.
pub(crate) struct Counted(Arc<AtomicUsize>);

impl Counted {
    fn new(count: &Arc<AtomicUsize>) -> Self {
        count.fetch_add(1, Ordering::Relaxed);
        Self(count.clone())
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// What keeps a connection open: once every [`Peer`] and [`Stream`] of it is dropped, it closes.
pub(crate) struct Handle {
    shared: Arc<Shared>,
    /// A guest's connection has a driver of its own, which is waited for when it closes.
    _endpoint: Option<crate::endpoint::Running>,
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.shared.close("The other player left", true);
    }
}

/// A connection to another player, whose key it proved. Clones are the same connection.
///
/// It closes when the last clone and the last of its streams is dropped.
#[derive(Clone)]
pub struct Peer(Arc<Handle>);

impl Peer {
    pub(crate) fn new(shared: Arc<Shared>, endpoint: Option<crate::endpoint::Running>) -> Self {
        Self(Arc::new(Handle {
            shared,
            _endpoint: endpoint,
        }))
    }

    fn shared(&self) -> &Shared {
        &self.0.shared
    }

    /// Who it is.
    pub fn key(&self) -> PublicKey {
        self.shared().key
    }

    /// Opens a stream; `kind` tells the other side what it is for. When the connection is busy,
    /// streams of a lower kind go first. Returns at once and may be written to at once.
    pub fn open(&self, kind: u8) -> Result<Stream> {
        let shared = self.shared();
        if shared.opened.fetch_add(1, Ordering::Relaxed) >= MAX_STREAMS {
            shared.opened.fetch_sub(1, Ordering::Relaxed);
            bail!("too many streams to one player");
        }
        let counted = Counted(shared.opened.clone());
        let incoming = Pipe::new(Some(shared.waker.clone()));
        let outgoing = Pipe::new(Some(shared.waker.clone()));
        {
            let mut state = lock(&shared.state);
            if let Some(reason) = &state.closed {
                bail!("{reason}");
            }
            state.opening.push(Pipes {
                kind,
                incoming: incoming.clone(),
                outgoing: outgoing.clone(),
                counted: None,
            });
        }
        shared.waker.wake();
        let peer = Some((self.0.clone(), Some(counted)));
        Ok(Stream::new(incoming, outgoing, peer))
    }

    /// The next stream the other side opened, and its kind. `None` after `wait`, or when the
    /// connection is closed.
    pub fn accept_stream(&self, wait: Duration) -> Option<(u8, Stream)> {
        let shared = self.shared();
        let pipes = take(&shared.state, &shared.streams_changed, wait, |state| {
            state.incoming.pop_front()
        })?;
        let peer = Some((self.0.clone(), pipes.counted));
        Some((
            pipes.kind,
            Stream::new(pipes.incoming, pipes.outgoing, peer),
        ))
    }

    /// Sends a datagram, which may get lost or arrive out of order. Never waits: when too many
    /// wait already, the oldest makes room. False if it is too large or the connection closed.
    pub fn send_datagram(&self, datagram: Vec<u8>) -> bool {
        let shared = self.shared();
        if datagram.len() > self.max_datagram() {
            return false;
        }
        {
            let mut state = lock(&shared.state);
            if state.closed.is_some() {
                return false;
            }
            if state.datagrams_out.len() >= MAX_OUTGOING {
                state.datagrams_out.pop_front();
            }
            state.datagrams_out.push_back(datagram);
        }
        shared.waker.wake();
        true
    }

    /// The next datagram; `None` after `wait`, or when the connection is closed.
    pub fn recv_datagram(&self, wait: Duration) -> Option<Vec<u8>> {
        let shared = self.shared();
        take(&shared.state, &shared.datagrams_changed, wait, |state| {
            state.datagrams_in.pop_front()
        })
    }

    /// The largest datagram that can be sent: over 1100 bytes.
    pub fn max_datagram(&self) -> usize {
        self.shared().max_datagram.load(Ordering::Relaxed)
    }

    pub fn path(&self) -> PathKind {
        if self.shared().relayed.load(Ordering::Relaxed) {
            PathKind::Relay
        } else {
            PathKind::Direct
        }
    }

    /// How long there and back takes, on the average.
    pub fn rtt(&self) -> Duration {
        Duration::from_micros(self.shared().rtt_micros.load(Ordering::Relaxed))
    }

    /// Closes the connection and tells the other side why. What was written before still gets a
    /// second to be delivered, in the background, or 150 ms if the
    /// [`Host`](crate::Host) or the last of a guest's handles is dropped.
    pub fn close(&self, reason: &str) {
        self.shared().close(reason, true);
    }

    /// Streams of the other side that nobody has accepted yet.
    #[cfg(test)]
    pub(crate) fn waiting_streams(&self) -> usize {
        lock(&self.shared().state).incoming.len()
    }

    /// Why the connection ended, if it has: what either side said, or that it was lost.
    pub fn closed(&self) -> Option<String> {
        self.shared().closed()
    }
}

impl fmt::Debug for Peer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Peer({})", self.key())
    }
}

/// Waits until `find` finds something, the connection is closed, or `wait` is over.
fn take<T>(
    state: &Mutex<State>,
    changed: &Condvar,
    wait: Duration,
    mut find: impl FnMut(&mut State) -> Option<T>,
) -> Option<T> {
    let deadline = Instant::now().checked_add(wait);
    let mut state = lock(state);
    loop {
        if let Some(found) = find(&mut state) {
            return Some(found);
        }
        if state.closed.is_some() {
            return None;
        }
        let left = deadline.map_or(Duration::from_secs(3600), |deadline| {
            deadline.saturating_duration_since(Instant::now())
        });
        if left.is_zero() {
            return None;
        }
        state = changed
            .wait_timeout(state, left)
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
}

/// A reason as it may be shown: the other side can put anything in it. Section signs would be
/// Minecraft's color codes.
pub(crate) fn clean_reason(reason: &str) -> String {
    let mut clean = String::new();
    for letter in reason.chars() {
        let letter = if letter.is_whitespace() { ' ' } else { letter };
        // The invisible marks that turn text around could make it read as something else.
        let hidden = matches!(letter, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '§');
        if letter.is_control() || hidden {
            continue;
        }
        if clean.len() + letter.len_utf8() > MAX_REASON {
            break;
        }
        clean.push(letter);
    }
    let clean = clean.trim();
    if clean.is_empty() {
        "The connection was closed".into()
    } else {
        clean.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reasons_are_cleaned() {
        assert_eq!(clean_reason("Kicked:\n§cbad\u{202e} \u{7}"), "Kicked: cbad");
        assert_eq!(clean_reason(" \n"), "The connection was closed");
        assert!(clean_reason(&"é".repeat(9999)).len() <= MAX_REASON);
    }
}
