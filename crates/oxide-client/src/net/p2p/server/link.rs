//! A guest's connection, off the game's thread: one thread reads and checks their packets,
//! one writes what waits for them and packs the chunks.

use std::{
    collections::VecDeque,
    io::Write,
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        mpsc::{self, Receiver},
    },
    thread,
    time::Duration,
};

use anyhow::Result;
use oxide_p2p::{Peer, Stream};

use super::land::Parcel;
use crate::protocol::server::{self as says, ClientPacket};

/// Chunks are held back while more than this waits, so that a slow connection carries what
/// happens first and the land as it can.
const BUSY: usize = 192 * 1024;
/// Past this a guest is too far behind to ever catch up.
const MOST: usize = 32 * 1024 * 1024;
/// About what a chunk takes once it is packed.
const CHUNK: usize = 8 * 1024;
const WRITE_TIME: Duration = Duration::from_secs(30);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Default)]
struct Waiting {
    parcels: VecDeque<Parcel>,
    bytes: usize,
    /// The last word: once all of it is written, the connection is closed with this.
    end: Option<String>,
    closed: bool,
}

struct Shared {
    waiting: Mutex<Waiting>,
    ready: Condvar,
}

pub struct Link {
    pub peer: Peer,
    shared: Arc<Shared>,
    packets: Receiver<ClientPacket>,
}

fn size(parcel: &Parcel) -> usize {
    match parcel {
        Parcel::Packet(bytes) => bytes.len(),
        Parcel::Chunk(..) => CHUNK,
    }
}

impl Link {
    pub fn start(peer: Peer, stream: Stream) -> Result<Self> {
        stream.set_write_timeout(Some(WRITE_TIME))?;
        let shared = Arc::new(Shared {
            waiting: Mutex::default(),
            ready: Condvar::new(),
        });
        // Full, it holds the reader up, and with it the guest.
        let (heard, packets) = mpsc::sync_channel(512);
        let mut read = std::io::BufReader::new(stream.clone());
        let from = peer.clone();
        thread::Builder::new()
            .name("guest-reader".into())
            .spawn(move || {
                loop {
                    match says::read_client_packet(&mut read) {
                        Ok(packet) => {
                            let last = matches!(packet, ClientPacket::Quit(_));
                            if heard.send(packet).is_err() || last {
                                return;
                            }
                        }
                        Err(error) => {
                            if from.closed().is_none() {
                                eprintln!("A guest's connection ended: {error:#}");
                            }
                            // The channel closes, which is how the game hears of it.
                            return;
                        }
                    }
                }
            })?;
        let (inside, to) = (shared.clone(), peer.clone());
        thread::Builder::new()
            .name("guest-writer".into())
            .spawn(move || inside.write(stream, &to))?;
        Ok(Self {
            peer,
            shared,
            packets,
        })
    }

    pub fn send(&self, parcel: Parcel) {
        let mut waiting = lock(&self.shared.waiting);
        if waiting.closed || waiting.end.is_some() {
            return;
        }
        waiting.bytes += size(&parcel);
        if waiting.bytes > MOST {
            waiting.closed = true;
            waiting.parcels.clear();
            drop(waiting);
            self.shared.ready.notify_all();
            self.peer
                .close("Your connection is too slow for this world.");
            return;
        }
        waiting.parcels.push_back(parcel);
        drop(waiting);
        self.shared.ready.notify_one();
    }

    /// How many chunks may be added to what waits.
    pub fn room(&self) -> usize {
        let waiting = lock(&self.shared.waiting);
        BUSY.saturating_sub(waiting.bytes).div_ceil(CHUNK)
    }

    /// The next packet; Err once the guest is gone.
    pub fn packet(&self) -> Result<Option<ClientPacket>, ()> {
        match self.packets.try_recv() {
            Ok(packet) => Ok(Some(packet)),
            Err(mpsc::TryRecvError::Empty) if self.peer.closed().is_none() => Ok(None),
            Err(_) => Err(()),
        }
    }

    /// Sends the guest away: what waits is written, then the reason, and the connection ends.
    pub fn end(&self, reason: &str) {
        self.send(Parcel::Packet(says::kick(reason)));
        let mut waiting = lock(&self.shared.waiting);
        // The land no longer matters to them.
        waiting
            .parcels
            .retain(|parcel| matches!(parcel, Parcel::Packet(_)));
        waiting.end.get_or_insert_with(|| reason.to_owned());
        drop(waiting);
        self.shared.ready.notify_all();
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        let mut waiting = lock(&self.shared.waiting);
        if waiting.end.is_none() {
            waiting.closed = true;
            drop(waiting);
            self.peer.close("The connection was closed.");
        }
        self.shared.ready.notify_all();
    }
}

impl Shared {
    fn write(&self, mut stream: Stream, peer: &Peer) {
        loop {
            let parcel = {
                let mut waiting = lock(&self.waiting);
                loop {
                    if waiting.closed {
                        return;
                    }
                    if let Some(parcel) = waiting.parcels.pop_front() {
                        break parcel;
                    }
                    if let Some(reason) = &waiting.end {
                        peer.close(reason);
                        return;
                    }
                    waiting = self.ready.wait(waiting).unwrap_or_else(|e| e.into_inner());
                }
            };
            let bytes = match &parcel {
                Parcel::Packet(bytes) => Ok(std::borrow::Cow::Borrowed(bytes)),
                Parcel::Chunk((x, z), chunk) => {
                    says::chunk(*x, *z, chunk).map(std::borrow::Cow::Owned)
                }
            };
            let written = bytes.and_then(|bytes| Ok(stream.write_all(&bytes)?));
            if let Err(error) = written {
                if peer.closed().is_none() {
                    eprintln!("Writing to a guest failed: {error:#}");
                    peer.close("The connection failed.");
                }
                lock(&self.waiting).closed = true;
                return;
            }
            // Counted until it is written, so a slow stream counts as busy.
            let mut waiting = lock(&self.waiting);
            waiting.bytes = waiting.bytes.saturating_sub(size(&parcel));
        }
    }
}
