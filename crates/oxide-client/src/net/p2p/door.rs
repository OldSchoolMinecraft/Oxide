//! The host's door: who knocks with an invite is met here, off the game's thread. Their
//! version is checked, the world's mods are handed over, and only a guest whose game runs
//! them is passed on to the world ([`Arrival`]).

use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use oxide_p2p::{Host, HostStatus, Identity, Options, Peer, PublicKey, Stream};

use super::{Message, packs::Shelf};

/// A guest says hello within this long.
const HELLO_TIME: Duration = Duration::from_secs(10);
/// And is ready within this, which leaves them time to look the mods over and fetch them.
const READY_TIME: Duration = Duration::from_secs(20 * 60);
/// Pack downloads one guest may have going at once.
const DOWNLOADS: usize = 2;
const WAIT: Duration = Duration::from_millis(250);

const NOT_LET_IN: &str = "The host does not let you in.";
const OLD_INVITE: &str = "This invite is no longer valid. Ask the host for a new one.";

/// A guest who is through the door, for the world to take in.
pub struct Arrival {
    pub peer: Peer,
    pub name: String,
    /// The Beta protocol's stream, and Hydra's.
    pub game: Stream,
    pub hydra: Stream,
    /// How often the invite had been renewed when they came.
    renewals: u64,
}

/// Reads until `deadline` and no longer, however little comes at a time.
struct Until<'a>(&'a mut Stream, Instant);

impl std::io::Read for Until<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let left = self.1.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        self.0.set_read_timeout(Some(left))?;
        self.0.read(buffer)
    }
}

/// Somebody at the door, as the host's screen shows them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Knock {
    pub name: String,
    pub fetching: bool,
}

struct Shared {
    world: String,
    shelf: Shelf,
    stop: AtomicBool,
    /// The names in use: the host's own, and those of the guests in the world.
    names: Mutex<Vec<(String, Option<PublicKey>)>>,
    banned: Mutex<BTreeSet<[u8; 32]>>,
    waiting: Mutex<Vec<(u64, Knock, Peer)>>,
    next: AtomicU64,
    /// How often the invite was renewed: whoever came by an older one is not let in.
    renewals: AtomicU64,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// An open door. Dropping it closes every connection made through it.
pub struct Door {
    host: Arc<Mutex<Host>>,
    shared: Arc<Shared>,
    arrivals: Receiver<Arrival>,
}

impl Door {
    /// Opens the world called `world` to guests. `owner` is the host's own name, which no
    /// guest may use.
    pub fn open(
        identity: Identity,
        options: Options,
        world: String,
        owner: String,
        shelf: Shelf,
        banned: BTreeSet<[u8; 32]>,
    ) -> Result<Self> {
        let host = Arc::new(Mutex::new(Host::open(identity, options)?));
        let shared = Arc::new(Shared {
            world,
            shelf,
            stop: AtomicBool::new(false),
            names: Mutex::new(vec![(owner, None)]),
            banned: Mutex::new(banned),
            waiting: Mutex::default(),
            next: AtomicU64::new(0),
            renewals: AtomicU64::new(0),
        });
        let (passed, arrivals) = mpsc::channel();
        let (at, inside) = (host.clone(), shared.clone());
        thread::Builder::new()
            .name("p2p-door".into())
            .spawn(move || {
                while !inside.stop.load(Ordering::Relaxed) {
                    let knocked = {
                        let host = lock(&at);
                        let renewals = inside.renewals.load(Ordering::SeqCst);
                        host.accept().map(|peer| (peer, renewals))
                    };
                    match knocked {
                        Some((peer, renewals)) => {
                            greet(peer, renewals, inside.clone(), passed.clone());
                        }
                        None => thread::sleep(Duration::from_millis(20)),
                    }
                }
            })
            .context("Could not start the host's thread")?;
        Ok(Self {
            host,
            shared,
            arrivals,
        })
    }

    /// The invite that lets somebody in, once there is a way in to invite them by.
    pub fn invite(&self) -> Option<String> {
        lock(&self.host).invite().map(|invite| invite.to_string())
    }

    pub fn status(&self) -> HostStatus {
        lock(&self.host).status()
    }

    /// Makes the invites given out so far worthless. Whoever is in stays in, and whoever is
    /// still at the door goes.
    pub fn renew(&self) {
        {
            let host = lock(&self.host);
            host.renew_secret();
            self.shared.renewals.fetch_add(1, Ordering::SeqCst);
            while let Some(peer) = host.accept() {
                peer.close(OLD_INVITE);
            }
        }
        for (_, _, peer) in lock(&self.shared.waiting).iter() {
            peer.close(OLD_INVITE);
        }
    }

    /// Why somebody who came through the door may not come in after all: they were banned
    /// since, or their invite was made worthless.
    pub fn turned_away(&self, arrival: &Arrival) -> Option<&'static str> {
        if lock(&self.shared.banned).contains(&arrival.peer.key().0) {
            return Some(NOT_LET_IN);
        }
        (arrival.renewals != self.shared.renewals.load(Ordering::SeqCst)).then_some(OLD_INVITE)
    }

    pub fn arrival(&self) -> Option<Arrival> {
        self.arrivals.try_recv().ok()
    }

    /// Who is at the door just now.
    pub fn waiting(&self) -> Vec<Knock> {
        lock(&self.shared.waiting)
            .iter()
            .map(|(_, knock, _)| knock.clone())
            .collect()
    }

    /// Says which guests are in the world, whose names nobody else may take.
    pub fn set_guests(&self, guests: impl Iterator<Item = (String, PublicKey)>) {
        let mut names = lock(&self.shared.names);
        names.truncate(1);
        names.extend(guests.map(|(name, key)| (name, Some(key))));
    }

    pub fn ban(&self, key: PublicKey) {
        lock(&self.shared.banned).insert(key.0);
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

/// Meets one guest on a thread of their own, so that a slow one keeps nobody waiting.
fn greet(peer: Peer, renewals: u64, shared: Arc<Shared>, passed: Sender<Arrival>) {
    let refused = peer.clone();
    let started = thread::Builder::new()
        .name("p2p-greeting".into())
        .spawn(move || {
            let id = shared.next.fetch_add(1, Ordering::Relaxed);
            let result = meet(&peer, &shared, id, renewals);
            lock(&shared.waiting).retain(|(other, ..)| *other != id);
            match result {
                Ok(arrival) => {
                    if let Err(mpsc::SendError(arrival)) = passed.send(arrival) {
                        arrival.peer.close("The world was closed.");
                    }
                }
                Err(error) => peer.close(&super::plain(&format!("{error:#}"), 200)),
            }
        });
    if started.is_err() {
        refused.close("The host's game is overloaded.");
    }
}

/// The stream of `kind` the guest opens next.
fn next_stream(peer: &Peer, shared: &Shared, deadline: Instant) -> Result<(u8, Stream)> {
    loop {
        ensure!(
            !shared.stop.load(Ordering::Relaxed),
            "The world was closed."
        );
        ensure!(peer.closed().is_none(), "The guest left.");
        ensure!(Instant::now() < deadline, "The guest took too long.");
        if let Some(found) = peer.accept_stream(WAIT) {
            return Ok(found);
        }
    }
}

fn meet(peer: &Peer, shared: &Arc<Shared>, id: u64, renewals: u64) -> Result<Arrival> {
    let deadline = Instant::now() + HELLO_TIME;
    let (kind, mut control) = next_stream(peer, shared, deadline)?;
    ensure!(
        kind == super::CONTROL,
        "The guest's game speaks out of turn."
    );
    let refuse = |control: &mut Stream, reason: String| -> Result<Arrival> {
        let _ = Message::Refused(reason.clone()).write(control);
        // Closing says it too, for a guest who reads the one and not the other.
        bail!("{reason}")
    };
    let Message::Hello {
        protocol,
        version,
        name,
        ..
    } = Message::read(&mut Until(&mut control, deadline))?
    else {
        bail!("The guest's game speaks out of turn.");
    };
    if protocol != super::PROTOCOL {
        let own = env!("CARGO_PKG_VERSION");
        return refuse(
            &mut control,
            format!(
                "The host plays Oxide {own} and you play {}. Both need the same version.",
                super::plain(&version, 24)
            ),
        );
    }
    if lock(&shared.banned).contains(&peer.key().0) {
        return refuse(&mut control, NOT_LET_IN.into());
    }
    if !super::valid_name(&name) {
        return refuse(
            &mut control,
            "Your name must be 1 to 16 letters, digits or underscores.".into(),
        );
    }
    let taken = |shared: &Shared| {
        lock(&shared.names).iter().any(|(other, key)| {
            // The same player again takes the place of their lost connection.
            other.eq_ignore_ascii_case(&name) && *key != Some(peer.key())
        })
    };
    if taken(shared) {
        return refuse(
            &mut control,
            format!("Somebody called {name} is already playing in this world."),
        );
    }
    lock(&shared.waiting).push((
        id,
        Knock {
            name: name.clone(),
            fetching: false,
        },
        peer.clone(),
    ));
    // Looked at once they are listed: a renewal from here on finds them there.
    if renewals != shared.renewals.load(Ordering::SeqCst) {
        return refuse(&mut control, OLD_INVITE.into());
    }
    Message::Welcome {
        world: super::plain(&shared.world, 64),
        mods: shared.shelf.offers.clone(),
    }
    .write(&mut control)?;
    // The guest's next word comes on this stream while they fetch packs on others.
    let (told, ready) = mpsc::channel();
    let mut words = control.clone();
    words.set_read_timeout(Some(READY_TIME))?;
    thread::Builder::new()
        .name("p2p-control".into())
        .spawn(move || {
            let _ = told.send(Message::read(&mut words));
        })?;
    let deadline = Instant::now() + READY_TIME;
    let allowance = Arc::new(AtomicU64::new(shared.shelf.allowance()));
    let downloads = Arc::new(AtomicUsize::new(0));
    let (mut game, mut hydra) = (None, None);
    // The streams of the game itself, each once.
    let mut opened = |kind, stream| {
        let place = match kind {
            super::GAME => &mut game,
            super::HYDRA => &mut hydra,
            _ => bail!("The guest's game speaks out of turn."),
        };
        ensure!(
            place.replace(stream).is_none(),
            "The guest's game speaks out of turn."
        );
        Ok(())
    };
    let result = (|| {
        let mut early = 0;
        loop {
            match ready.try_recv() {
                Ok(Ok(Message::Ready)) => break,
                Ok(Ok(_)) => bail!("The guest's game speaks out of turn."),
                Ok(Err(_)) | Err(mpsc::TryRecvError::Disconnected) => bail!("The guest left."),
                Err(mpsc::TryRecvError::Empty) => {}
            }
            ensure!(
                !shared.stop.load(Ordering::Relaxed),
                "The world was closed."
            );
            ensure!(peer.closed().is_none(), "The guest left.");
            ensure!(Instant::now() < deadline, "You took too long to join.");
            let Some((kind, stream)) = peer.accept_stream(WAIT) else {
                continue;
            };
            // Streams do not wait for one another: these may overtake the guest's Ready.
            if kind != super::PACK {
                opened(kind, stream)?;
                early += 1;
                continue;
            }
            ensure!(
                downloads.fetch_add(1, Ordering::Relaxed) < DOWNLOADS,
                "The guest's game asks for too much at once."
            );
            for (other, knock, _) in lock(&shared.waiting).iter_mut() {
                knock.fetching |= *other == id;
            }
            let (shelf, allowance, downloads) =
                (shared.shelf.clone(), allowance.clone(), downloads.clone());
            thread::Builder::new()
                .name("p2p-pack".into())
                .spawn(move || {
                    let mut stream = stream;
                    // One who stops reading does not hold the thread for good.
                    let _ = stream.set_read_timeout(Some(HELLO_TIME));
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
                    match shelf.serve(&mut stream, &allowance) {
                        Ok(()) => stream.finish(),
                        Err(error) => {
                            eprintln!("Sending a mod to a guest: {error:#}");
                            stream.shutdown();
                        }
                    }
                    downloads.fetch_sub(1, Ordering::Relaxed);
                })?;
        }
        // Somebody of that name may have come in while this guest fetched the mods.
        ensure!(
            !taken(shared),
            "Somebody called {name} is already playing in this world."
        );
        let deadline = Instant::now() + HELLO_TIME;
        for _ in early..2 {
            let (kind, stream) = next_stream(peer, shared, deadline)?;
            opened(kind, stream)?;
        }
        Ok(())
    })();
    control.shutdown();
    result?;
    match (game, hydra) {
        (Some(game), Some(hydra)) => Ok(Arrival {
            peer: peer.clone(),
            name,
            game,
            hydra,
            renewals,
        }),
        _ => bail!("The guest left."),
    }
}

/// Where this player's identity for playing together is kept.
pub fn identity_path() -> PathBuf {
    crate::settings::root().join("p2p").join("identity.key")
}
