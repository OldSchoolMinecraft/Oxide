//! Opening a world to others, and joining one.

use crate::{
    driver::{self, Driver, Event, QUEUE, Role, Waker},
    gate::Gate,
    guest_side::{GuestSide, new_guest},
    host_side::HostSide,
    identity::{Identity, PublicKey},
    invite::{Invite, relay_name},
    lock, nat,
    peer::{Peer, Shared},
    relay_link::{Asker, RelayLink, explain},
    secret::Secret,
    sockets::Sockets,
    tls,
    wire::Refusal,
};
use anyhow::{Context, Result, anyhow, bail};
use quinn_proto::{ClientConfig, Endpoint, EndpointConfig, ServerConfig};
use std::{
    collections::VecDeque,
    net::{SocketAddr, ToSocketAddrs},
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::{SyncSender, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};

/// How long a guest looks for the host before giving up.
const REACH: Duration = Duration::from_secs(10);
/// How long the relay may say that there is no such world: the host may just be coming back.
const REFUSED: Duration = Duration::from_secs(3);
/// More addresses than any relay has.
const MAX_RELAYS: usize = 8;

/// How to open a world or to join one.
#[derive(Clone, Debug)]
pub struct Options {
    /// The relay to meet at, `host:port` (the port may be left out). A guest takes the one of
    /// the invite whatever is given here.
    pub relay: Option<String>,
    /// The meeting server, `host:port`: it tells the two sides of each other, so that both send at
    /// once and open their routers to one another, and passes nothing on. Used only if `direct` and
    /// without a relay, which does the same. What works without it still does when it is away.
    pub meeting: Option<String>,
    /// Whether packets may go straight to the other side, which then knows this one's address.
    /// Without it nothing but the relay is ever spoken to.
    pub direct: bool,
    /// The UDP port, 0 for any.
    pub port: u16,
    /// How many may be connected to a host at once.
    pub max_peers: usize,
    /// Whether to ask the router to open the port. Only done if `direct`.
    pub nat: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            relay: None,
            meeting: None,
            direct: true,
            port: 0,
            max_peers: 8,
            nat: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RelayState {
    /// None is used.
    None,
    Connecting,
    Ready,
    /// Why not. It is still tried again.
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostStatus {
    pub relay: RelayState,
    /// Whether friends can be let in through the meeting server.
    pub meeting: RelayState,
    /// The router opened a port to this host.
    pub mapped: bool,
    /// The router is still being asked for one, for the first time. An invite made meanwhile
    /// without a relay lacks the address that friends elsewhere need.
    pub searching: bool,
    /// Why the router opened none, once that is known.
    pub trouble: Option<nat::Trouble>,
}

/// What came of asking the router for a port.
#[derive(Clone, Copy)]
pub(crate) struct Router {
    pub searching: bool,
    pub mapped: bool,
    pub trouble: Option<nat::Trouble>,
}

/// What joining is at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Reaching the relay.
    Relay,
    /// Looking for a way to the host.
    Host,
    /// Making the connection secure.
    Securing,
}

/// What an endpoint's threads and its owner share.
pub(crate) struct Control {
    stop: AtomicBool,
    reason: Mutex<Option<String>>,
    flushed: Mutex<bool>,
    changed: Condvar,
    /// Loses every packet of the direct path, as a router may begin to.
    #[cfg(test)]
    pub no_direct: AtomicBool,
}

impl Control {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            stop: AtomicBool::new(false),
            reason: Mutex::default(),
            flushed: Mutex::default(),
            changed: Condvar::new(),
            #[cfg(test)]
            no_direct: AtomicBool::new(false),
        })
    }

    /// Why the endpoint is to stop, if it is.
    pub fn stopping(&self) -> Option<String> {
        lock(&self.reason).clone()
    }

    /// Ends the threads that read.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Release);
    }

    /// Everybody has been told of the end.
    pub fn flushed(&self) {
        *lock(&self.flushed) = true;
        self.changed.notify_all();
    }
}

/// A running endpoint. Dropping it closes every connection and waits, for a moment at most,
/// until the packets that say so are sent: the program may end right after.
pub(crate) struct Running {
    pub control: Arc<Control>,
    waker: Arc<Waker>,
    reason: &'static str,
    port: u16,
}

impl Drop for Running {
    fn drop(&mut self) {
        lock(&self.control.reason).get_or_insert_with(|| self.reason.into());
        self.waker.wake();
        let flushed = lock(&self.control.flushed);
        let _ = self
            .control
            .changed
            .wait_timeout_while(flushed, Duration::from_millis(250), |flushed| !*flushed)
            .unwrap_or_else(PoisonError::into_inner);
    }
}

/// Binds the port and starts the threads: one for each socket and one that does everything.
fn start(
    options: &Options,
    relay: Option<String>,
    meeting: bool,
    server: Option<ServerConfig>,
    link: Option<RelayLink>,
    reason: &'static str,
    role: impl FnOnce(&Sockets) -> Role,
) -> Result<Running> {
    let sockets = Sockets::bind(options.port)?;
    let port = sockets.port();
    let (sender, events) = sync_channel(QUEUE);
    let waker = Waker::new(sender.clone());
    let control = Control::new();
    let mut config = EndpointConfig::default();
    // Every QUIC packet must have the bit by which it is told from ours.
    config.grease_quic_bit(false).supported_versions(vec![1]);
    let quic = Endpoint::new(Arc::new(config), server.map(Arc::new), false, None);
    let readers: Vec<_> = sockets.all().cloned().collect();
    let role = role(&sockets);
    let driver = Driver::new(
        sockets,
        waker.clone(),
        events,
        control.clone(),
        quic,
        link,
        relay,
        meeting,
        role,
        options.direct,
    );
    for socket in readers {
        // It is woken when it must end; this is for when that packet gets lost.
        socket.set_read_timeout(Some(Duration::from_millis(500)))?;
        let (sender, control) = (sender.clone(), control.clone());
        thread::Builder::new()
            .name("p2p-reader".into())
            .spawn(move || driver::read_socket(&socket, &sender, &control.stop))?;
    }
    thread::Builder::new()
        .name("p2p-driver".into())
        .spawn(move || driver.run())?;
    Ok(Running {
        control,
        waker,
        reason,
        port,
    })
}

/// Looks the relay's name up in a thread of its own, as that can take its time.
pub(crate) fn look_up(name: String, events: SyncSender<Event>) {
    let look = move || {
        let found = name.to_socket_addrs().map(|found| {
            let (v4, v6): (Vec<SocketAddr>, Vec<SocketAddr>) = found
                .map(crate::sockets::plain)
                .partition(SocketAddr::is_ipv4);
            // IPv4 first: there a router that hides the players is the rule, and the address
            // the relay sees is the one that helps.
            v4.into_iter().chain(v6).take(MAX_RELAYS).collect()
        });
        // Waits for its turn in a full queue; an endpoint that is gone does not mind.
        let _ = events.send(Event::Found(found.unwrap_or_default()));
    };
    // Without a thread to be had it is tried again later.
    let _ = thread::Builder::new().name("p2p-lookup".into()).spawn(look);
}

fn mapping(options: &Options, sockets: &Sockets) -> Option<nat::Mapping> {
    (options.direct && options.nat).then(|| nat::Mapping::start(sockets.port()))
}

/// What a [`Host`] and its driver share.
pub(crate) struct Opened {
    pub max_peers: usize,
    pub secret: Mutex<Secret>,
    renewed: AtomicBool,
    accepted: Mutex<VecDeque<Arc<Shared>>>,
    status: Mutex<Status>,
}

struct Status {
    relay: RelayState,
    /// The relay has had our room, so the invite works or soon does again.
    was_ready: bool,
    addresses: Vec<SocketAddr>,
}

impl Opened {
    pub fn secret(&self) -> Secret {
        lock(&self.secret).clone()
    }

    /// Whether the secret changed since the last call, so that the relay must be told.
    pub fn take_renewed(&self) -> bool {
        self.renewed.swap(false, Ordering::AcqRel)
    }

    pub fn arrived(&self, peer: Arc<Shared>) {
        let mut accepted = lock(&self.accepted);
        // Those nobody took before they left again.
        accepted.retain(|peer| peer.closed().is_none());
        accepted.push_back(peer);
    }

    pub fn relay_not_found(&self) {
        let mut status = lock(&self.status);
        if status.relay != RelayState::Ready {
            status.relay = RelayState::Failed("The relay was not found".into());
        }
    }

    pub fn note(&self, relay: Option<RelayState>, addresses: &[SocketAddr]) {
        let mut status = lock(&self.status);
        if let Some(relay) = relay {
            status.was_ready |= relay == RelayState::Ready;
            // A name that was not found is still that until something better is known.
            let unknown = relay == RelayState::Connecting
                && matches!(status.relay, RelayState::Failed(_))
                && !status.was_ready;
            if !unknown {
                status.relay = relay;
            }
        }
        if status.addresses != addresses {
            status.addresses = addresses.to_vec();
        }
    }
}

/// A world open to others. Dropping it closes every connection.
pub struct Host {
    opened: Arc<Opened>,
    key: PublicKey,
    relay: Option<String>,
    /// Friends can ask for it at the meeting server.
    meets: bool,
    direct: bool,
    router: Arc<Mutex<Router>>,
    running: Running,
}

impl Host {
    /// Opens the port and begins to announce the host to the relay; does not wait for either
    /// the relay or the router.
    pub fn open(identity: Identity, options: Options) -> Result<Self> {
        let relay = options.relay.as_deref().map(relay_name).transpose()?;
        if relay.is_none() && !options.direct {
            bail!("Without a relay, direct connections must be allowed");
        }
        let meeting = options.meeting.as_deref().map(relay_name).transpose()?;
        let meeting = meeting.filter(|_| relay.is_none());
        let meets = meeting.is_some();
        let point = relay.clone().or(meeting);
        let mut server = ServerConfig::with_crypto(Arc::new(tls::host(&identity)?));
        // Which way packets go is not QUIC's business here.
        server.migration(false);
        let key = identity.public();
        let opened = Arc::new(Opened {
            max_peers: options.max_peers,
            secret: Mutex::new(Secret::random()),
            renewed: AtomicBool::new(false),
            accepted: Mutex::default(),
            status: Mutex::new(Status {
                relay: match point {
                    Some(_) => RelayState::Connecting,
                    None => RelayState::None,
                },
                was_ready: false,
                addresses: Vec::new(),
            }),
        });
        let link = point
            .is_some()
            .then(|| RelayLink::new(Asker::Host(Arc::new(identity)), Instant::now()));
        let router = Arc::new(Mutex::new(Router {
            searching: options.direct && options.nat,
            mapped: false,
            trouble: None,
        }));
        let running = start(
            &options,
            point,
            meets,
            Some(server.clone()),
            link,
            "The world was closed",
            |sockets| Role::Host {
                side: HostSide::new(options.max_peers),
                opened: opened.clone(),
                config: server,
                mapping: mapping(&options, sockets),
                router: router.clone(),
            },
        )?;
        Ok(Self {
            opened,
            key,
            relay,
            meets,
            direct: options.direct,
            router,
            running,
        })
    }

    /// The invite to give to friends, once there is a way in. It can change: when the router
    /// opens a port, or this computer gets another address, if there is no relay; and by
    /// [`renew_secret`](Self::renew_secret).
    pub fn invite(&self) -> Option<Invite> {
        let addresses = {
            let status = lock(&self.opened.status);
            match self.relay {
                Some(_) => status.was_ready.then(Vec::new)?,
                None => status.addresses.clone(),
            }
        };
        if self.relay.is_none() && addresses.is_empty() {
            return None;
        }
        Some(Invite {
            host: self.key,
            direct: self.direct,
            secret: self.opened.secret(),
            relay: self.relay.clone(),
            addresses,
            meets: self.meets,
        })
    }

    pub fn status(&self) -> HostStatus {
        let router = *lock(&self.router);
        let point = lock(&self.opened.status).relay.clone();
        let (relay, meeting) = match self.meets {
            true => (RelayState::None, point),
            false => (point, RelayState::None),
        };
        HostStatus {
            relay,
            meeting,
            mapped: router.mapped,
            searching: router.searching,
            trouble: router.trouble,
        }
    }

    /// The next guest who joined, if there is one. The invite is proven by then.
    pub fn accept(&self) -> Option<Peer> {
        let mut accepted = lock(&self.opened.accepted);
        while let Some(peer) = accepted.pop_front() {
            if peer.closed().is_none() {
                return Some(Peer::new(peer, None));
            }
        }
        None
    }

    /// Makes a new secret: invites given out before stop working for whoever is not in yet.
    pub fn renew_secret(&self) {
        *lock(&self.opened.secret) = Secret::random();
        self.opened.renewed.store(true, Ordering::Release);
        self.running.waker.wake();
    }

    /// The UDP port in use.
    pub fn port(&self) -> u16 {
        self.running.port
    }

    #[cfg(test)]
    pub(crate) fn control(&self) -> &Control {
        &self.running.control
    }
}

/// What [`connect`] and its driver share.
pub(crate) struct Joining {
    state: Mutex<JoinState>,
    changed: Condvar,
}

struct JoinState {
    stage: Stage,
    refused: Option<(Refusal, Instant)>,
    /// The meeting server named the host's addresses.
    introduced: bool,
    outcome: Option<Result<Arc<Shared>, String>>,
}

impl Joining {
    /// Stages only go forward: a second path found is no step back.
    pub fn stage(&self, stage: Stage) {
        let mut state = lock(&self.state);
        if stage as u8 > state.stage as u8 {
            state.stage = stage;
            drop(state);
            self.changed.notify_all();
        }
    }

    pub fn refused(&self, refusal: Option<Refusal>, now: Instant) {
        let mut state = lock(&self.state);
        state.refused = refusal.map(|refusal| {
            let since = state.refused.map_or(now, |(_, since)| since);
            (refusal, since)
        });
        drop(state);
        self.changed.notify_all();
    }

    pub fn introduced(&self) {
        lock(&self.state).introduced = true;
    }

    pub fn joined(&self, peer: Arc<Shared>) {
        self.settle(Ok(peer));
    }

    pub fn fail(&self, reason: &str) {
        self.settle(Err(reason.to_owned()));
    }

    fn settle(&self, outcome: Result<Arc<Shared>, String>) {
        lock(&self.state).outcome.get_or_insert(outcome);
        self.changed.notify_all();
    }
}

/// Joins the host of `invite`. Blocks until that worked or failed, or `cancel` is set, and tells
/// `on_stage` of each new stage from this same thread. Errors are fit to be shown.
pub fn connect(
    identity: &Identity,
    invite: &Invite,
    options: Options,
    cancel: &AtomicBool,
    on_stage: impl Fn(Stage),
) -> Result<Peer> {
    if invite.relay.is_none() && !options.direct {
        bail!("This invite needs a direct connection, which is turned off");
    }
    // Where the host allows none, no address of ours is of use to anybody, the relay included.
    let options = Options {
        direct: options.direct && (invite.direct || invite.relay.is_none()),
        ..options
    };
    let stranger = Arc::new(AtomicBool::new(false));
    let crypto = tls::guest(identity, invite.host, stranger.clone())?;
    let mut client = ClientConfig::new(Arc::new(crypto));
    let gate = Arc::new(Gate::default());
    client.transport_config(driver::transport(gate.clone(), driver::RECEIVE_WINDOW)?);
    let mut stage = match invite.relay {
        Some(_) => Stage::Relay,
        None => Stage::Host,
    };
    let joining = Arc::new(Joining {
        state: Mutex::new(JoinState {
            stage,
            refused: None,
            introduced: false,
            outcome: None,
        }),
        changed: Condvar::new(),
    });
    let now = Instant::now();
    let guest = new_guest();
    let meeting = options.meeting.as_deref().map(relay_name).transpose()?;
    let meeting = meeting.filter(|_| invite.meets && invite.relay.is_none());
    let meets = meeting.is_some();
    let point = invite.relay.clone().or(meeting);
    let link = point.is_some().then(|| {
        let room = crate::relay::room_id(&invite.host);
        RelayLink::new(Asker::Guest { room, guest }, now)
    });
    let running = start(
        &options,
        point,
        meets,
        None,
        link,
        "The other player left",
        |sockets| Role::Guest {
            side: GuestSide::new(
                guest,
                invite.secret.clone(),
                options.direct,
                &invite.addresses,
                now,
            ),
            joining: joining.clone(),
            host: invite.host,
            config: Some((client, gate)),
            stranger,
            mapping: mapping(&options, sockets),
        },
    )
    .context("The connection could not be begun")?;

    on_stage(stage);
    let mut state = lock(&joining.state);
    loop {
        if cancel.load(Ordering::Relaxed) {
            bail!("Cancelled");
        }
        // Before the outcome, so that the last stage is told of however quickly it passed.
        if state.stage != stage {
            stage = state.stage;
            drop(state);
            on_stage(stage);
            state = lock(&joining.state);
            continue;
        }
        if let Some(outcome) = state.outcome.take() {
            let peer = outcome.map_err(|reason| anyhow!(reason))?;
            return Ok(Peer::new(peer, Some(running)));
        }
        if let Some((refusal, since)) = state.refused
            && (!driver::may_pass(refusal) || since.elapsed() > REFUSED)
            && stage != Stage::Securing
            // The host may be there and only the meeting server not know of it.
            && !meets
        {
            bail!(explain(refusal));
        }
        // From there on the driver keeps the time.
        if now.elapsed() > REACH && stage != Stage::Securing {
            bail!(match stage {
                Stage::Relay => "The relay does not answer",
                _ if meets && state.introduced =>
                    "The host was found but does not answer. The world may just have been closed, or \
                     your routers do not let the two games reach each other: then one of you needs \
                     to allow UPnP in the router, or the host to set a relay under Connection",
                _ if meets && state.refused.is_none() =>
                    "The host does not answer, and neither does the meeting server that helps the \
                     two games find each other. Try again later",
                _ if invite.relay.is_some() || invite.addresses.is_empty() => {
                    // The relay may not have heard of a renewed invite yet.
                    "The host does not answer. The world may be closed by now, or the invite may \
                     no longer be valid"
                }
                _ =>
                    "The host does not answer. The world may be closed by now, the invite may no \
                     longer be valid, or a router is in the way",
            });
        }
        state = joining
            .changed
            .wait_timeout(state, Duration::from_millis(20))
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
}
