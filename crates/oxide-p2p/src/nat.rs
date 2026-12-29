//! Asks the home router to let friends in: NAT-PMP first, then UPnP. Everything a router says is
//! treated as hostile: answers are bounded in size and time, redirects are not followed, and only
//! the private address that answered is ever talked to.

use std::hash::{BuildHasher, RandomState};
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, TcpStream, UdpSocket};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

/// How long a mapping is asked for. A client that crashes leaves its port open no longer than this.
const LEASE: u32 = 3600;
const PMP_PORT: u16 = 5351;
const SSDP: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(239, 255, 255, 250), 1900);
/// One HTTP exchange with the router, from connecting to the last byte.
const HTTP_TIME: Duration = Duration::from_secs(5);
const MAX_HEAD: usize = 16 * 1024;
const MAX_RESPONSE: usize = 128 * 1024;
const MAX_URL: usize = 512;
/// Devices listened to in one search, and services tried on each.
const MAX_DEVICES: usize = 8;
const MAX_SERVICES: usize = 8;
/// One whole look for a router, however many devices answer slowly.
const DISCOVERY_TIME: Duration = Duration::from_secs(45);
/// How long a drop waits for the router, so that quitting right after it still closes the port.
const DROP_WAIT: Duration = Duration::from_millis(300);

/// The services that map ports. Only these exact names are ever sent back to a router.
const SERVICES: [&str; 3] = [
    "urn:schemas-upnp-org:service:WANIPConnection:1",
    "urn:schemas-upnp-org:service:WANIPConnection:2",
    "urn:schemas-upnp-org:service:WANPPPConnection:1",
];

/// This machine's own addresses on the way out, one per IP version at most. Std cannot list
/// interfaces, so a UDP socket is connected (which sends nothing) and asked where it stands.
pub fn lan_addresses() -> Vec<IpAddr> {
    let v4 = lan_v4().map(IpAddr::V4);
    let v6 = UdpSocket::bind((Ipv6Addr::UNSPECIFIED, 0))
        .and_then(|socket| {
            socket.connect((
                Ipv6Addr::new(0x2001, 0x4860, 0x4860, 0, 0, 0, 0, 0x8888),
                53,
            ))?;
            socket.local_addr()
        })
        .ok()
        .and_then(|address| match address.ip() {
            // A link-local address means nothing without its interface.
            IpAddr::V6(ip)
                if !ip.is_loopback() && !ip.is_unspecified() && !ip.is_unicast_link_local() =>
            {
                Some(IpAddr::V6(ip))
            }
            _ => None,
        });
    v4.into_iter().chain(v6).collect()
}

fn lan_v4() -> Option<Ipv4Addr> {
    local_towards(SocketAddrV4::new(Ipv4Addr::new(8, 8, 8, 8), 53))
        .filter(|ip| !ip.is_loopback() && !ip.is_link_local())
}

/// The address this machine has as seen from `to`.
fn local_towards(to: SocketAddrV4) -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect(to).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_unspecified() => Some(ip),
        _ => None,
    }
}

/// Why no router opened the port; the later ones say more.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Trouble {
    /// None answered as one that can: UPnP and NAT-PMP may be off in its settings.
    Silent,
    /// It answered and would not.
    Refused,
    /// The router has no public address itself, being behind another or the provider's NAT.
    Private,
}

/// A UDP port kept open on the router for as long as this lives.
pub struct Mapping {
    shared: Arc<Shared>,
}

impl Mapping {
    /// Returns at once; a thread of its own looks for the router and keeps the mapping alive.
    pub fn start(local_port: u16) -> Mapping {
        Self::start_with(local_port, Net::current)
    }

    fn start_with(local_port: u16, net: impl Fn() -> Net + Send + 'static) -> Mapping {
        let shared = Arc::new(Shared::default());
        if local_port != 0 {
            let theirs = shared.clone();
            let keeper = std::thread::Builder::new()
                .name("p2p-nat".into())
                .spawn(move || keep(local_port, &theirs, net));
            // Without a thread there is simply no mapping.
            if keeper.is_err() {
                shared.set(Err(Trouble::Silent));
            }
        } else {
            shared.set(Err(Trouble::Silent));
        }
        Mapping { shared }
    }

    /// Where the internet can reach the port, once the router has said so.
    pub fn external(&self) -> Option<SocketAddr> {
        self.shared.lock().external.map(SocketAddr::V4)
    }

    /// Why the last search opened nothing, if it did not.
    pub fn trouble(&self) -> Option<Trouble> {
        self.shared.lock().trouble
    }

    /// Whether the first search for a router that helps is still under way.
    pub fn searching(&self) -> bool {
        !self.shared.lock().answered
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        let mut state = self.shared.lock();
        state.stop = true;
        self.shared.changed.notify_all();
        // Only worth waiting for when there is something to remove; the thread says so once it
        // has. A slow router is left to the thread, and at worst to the lease.
        let deadline = Instant::now() + DROP_WAIT;
        while state.external.is_some() || state.opening {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            state = self
                .shared
                .changed
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    external: Option<SocketAddrV4>,
    trouble: Option<Trouble>,
    /// Whether a router helps has been found out at least once.
    answered: bool,
    /// The router is being asked to open the port, and may have.
    opening: bool,
    stop: bool,
}

/// What the thread is about to do, when it asks whether to give up instead.
#[derive(Clone, Copy, PartialEq)]
enum Next {
    Look,
    Open,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set(&self, external: Result<SocketAddrV4, Trouble>) {
        let mut state = self.lock();
        state.external = external.ok();
        state.trouble = external.err();
        state.answered = true;
        state.opening = false;
        drop(state);
        self.changed.notify_all();
    }

    fn stopping(&self) -> bool {
        self.lock().stop
    }

    /// Whether to give up. If not, a drop from here on knows of a port about to be opened.
    fn give_up(&self, next: Next) -> bool {
        let mut state = self.lock();
        state.opening |= next == Next::Open && !state.stop;
        state.stop
    }

    /// Sleeps for `time`, or until told to stop, which it says.
    fn wait(&self, time: Duration) -> bool {
        self.changed
            .wait_timeout_while(self.lock(), time, |state| !state.stop)
            .unwrap_or_else(PoisonError::into_inner)
            .0
            .stop
    }
}

/// What is asked and how patiently. Looked up again for every attempt, since a laptop moves between
/// networks; tests put a router on loopback in its place.
struct Net {
    /// Where NAT-PMP is asked for.
    pmp: Option<SocketAddrV4>,
    /// This machine's address, whose interface the search goes out of.
    local: Ipv4Addr,
    /// Where the UPnP search is sent.
    ssdp: Vec<SocketAddrV4>,
    /// Which addresses may be a router.
    trusted: fn(Ipv4Addr) -> bool,
    /// How long each NAT-PMP request is waited for before it is sent again.
    pmp_waits: &'static [Duration],
    /// How long each UPnP search is listened to before it is sent again.
    ssdp_waits: &'static [Duration],
    /// Bounds on how long a mapping is left before it is renewed.
    renew_min: Duration,
    renew_max: Duration,
    /// How long to leave it when no router would help.
    retry: Duration,
}

impl Net {
    fn current() -> Net {
        let local = lan_v4();
        let gateway = default_gateway()
            .filter(|ip| on_the_way_out(*ip, local))
            // Elsewhere the usual guess; where it is wrong, the UPnP search finds the router.
            .or_else(|| {
                let [a, b, c, _] = local?.octets();
                Some(Ipv4Addr::new(a, b, c, 1))
            })
            .filter(|ip| ip.is_private());
        let mut ssdp = vec![SSDP];
        // Many routers answer a search sent straight to them, and that answer passes a local
        // firewall that would drop one to a multicast.
        ssdp.extend(gateway.map(|ip| SocketAddrV4::new(ip, SSDP.port())));
        Net {
            pmp: gateway.map(|ip| SocketAddrV4::new(ip, PMP_PORT)),
            local: local.unwrap_or(Ipv4Addr::UNSPECIFIED),
            ssdp,
            trusted: |ip| ip.is_private(),
            pmp_waits: const {
                &[
                    Duration::from_millis(250),
                    Duration::from_millis(500),
                    Duration::from_millis(1000),
                ]
            },
            ssdp_waits: const { &[Duration::from_millis(1200), Duration::from_millis(1800)] },
            renew_min: Duration::from_secs(10),
            // Well within the lease, so that a router that restarted or was given a new address is
            // noticed before long.
            renew_max: Duration::from_secs(600),
            retry: Duration::from_secs(300),
        }
    }
}

/// Whether the gateway is reached from the address the internet is. Behind a VPN it is not: the
/// router's mapping would lead nowhere, and show friends the address the VPN is there to hide.
fn on_the_way_out(gateway: Ipv4Addr, local: Option<Ipv4Addr>) -> bool {
    local.is_some() && local_towards(SocketAddrV4::new(gateway, PMP_PORT)) == local
}

fn default_gateway() -> Option<Ipv4Addr> {
    if !cfg!(any(target_os = "linux", target_os = "android")) {
        return None;
    }
    gateway_in(&std::fs::read_to_string("/proc/net/route").ok()?)
}

/// The default route's gateway in /proc/net/route, whose addresses are the raw words in hex.
fn gateway_in(table: &str) -> Option<Ipv4Addr> {
    const UP_AND_GATEWAY: u32 = 0x3;
    table
        .lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let hex = |at: usize| u32::from_str_radix(fields.get(at)?, 16).ok();
            let default =
                hex(1)? == 0 && hex(7)? == 0 && hex(3)? & UP_AND_GATEWAY == UP_AND_GATEWAY;
            let metric: u32 = fields.get(6)?.parse().ok()?;
            default.then_some((metric, Ipv4Addr::from(hex(2)?.to_ne_bytes())))
        })
        .min_by_key(|(metric, _)| *metric)
        .map(|(_, gateway)| gateway)
}

/// Whether the internet can reach the address: a router behind another router or behind the
/// provider's own NAT opens a port that leads nowhere.
fn is_public(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(a == 0
        || a >= 224
        || ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || (a == 100 && b & 0xC0 == 64)
        || (a == 192 && b == 0 && c == 0)
        || (a == 198 && b & 0xFE == 18))
}

/// The thread: finds a router, renews with it, and cleans up when told to stop.
fn keep(local_port: u16, shared: &Shared, net: impl Fn() -> Net) {
    while !shared.stopping() {
        let net = net();
        let deadline = Instant::now() + DISCOVERY_TIME;
        let give_up = |next| Instant::now() >= deadline || shared.give_up(next);
        let mut held = match discover(&net, local_port, &give_up) {
            Ok(held) => held,
            Err(trouble) => {
                shared.set(Err(trouble));
                if shared.wait(net.retry) {
                    break;
                }
                continue;
            }
        };
        let trouble = loop {
            shared.set(Ok(held.external));
            if shared.wait(held.renew_after) {
                held.route
                    .close(&net, local_port, held.external.port(), false);
                break Trouble::Silent;
            }
            let port = held.external.port();
            match held
                .route
                .open(&net, local_port, &[port], &|next| shared.give_up(next))
            {
                Ok(renewed) => held = renewed,
                // A router that says no may still have the old one: that is taken back before the
                // search starts over. Or it restarted, and somebody else has the port by now.
                Err(trouble) => {
                    held.route.close(&net, local_port, port, true);
                    break trouble;
                }
            }
        };
        shared.set(Err(trouble));
    }
}

/// A mapping the router granted.
struct Held {
    route: Route,
    external: SocketAddrV4,
    renew_after: Duration,
}

/// How a router is spoken to.
#[derive(Clone)]
enum Route {
    Pmp(SocketAddrV4),
    Upnp {
        control: Url,
        service: &'static str,
        /// This machine's address when the mapping was made, which the router knows it by.
        client: Ipv4Addr,
    },
}

fn discover(net: &Net, local_port: u16, give_up: &dyn Fn(Next) -> bool) -> Result<Held, Trouble> {
    // The same port outside if it is free, and otherwise any. NAT-PMP picks one for itself.
    let mut ports = [local_port; 4];
    for (at, port) in ports.iter_mut().enumerate().skip(1) {
        *port = 20_000 + (RandomState::new().hash_one(at) % 40_000) as u16;
    }
    let mut trouble = Trouble::Silent;
    if let Some(router) = net.pmp {
        match Route::Pmp(router).open(net, local_port, &ports, give_up) {
            Ok(held) => return Ok(held),
            Err(why) => trouble = why,
        }
    }
    for location in search(net, give_up) {
        if give_up(Next::Look) {
            return Err(trouble);
        }
        for (control, service) in describe(&location) {
            if give_up(Next::Look) {
                return Err(trouble);
            }
            let Some(client) = local_towards(control.address) else {
                continue;
            };
            let route = Route::Upnp {
                control,
                service,
                client,
            };
            match route.open(net, local_port, &ports, give_up) {
                Ok(held) => return Ok(held),
                Err(why) => trouble = trouble.max(why),
            }
        }
    }
    Err(trouble)
}

impl Route {
    /// Opens or renews the mapping, trying the outside ports in turn.
    fn open(
        &self,
        net: &Net,
        local_port: u16,
        ports: &[u16],
        give_up: &dyn Fn(Next) -> bool,
    ) -> Result<Held, Trouble> {
        if give_up(Next::Look) {
            return Err(Trouble::Silent);
        }
        let public = |ip: Ipv4Addr| is_public(ip).then_some(ip).ok_or(Trouble::Private);
        // Where an answer to the opening itself is lost, the port may be open all the same.
        let (route, external, lease) = match self {
            Route::Pmp(router) => {
                // The address first: if it is no use, nothing needs opening.
                let ip = pmp_external(*router, net.pmp_waits).ok_or(Trouble::Silent)?;
                let ip = public(ip)?;
                if give_up(Next::Open) {
                    return Err(Trouble::Silent);
                }
                let wanted = *ports.first().ok_or(Trouble::Refused)?;
                let Some((port, lease)) =
                    pmp_map(*router, local_port, wanted, LEASE, net.pmp_waits)
                else {
                    self.close(net, local_port, wanted, true);
                    return Err(Trouble::Refused);
                };
                (self.clone(), SocketAddrV4::new(ip, port), lease)
            }
            Route::Upnp {
                control, service, ..
            } => {
                let ip = public(upnp_external(control, service).ok_or(Trouble::Refused)?)?;
                // Asked again each time, since this machine may have been given another address.
                let client = local_towards(control.address).ok_or(Trouble::Silent)?;
                let route = Route::Upnp {
                    control: control.clone(),
                    service,
                    client,
                };
                let port = match upnp_map(control, service, client, local_port, ports, give_up) {
                    Opened::At(port) => port,
                    Opened::Unknown(port) => {
                        route.close(net, local_port, port, true);
                        return Err(Trouble::Refused);
                    }
                    Opened::No => return Err(Trouble::Refused),
                };
                (route, SocketAddrV4::new(ip, port), LEASE)
            }
        };
        Ok(Held {
            route,
            external,
            renew_after: Duration::from_secs(u64::from(lease / 2))
                .clamp(net.renew_min, net.renew_max),
        })
    }

    /// Asks for the mapping to be removed. Nothing more can be done if the router won't. If it is
    /// `doubtful` that the port is still this machine's, the router is asked that first: UPnP lets
    /// anybody remove anybody's. NAT-PMP only ever removes one's own.
    fn close(&self, net: &Net, local_port: u16, external_port: u16, doubtful: bool) {
        match self {
            Route::Pmp(router) => {
                pmp_map(*router, local_port, 0, 0, net.pmp_waits);
            }
            Route::Upnp {
                control,
                service,
                client,
            } => {
                let port = external_port.to_string();
                let arguments = [
                    ("NewRemoteHost", ""),
                    ("NewExternalPort", &port),
                    ("NewProtocol", "UDP"),
                ];
                if doubtful
                    && let Some(Reply::Done(entry)) =
                        soap(control, service, "GetSpecificPortMappingEntry", &arguments)
                    && let Some(owner) = element(&entry, "NewInternalClient")
                    && let Some(inside) = element(&entry, "NewInternalPort")
                    && (owner != client.to_string() || inside != local_port.to_string())
                {
                    return;
                }
                soap(control, service, "DeletePortMapping", &arguments);
            }
        }
    }
}

// ---- NAT-PMP (RFC 6886) ----

/// Sends a request until an answer to it comes. `None` also when the router refuses.
fn pmp_ask(
    router: SocketAddrV4,
    request: &[u8],
    waits: &[Duration],
    accept: impl Fn(&[u8]) -> bool,
) -> Option<Vec<u8>> {
    // Connected, so that nobody but the router is heard.
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect(router).ok()?;
    let operation = request.get(1)? | 0x80;
    let mut buffer = [0; 64];
    for wait in waits {
        socket.send(request).ok()?;
        let deadline = Instant::now() + *wait;
        while let Some(left) = time_left(deadline) {
            socket.set_read_timeout(Some(left)).ok()?;
            match socket.recv(&mut buffer) {
                Ok(length) => {
                    let answer = buffer.get(..length)?;
                    if let [0, op, high, low, ..] = answer
                        && *op == operation
                    {
                        if (*high, *low) != (0, 0) {
                            return None;
                        }
                        if accept(answer) {
                            return Some(answer.to_vec());
                        }
                    }
                }
                Err(error) if is_timeout(&error) => break,
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                // Nothing listens on the port, as the router says at once.
                Err(_) => return None,
            }
        }
    }
    None
}

fn pmp_external(router: SocketAddrV4, waits: &[Duration]) -> Option<Ipv4Addr> {
    let answer = pmp_ask(router, &[0, 0], waits, |answer| answer.len() >= 12)?;
    let ip: [u8; 4] = answer.get(8..12)?.try_into().ok()?;
    Some(ip.into())
}

/// Maps UDP `local_port`, giving the outside port and the seconds granted. A lease of 0 removes it.
fn pmp_map(
    router: SocketAddrV4,
    local_port: u16,
    wanted: u16,
    lease: u32,
    waits: &[Duration],
) -> Option<(u16, u32)> {
    let mut request = vec![0, 1, 0, 0];
    request.extend(local_port.to_be_bytes());
    request.extend(wanted.to_be_bytes());
    request.extend(lease.to_be_bytes());
    let answer = pmp_ask(router, &request, waits, |answer| {
        answer.len() >= 16 && answer.get(8..10) == Some(&local_port.to_be_bytes())
    })?;
    let port = u16::from_be_bytes(answer.get(10..12)?.try_into().ok()?);
    let granted = u32::from_be_bytes(answer.get(12..16)?.try_into().ok()?);
    (port != 0 && granted != 0).then_some((port, granted))
}

fn time_left(deadline: Instant) -> Option<Duration> {
    let left = deadline.saturating_duration_since(Instant::now());
    (!left.is_zero()).then_some(left)
}

fn is_timeout(error: &std::io::Error) -> bool {
    matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
}

// ---- UPnP: finding the router ----

/// Looks for gateways, giving where each describes itself, the one this machine uses first. Its place
/// is kept and its answer waited for, however many others on the network answer sooner.
fn search(net: &Net, give_up: &dyn Fn(Next) -> bool) -> Vec<Url> {
    const TARGETS: [&str; 4] = [
        "urn:schemas-upnp-org:device:InternetGatewayDevice:1",
        "urn:schemas-upnp-org:device:InternetGatewayDevice:2",
        "urn:schemas-upnp-org:service:WANIPConnection:1",
        "urn:schemas-upnp-org:service:WANPPPConnection:1",
    ];
    /// Once the router has answered, how long others are still listened for.
    const LINGER: Duration = Duration::from_millis(300);

    let mut found: Vec<Url> = Vec::new();
    let Ok(socket) = UdpSocket::bind((net.local, 0)) else {
        return found;
    };
    let gateway = net.pmp.map(|router| *router.ip());
    let is_gateway = |url: &Url| Some(url.host()) == gateway;
    let mut buffer = [0; 2048];
    for wait in net.ssdp_waits {
        if give_up(Next::Look) {
            break;
        }
        for (to, target) in net
            .ssdp
            .iter()
            .flat_map(|to| TARGETS.map(|target| (to, target)))
        {
            let request = format!(
                "M-SEARCH * HTTP/1.1\r\nHOST: {SSDP}\r\nMAN: \"ssdp:discover\"\r\nMX: 1\r\nST: {target}\r\n\r\n"
            );
            // One of the ways being closed is no reason not to try the others.
            let _ = socket.send_to(request.as_bytes(), to);
        }
        let mut deadline = Instant::now() + *wait;
        while let Some(left) = time_left(deadline) {
            if socket.set_read_timeout(Some(left)).is_err() {
                return found;
            }
            let (length, from) = match socket.recv_from(&mut buffer) {
                Ok(received) => received,
                Err(error) if is_timeout(&error) => break,
                // Windows reports an earlier send's refusal, or a packet too long, here.
                Err(_) => continue,
            };
            let IpAddr::V4(from) = from.ip() else {
                continue;
            };
            let Some(location) = buffer
                .get(..length)
                .filter(|_| (net.trusted)(from))
                .and_then(location_in)
                .and_then(|text| Url::parse(&text))
                // It may only speak for itself, never point at somebody else.
                .filter(|url| url.host() == from)
            else {
                continue;
            };
            if found.contains(&location) {
                continue;
            }
            if gateway.is_none() || is_gateway(&location) {
                deadline = deadline.min(Instant::now() + LINGER);
            }
            if found.len() == MAX_DEVICES {
                let other = found.iter().position(|url| !is_gateway(url));
                let Some(other) = other.filter(|_| is_gateway(&location)) else {
                    continue;
                };
                found.swap_remove(other);
            }
            found.push(location);
        }
        if !found.is_empty() {
            break;
        }
    }
    found.sort_by_key(|url| !is_gateway(url));
    found
}

/// The LOCATION of an answer to a search.
fn location_in(answer: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(answer);
    let (status, headers) = text.split_once('\n')?;
    if !status.starts_with("HTTP/1.") || status.split_whitespace().nth(1) != Some("200") {
        return None;
    }
    header(headers, "location").map(str::to_owned)
}

fn header<'a>(headers: &'a str, name: &str) -> Option<&'a str> {
    headers.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.trim().eq_ignore_ascii_case(name).then(|| value.trim())
    })
}

/// An http address on a literal IPv4 host. The path is safe to put in a request.
#[derive(Clone, PartialEq)]
struct Url {
    address: SocketAddrV4,
    path: String,
}

impl Url {
    fn parse(text: &str) -> Option<Url> {
        const SCHEME: &str = "http://";
        // Spaces and line ends would let the path write headers of its own.
        if text.len() > MAX_URL || !text.bytes().all(|byte| byte.is_ascii_graphic()) {
            return None;
        }
        if !text.get(..SCHEME.len())?.eq_ignore_ascii_case(SCHEME) {
            return None;
        }
        let rest = text.get(SCHEME.len()..)?;
        let (host, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
        let (host, port) = match host.split_once(':') {
            Some((host, port)) => (host, port.parse().ok().filter(|port| *port != 0)?),
            None => (host, 80),
        };
        let slash = if path.starts_with('/') { "" } else { "/" };
        Some(Url {
            address: SocketAddrV4::new(host.parse().ok()?, port),
            path: format!("{slash}{path}"),
        })
    }

    fn host(&self) -> Ipv4Addr {
        *self.address.ip()
    }

    /// An address found in a document of this one, as long as it stays on the same host.
    fn join(&self, reference: &str) -> Option<Url> {
        let directory = self.path.split(['?', '#']).next()?.rsplit_once('/')?.0;
        let url = if reference.contains("://") {
            Url::parse(reference)?
        } else if reference.starts_with('/') {
            Url::parse(&format!("http://{}{reference}", self.address))?
        } else {
            Url::parse(&format!("http://{}{directory}/{reference}", self.address))?
        };
        (url.host() == self.host()).then_some(url)
    }
}

/// The port-mapping services a device offers, and where each is controlled.
fn describe(location: &Url) -> Vec<(Url, &'static str)> {
    let request = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nAccept: text/xml\r\nConnection: close\r\n\r\n",
        location.path, location.address
    );
    match http(location.address, request.as_bytes(), HTTP_TIME) {
        Some((200, body)) => services_in(location, &String::from_utf8_lossy(&body)),
        _ => Vec::new(),
    }
}

fn services_in(location: &Url, description: &str) -> Vec<(Url, &'static str)> {
    let elements = elements(description);
    let base = elements
        .iter()
        .find(|(name, _)| *name == "URLBase")
        .and_then(|(_, base)| location.join(base))
        .unwrap_or_else(|| location.clone());
    let mut found = Vec::new();
    let (mut service, mut control) = (None, None);
    for (name, text) in &elements {
        match *name {
            "serviceType" => service = SERVICES.into_iter().find(|known| known == text),
            "controlURL" if !text.is_empty() => control = base.join(text),
            "service" => {
                if let (Some(service), Some(control)) = (service.take(), control.take())
                    && found.len() < MAX_SERVICES
                {
                    found.push((control, service));
                }
            }
            _ => {}
        }
    }
    found
}

// ---- UPnP: talking to it ----

enum Reply {
    Done(Vec<u8>),
    /// The UPnP error code.
    Refused(u32),
}

/// Calls an action of the service. `None` when no sensible answer came.
fn soap(control: &Url, service: &str, action: &str, arguments: &[(&str, &str)]) -> Option<Reply> {
    let arguments: String = arguments
        .iter()
        .map(|(name, value)| format!("<{name}>{}</{name}>", escape(value)))
        .collect();
    let body = format!(
        "<?xml version=\"1.0\"?>\r\n\
         <s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" \
         s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body>\
         <u:{action} xmlns:u=\"{service}\">{arguments}</u:{action}></s:Body></s:Envelope>\r\n"
    );
    let request = format!(
        "POST {} HTTP/1.1\r\nHost: {}\r\nContent-Type: text/xml; charset=\"utf-8\"\r\n\
         Content-Length: {}\r\nSOAPAction: \"{service}#{action}\"\r\nConnection: close\r\n\r\n{body}",
        control.path,
        control.address,
        body.len()
    );
    match http(control.address, request.as_bytes(), HTTP_TIME)? {
        (200, body) => Some(Reply::Done(body)),
        (500, body) => Some(Reply::Refused(element(&body, "errorCode")?.parse().ok()?)),
        _ => None,
    }
}

fn upnp_external(control: &Url, service: &str) -> Option<Ipv4Addr> {
    match soap(control, service, "GetExternalIPAddress", &[])? {
        Reply::Done(body) => element(&body, "NewExternalIPAddress")?.parse().ok(),
        Reply::Refused(_) => None,
    }
}

enum Opened {
    At(u16),
    /// No sensible answer came to opening this one: it may be open or not.
    Unknown(u16),
    No,
}

/// Maps UDP `local_port` of `client` to the first of `ports` that is free.
fn upnp_map(
    control: &Url,
    service: &str,
    client: Ipv4Addr,
    local_port: u16,
    ports: &[u16],
    give_up: &dyn Fn(Next) -> bool,
) -> Opened {
    const NOT_AUTHORIZED: u32 = 606;
    const CONFLICT: u32 = 718;
    /// "Action failed", which some routers say of a port that is taken.
    const FAILED: u32 = 501;

    let client = client.to_string();
    let inside = local_port.to_string();
    let mut lease = LEASE.to_string();
    for &port in ports {
        let outside = port.to_string();
        loop {
            if give_up(Next::Open) {
                return Opened::No;
            }
            let arguments = [
                ("NewRemoteHost", ""),
                ("NewExternalPort", &outside),
                ("NewProtocol", "UDP"),
                ("NewInternalPort", &inside),
                ("NewInternalClient", &client),
                ("NewEnabled", "1"),
                ("NewPortMappingDescription", "Oxide"),
                ("NewLeaseDuration", &lease),
            ];
            let Some(reply) = soap(control, service, "AddPortMapping", &arguments) else {
                return Opened::Unknown(port);
            };
            match reply {
                Reply::Done(_) => return Opened::At(port),
                Reply::Refused(CONFLICT) => break,
                Reply::Refused(NOT_AUTHORIZED) => return Opened::No,
                // Some routers only know mappings that last until they are removed. The code for
                // that is 725, but not all of them use it.
                Reply::Refused(_) if lease != "0" => lease = "0".into(),
                Reply::Refused(FAILED) => break,
                Reply::Refused(_) => return Opened::No,
            }
        }
    }
    Opened::No
}

/// How the end of a response's body is told.
enum Framing {
    Length(usize),
    Chunked,
    Close,
}

/// One request and its whole response: the status and the body. A redirect is a status like another.
fn http(to: SocketAddrV4, request: &[u8], time: Duration) -> Option<(u16, Vec<u8>)> {
    let deadline = Instant::now() + time;
    let mut stream = TcpStream::connect_timeout(&to.into(), time).ok()?;
    stream.set_write_timeout(Some(time_left(deadline)?)).ok()?;
    stream.write_all(request).ok()?;

    let mut received = Vec::new();
    let mut head: Option<(u16, usize, Framing)> = None;
    let mut buffer = [0; 4096];
    loop {
        let ended = match time_left(deadline) {
            None => true,
            Some(left) => {
                stream.set_read_timeout(Some(left)).ok()?;
                match stream.read(&mut buffer) {
                    Ok(0) => true,
                    Ok(length) => {
                        if received.len() + length > MAX_RESPONSE {
                            return None;
                        }
                        received.extend_from_slice(buffer.get(..length)?);
                        false
                    }
                    Err(error) if error.kind() == ErrorKind::Interrupted => false,
                    // Routers reset connections they are done with, or forget to close them.
                    Err(_) => true,
                }
            }
        };
        if head.is_none() {
            head = match find(received.get(..received.len().min(MAX_HEAD))?, b"\r\n\r\n") {
                Some(end) => {
                    let (status, framing) = read_head(received.get(..end)?)?;
                    Some((status, end + 4, framing))
                }
                None if ended || received.len() >= MAX_HEAD => return None,
                None => None,
            };
        }
        let Some((status, start, framing)) = &head else {
            continue;
        };
        let body = received.get(*start..)?;
        match framing {
            Framing::Length(length) if body.len() >= *length => {
                return Some((*status, body.get(..*length)?.to_vec()));
            }
            Framing::Chunked if ended || body.ends_with(b"\r\n\r\n") => {
                if let Some(whole) = unchunk(body) {
                    return Some((*status, whole));
                }
            }
            Framing::Close if ended => return Some((*status, body.to_vec())),
            _ => {}
        }
        if ended {
            return None;
        }
    }
}

fn read_head(head: &[u8]) -> Option<(u16, Framing)> {
    let head = String::from_utf8_lossy(head);
    let (status, headers) = head.split_once('\n').unwrap_or((&head, ""));
    if !status.starts_with("HTTP/1.") {
        return None;
    }
    let status = status.split_whitespace().nth(1)?.parse().ok()?;
    let chunked = header(headers, "transfer-encoding")
        .is_some_and(|value| value.eq_ignore_ascii_case("chunked"));
    let framing = if chunked {
        Framing::Chunked
    } else {
        match header(headers, "content-length") {
            Some(length) => Framing::Length(
                length
                    .parse()
                    .ok()
                    .filter(|length| *length <= MAX_RESPONSE)?,
            ),
            None => Framing::Close,
        }
    };
    Some((status, framing))
}

/// Joins a chunked body, if the last chunk is there.
fn unchunk(mut rest: &[u8]) -> Option<Vec<u8>> {
    let mut whole = Vec::new();
    loop {
        let line = find(rest, b"\r\n")?;
        let size = std::str::from_utf8(rest.get(..line)?).ok()?;
        let size = usize::from_str_radix(size.split(';').next()?.trim(), 16).ok()?;
        if size == 0 {
            return Some(whole);
        }
        let start = line + 2;
        let end = start.checked_add(size)?;
        whole.extend_from_slice(rest.get(start..end)?);
        rest = rest.get(end..)?.strip_prefix(b"\r\n")?;
    }
}

fn find(bytes: &[u8], wanted: &[u8]) -> Option<usize> {
    bytes
        .windows(wanted.len())
        .position(|window| window == wanted)
}

// ---- XML, as much of it as routers need ----

/// Every element in the order it ends: its name without prefix, and its text, which is empty for one
/// that holds others. No entities are defined and nothing nests here, so a hostile document costs no
/// more than its length.
fn elements(xml: &str) -> Vec<(&str, String)> {
    let mut found = Vec::new();
    let mut rest = xml;
    // The element just opened, if nothing but text has come since.
    let mut open: Option<&str> = None;
    while let Some((text, after)) = rest.split_once('<') {
        if let Some(comment) = after.strip_prefix("!--") {
            let Some((_, after)) = comment.split_once("-->") else {
                break;
            };
            rest = after;
            continue;
        }
        let Some((tag, after)) = after.split_once('>') else {
            break;
        };
        rest = after;
        if let Some(name) = tag.strip_prefix('/') {
            let name = local_name(name);
            let text = match open.take() {
                Some(opened) if opened == name => unescape(text.trim()),
                _ => String::new(),
            };
            found.push((name, text));
        } else if let Some(tag) = tag.strip_suffix('/') {
            found.push((local_name(tag), String::new()));
            open = None;
        } else {
            open = Some(local_name(tag));
        }
    }
    found
}

fn local_name(tag: &str) -> &str {
    let name = tag.split_whitespace().next().unwrap_or("");
    name.rsplit_once(':').map_or(name, |(_, name)| name)
}

/// The text of the first element of that name.
fn element(xml: &[u8], name: &str) -> Option<String> {
    let xml = String::from_utf8_lossy(xml);
    elements(&xml)
        .into_iter()
        .find(|(found, _)| *found == name)
        .map(|(_, text)| text)
}

fn unescape(text: &str) -> String {
    // The ampersand last, so that what it uncovers is not read again.
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}
