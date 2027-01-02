//! Joining a friend's world: connecting to it, seeing to the mods it needs, and logging in.
//!
//! It runs on a thread of its own ([`Join`]) and the game's screens follow along with
//! [`Join::progress`]. Two steps are the game's: the player is asked before another player's
//! mods run ([`Progress::Asking`]), and the mods are started on the game's thread, where the
//! mod host lives ([`Progress::Starting`]).

use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use oxide_p2p::{Identity, Invite, Options, PathKind, Peer, Stage, Stream};

use super::{Message, Offer, packs};
use crate::{mod_pack::Pack, network::Session};

const ANSWER_TIME: Duration = Duration::from_secs(15);
const PACK_TIME: Duration = Duration::from_secs(30);

/// Everything a join needs to know.
#[derive(Clone)]
pub struct Request {
    pub invite: Invite,
    pub name: String,
    pub options: Options,
    /// The file this player's identity is in, and the data folder's `mods`.
    pub identity: PathBuf,
    pub mods: PathBuf,
}

/// How far a join is.
#[derive(Clone, Debug, PartialEq)]
pub enum Progress {
    /// Looking for the host, and by which way.
    Connecting(Stage),
    /// Waiting for the host's answer.
    Greeting,
    /// The world needs mods this player has not run for this host before: may they run?
    Asking { world: String, mods: Vec<Offer> },
    /// The player said yes, and what is here of the mods is looked through.
    Preparing,
    Fetching {
        name: String,
        /// Which mod of how many, and the bytes of all of them.
        mods: (usize, usize),
        bytes: (u64, u64),
    },
    /// The mods are here and wait for the game to start them.
    Starting,
    /// The world itself: `Session::join_cancellable`'s stages.
    World(u8),
}

struct Shared {
    progress: Mutex<Progress>,
    packs: Mutex<Option<Vec<Pack>>>,
    stage: AtomicU8,
    cancel: AtomicBool,
}

/// What a finished join gives: the session, and the word for its host that the mods'
/// storage and the player's waypoints go by.
pub struct Joined {
    pub session: Session,
    pub path: PathKind,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the game has to say to a join.
enum Answer {
    /// The world's mods may run.
    Allowed,
    /// They were started, or not.
    Started(Result<(), String>),
}

/// A join under way. Dropping it gives it up.
pub struct Join {
    pub request: Request,
    shared: Arc<Shared>,
    answers: Sender<Answer>,
    result: Receiver<Result<Joined>>,
}

impl Join {
    /// `wake` is called whenever there is something new for the game to see.
    pub fn start(request: Request, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let shared = Arc::new(Shared {
            progress: Mutex::new(Progress::Connecting(Stage::Host)),
            packs: Mutex::default(),
            stage: AtomicU8::new(0),
            cancel: AtomicBool::new(false),
        });
        let (answers, answered) = mpsc::channel();
        let (done, result) = mpsc::channel();
        let (job, inside) = (request.clone(), shared.clone());
        crate::spawn_job(move || {
            let worker = Worker {
                shared: &inside,
                answered,
                wake: &wake,
            };
            let _ = done.send(worker.join(&job));
            wake();
        });
        Self {
            request,
            shared,
            answers,
            result,
        }
    }

    pub fn progress(&self) -> Progress {
        let progress = lock(&self.shared.progress).clone();
        match progress {
            Progress::World(_) => Progress::World(self.shared.stage.load(Ordering::Relaxed)),
            other => other,
        }
    }

    /// The player's answer to [`Progress::Asking`]: yes. A no is dropping the join.
    pub fn accept(&self) {
        let mut progress = lock(&self.shared.progress);
        // Answered once, and seen to be from here on.
        if matches!(*progress, Progress::Asking { .. }) {
            *progress = Progress::Preparing;
            let _ = self.answers.send(Answer::Allowed);
        }
    }

    /// The mods to start, once, at [`Progress::Starting`]; [`Join::started`] is then told
    /// whether they run.
    pub fn take_packs(&self) -> Option<Vec<Pack>> {
        lock(&self.shared.packs).take()
    }

    pub fn started(&self, result: Result<(), String>) {
        let _ = self.answers.send(Answer::Started(result));
    }

    pub fn result(&self) -> Option<Result<Joined>> {
        match self.result.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Err(anyhow::anyhow!("Joining stopped unexpectedly.")))
            }
        }
    }

    /// The word for this world's host: letters and digits, the same on every visit.
    pub fn scope(&self) -> String {
        scope(&self.request.invite)
    }
}

pub fn scope(invite: &Invite) -> String {
    let hash = packs::Hash::of(&invite.host.0).to_string();
    hash[..32].to_owned()
}

impl Drop for Join {
    fn drop(&mut self) {
        self.shared.cancel.store(true, Ordering::Relaxed);
    }
}

/// Closes the connection if the join ends before the session has it.
struct Guard(Option<Peer>);

impl Drop for Guard {
    fn drop(&mut self) {
        if let Some(peer) = &self.0 {
            peer.close("The guest left.");
        }
    }
}

struct Worker<'a> {
    shared: &'a Shared,
    answered: Receiver<Answer>,
    wake: &'a dyn Fn(),
}

impl Worker<'_> {
    fn at(&self, progress: Progress) {
        *lock(&self.shared.progress) = progress;
        (self.wake)();
    }

    fn go_on(&self) -> Result<()> {
        ensure!(
            !self.shared.cancel.load(Ordering::Relaxed),
            "Joining was cancelled."
        );
        Ok(())
    }

    /// Waits for the game's answer, while the host is still there.
    fn answer(&self, peer: &Peer) -> Result<()> {
        loop {
            self.go_on()?;
            if let Some(reason) = peer.closed() {
                bail!("{reason}");
            }
            match self.answered.recv_timeout(Duration::from_millis(100)) {
                Ok(Answer::Allowed) => return Ok(()),
                Ok(Answer::Started(result)) => return result.map_err(anyhow::Error::msg),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => bail!("Joining was cancelled."),
            }
        }
    }

    fn join(&self, request: &Request) -> Result<Joined> {
        let identity = Identity::load_or_create(&request.identity)
            .context("This game's key for playing together cannot be read")?;
        let peer = oxide_p2p::connect(
            &identity,
            &request.invite,
            request.options.clone(),
            &self.shared.cancel,
            |stage| self.at(Progress::Connecting(stage)),
        )?;
        let mut guard = Guard(Some(peer.clone()));
        self.at(Progress::Greeting);
        let mut control = peer.open(super::CONTROL)?;
        control.set_read_timeout(Some(ANSWER_TIME))?;
        control.set_write_timeout(Some(ANSWER_TIME))?;
        let said = |error: anyhow::Error| match peer.closed() {
            // The host's own reason, where it gave one.
            Some(reason) => anyhow::anyhow!("{reason}"),
            None => error,
        };
        Message::Hello {
            protocol: super::PROTOCOL,
            version: env!("CARGO_PKG_VERSION").into(),
            api: crate::mod_pack::API_VERSION,
            name: request.name.clone(),
        }
        .write(&mut control)
        .map_err(said)?;
        let (world, mods) = match Message::read(&mut control)
            .context("The host did not answer")
            .map_err(said)?
        {
            Message::Welcome { world, mods } => (world, mods),
            Message::Refused(reason) => bail!("{reason}"),
            _ => bail!("The host's game speaks out of turn."),
        };
        if let Some(reason) = packs::unsuitable(&mods) {
            bail!("{reason}");
        }
        let known = Known::load(&request.mods);
        let scope = scope(&request.invite);
        if !known.all(&scope, &mods) {
            self.at(Progress::Asking {
                world: world.clone(),
                mods: mods.clone(),
            });
            self.answer(&peer)?;
            known.add(&scope, &mods);
        }
        let opened = self.fetch(request, &peer, &mods);
        // However it went, the cache is kept to its size. What came to nothing has no claim to
        // stay in it.
        let used = mods.iter().filter(|_| opened.is_ok());
        packs::Cache::new(&request.mods).tidy(&used.map(|offer| offer.hash).collect::<Vec<_>>());
        let opened = opened.map_err(said)?;
        *lock(&self.shared.packs) = Some(opened);
        self.at(Progress::Starting);
        self.answer(&peer)?;
        self.go_on()?;
        self.at(Progress::World(0));
        // Both streams first: the host waits for the two of them together.
        let open = || -> Result<(Stream, Stream)> {
            Message::Ready.write(&mut control.clone())?;
            Ok((peer.open(super::GAME)?, peer.open(super::HYDRA)?))
        };
        let (game, hydra) = open().map_err(said)?;
        let session = Session::join_friend(
            peer.clone(),
            game,
            hydra,
            &request.name,
            &self.shared.cancel,
            &self.shared.stage,
        )
        .map_err(said)?;
        guard.0 = None;
        Ok(Joined {
            session,
            path: peer.path(),
        })
    }

    /// The packs of `mods`, from the cache or from the host, checked and read.
    fn fetch(&self, request: &Request, peer: &Peer, mods: &[Offer]) -> Result<Vec<Pack>> {
        let cache = packs::Cache::new(&request.mods);
        let mut archives: Vec<Option<Vec<u8>>> = mods.iter().map(|o| cache.get(o)).collect();
        let missing: Vec<usize> = (0..mods.len())
            .filter(|&index| archives[index].is_none())
            .collect();
        let total: u64 = missing.iter().map(|&index| mods[index].size).sum();
        let mut before = 0;
        for (nth, &index) in missing.iter().enumerate() {
            let offer = &mods[index];
            self.go_on()?;
            let mut shown = None;
            let bytes = cache.fetch(
                offer,
                || {
                    self.go_on()?;
                    let stream = peer.open(super::PACK)?;
                    stream.set_read_timeout(Some(PACK_TIME))?;
                    stream.set_write_timeout(Some(PACK_TIME))?;
                    Ok(Cancelled(stream, &self.shared.cancel))
                },
                |held| {
                    // The screen needs no more than a step of a hundred.
                    let bytes = (before + held, total);
                    let step = bytes.0 * 100 / total.max(1);
                    if shown != Some(step) {
                        shown = Some(step);
                        self.at(Progress::Fetching {
                            name: offer.name.clone(),
                            mods: (nth + 1, missing.len()),
                            bytes,
                        });
                    }
                },
            )?;
            before += offer.size;
            archives[index] = Some(bytes);
        }
        let mut opened = Vec::new();
        let mut unpacked = 0;
        for (offer, bytes) in mods.iter().zip(archives) {
            self.go_on()?;
            let pack = packs::open(offer, &bytes.context("a mod went missing")?)?;
            unpacked += pack.unpacked();
            ensure!(
                unpacked <= packs::MAX_WORLD,
                "This world's mods are too large."
            );
            opened.push(pack);
        }
        Ok(opened)
    }
}

/// A stream whose reading ends when the join is given up.
struct Cancelled<'a>(Stream, &'a AtomicBool);

impl std::io::Read for Cancelled<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if self.1.load(Ordering::Relaxed) {
            return Err(std::io::Error::other("Joining was cancelled."));
        }
        self.0.read(buffer)
    }
}

impl std::io::Write for Cancelled<'_> {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        self.0.write(buffer)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

/// The mods the player has let each host's world run, in `mods/hosts.json`, so that they are
/// asked again only when a mod is new or has changed.
struct Known {
    path: PathBuf,
    hosts: serde_json::Map<String, serde_json::Value>,
}

impl Known {
    fn load(mods: &std::path::Path) -> Self {
        let path = mods.join("hosts.json");
        let hosts = std::fs::metadata(&path)
            .ok()
            .filter(|found| found.len() < 4 * 1024 * 1024)
            .and_then(|_| std::fs::read(&path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self { path, hosts }
    }

    fn all(&self, scope: &str, mods: &[Offer]) -> bool {
        let known = self.hosts.get(scope).and_then(|hashes| hashes.as_array());
        mods.iter().all(|offer| {
            let hash = offer.hash.to_string();
            known.is_some_and(|known| known.iter().any(|one| one.as_str() == Some(&hash)))
        })
    }

    /// Keeps the mods as this host's; those they had before are asked about again.
    fn add(mut self, scope: &str, mods: &[Offer]) {
        let hashes: Vec<String> = mods.iter().map(|offer| offer.hash.to_string()).collect();
        self.hosts.insert(scope.to_owned(), hashes.into());
        let written = serde_json::to_vec_pretty(&self.hosts)
            .map_err(anyhow::Error::from)
            .and_then(|bytes| crate::mod_store::write_whole(&self.path, &bytes));
        if let Err(error) = written {
            eprintln!("Remembering the mods of a friend's world: {error:#}");
        }
    }
}
