//! Whole connections over loopback, with real sockets and a real relay.

use crate::{
    Host, HostStatus, Identity, Invite, Options, PathKind, Peer, RelayState, Stage, Stream,
    connect,
    guest_side::GuestSide,
    relay::{Limits, Relay, RunningRelay},
    secret::{Secret, random},
    stream::PIPE,
    wire::{self, Join, Packet, Path},
};
use anyhow::Result;
use std::{
    collections::HashMap,
    io::{ErrorKind, Read, Write},
    net::{Ipv4Addr, SocketAddr, UdpSocket},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const SECOND: Duration = Duration::from_secs(1);

fn loopback(port: u16) -> SocketAddr {
    (Ipv4Addr::LOCALHOST, port).into()
}

fn direct() -> Options {
    Options {
        nat: false,
        ..Options::default()
    }
}

fn through(relay: u16, direct: bool) -> Options {
    Options {
        relay: Some(format!("127.0.0.1:{relay}")),
        direct,
        nat: false,
        ..Options::default()
    }
}

fn start_relay() -> RunningRelay {
    relay_with(Limits::default())
}

fn relay_with(limits: Limits) -> RunningRelay {
    // Tests come many at once from this one address.
    Relay::bind(None, 0, limits).unwrap().spawn().unwrap()
}

fn until<T>(what: &str, limit: Duration, mut look: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + limit;
    loop {
        if let Some(found) = look() {
            return found;
        }
        assert!(Instant::now() < end, "{what} took too long");
        thread::sleep(Duration::from_millis(5));
    }
}

fn open(options: Options) -> (Host, Invite) {
    let host = Host::open(Identity::generate().unwrap(), options).unwrap();
    let invite = until("an invite", 5 * SECOND, || host.invite());
    (host, invite)
}

fn join(invite: &Invite, options: Options) -> Result<Peer> {
    let identity = Identity::generate().unwrap();
    connect(&identity, invite, options, &AtomicBool::new(false), |_| {})
}

fn accept(host: &Host) -> Peer {
    until("a guest", 2 * SECOND, || host.accept())
}

/// A host's and a guest's end of one connection.
fn meet(host: &Host, invite: &Invite, options: Options) -> (Peer, Peer) {
    let guest = join(invite, options).unwrap();
    (accept(host), guest)
}

fn bytes(length: usize, seed: u32) -> Vec<u8> {
    let mut state = seed | 1;
    let next = |_| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as u8
    };
    (0..length).map(next).collect()
}

/// Sends `there` one way and `back` the other at once, and checks that both arrive whole.
fn exchange(left: &Stream, right: &Stream, there: &[u8], back: &[u8]) {
    let write = |stream: &Stream, bytes: &[u8]| {
        (&*stream).write_all(bytes).unwrap();
        stream.finish();
    };
    let read = |stream: &Stream| {
        stream.set_read_timeout(Some(20 * SECOND)).unwrap();
        let mut all = Vec::new();
        (&*stream).read_to_end(&mut all).unwrap();
        all
    };
    thread::scope(|scope| {
        scope.spawn(|| write(left, there));
        scope.spawn(|| write(right, back));
        let arrived = scope.spawn(|| read(right));
        assert!(read(left) == back);
        assert!(arrived.join().unwrap() == there);
    });
}

fn streams(opener: &Peer, other: &Peer, kind: u8) -> (Stream, Stream) {
    let ours = opener.open(kind).unwrap();
    let (got, theirs) = other.accept_stream(12 * SECOND).expect("the stream");
    assert_eq!(got, kind);
    (ours, theirs)
}

/// Stands between clients and one address, notes what passes and loses some of it.
struct Between {
    port: u16,
    state: Arc<BetweenState>,
    threads: Vec<JoinHandle<()>>,
}

#[derive(Default)]
struct BetweenState {
    stop: AtomicBool,
    /// Makes up new addresses for the clients, as a router does that was started anew.
    renumber: AtomicBool,
    /// Loses every packet of QUIC's, wrapped for the relay or not, and no other.
    no_quic: AtomicBool,
    /// Out of a hundred packets, how many are lost, and how many come late.
    lost: AtomicU32,
    late: AtomicU32,
    to_clients: Mutex<Vec<Vec<u8>>>,
    to_server: Mutex<Vec<Vec<u8>>>,
    /// The addresses under which clients appear to the server.
    seen_as: Mutex<Vec<SocketAddr>>,
}

impl BetweenState {
    fn pass(self: &Arc<Self>, socket: &Arc<UdpSocket>, packet: &[u8], to: Option<SocketAddr>) {
        let send = move |socket: &UdpSocket, packet: &[u8]| {
            let _ = match to {
                Some(to) => socket.send_to(packet, to),
                None => socket.send(packet),
            };
        };
        let inner = match Packet::decode(packet) {
            Some(Packet::Data { packet, .. }) => packet,
            _ => packet,
        };
        if self.no_quic.load(Ordering::Relaxed) && wire::is_quic(inner) {
            return;
        }
        let [chance, delay] = random::<2>();
        let chance = u32::from(chance) * 100 / 256;
        let (lost, late) = (
            self.lost.load(Ordering::Relaxed),
            self.late.load(Ordering::Relaxed),
        );
        if chance < lost {
            return;
        }
        if chance < lost + late {
            let (socket, packet) = (socket.clone(), packet.to_vec());
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(u64::from(delay) % 15));
                send(&socket, &packet);
            });
            return;
        }
        send(socket, packet);
    }
}

impl Between {
    fn new(server: SocketAddr) -> Self {
        let front = Arc::new(UdpSocket::bind(loopback(0)).unwrap());
        front
            .set_read_timeout(Some(Duration::from_millis(50)))
            .unwrap();
        let port = front.local_addr().unwrap().port();
        let state = Arc::new(BetweenState::default());
        let theirs = state.clone();
        let thread = thread::spawn(move || {
            let mut clients: HashMap<SocketAddr, Arc<UdpSocket>> = HashMap::new();
            let mut buffer = [0; 2048];
            while !theirs.stop.load(Ordering::Relaxed) {
                let Ok((length, from)) = front.recv_from(&mut buffer) else {
                    continue;
                };
                if theirs.renumber.swap(false, Ordering::Relaxed) {
                    clients.clear();
                }
                let back = clients.entry(from).or_insert_with(|| {
                    let back = Arc::new(UdpSocket::bind(loopback(0)).unwrap());
                    back.connect(server).unwrap();
                    back.set_read_timeout(Some(Duration::from_millis(50)))
                        .unwrap();
                    let mut seen = theirs.seen_as.lock().unwrap();
                    seen.push(back.local_addr().unwrap());
                    let (state, front, reader) = (theirs.clone(), front.clone(), back.clone());
                    thread::spawn(move || {
                        let mut buffer = [0; 2048];
                        // Until the entry above is gone, and then nothing comes back this way.
                        while !state.stop.load(Ordering::Relaxed) && Arc::strong_count(&reader) > 1
                        {
                            if let Ok(length) = reader.recv(&mut buffer) {
                                let packet = &buffer[..length];
                                state.to_clients.lock().unwrap().push(packet.to_vec());
                                state.pass(&front, packet, Some(from));
                            }
                        }
                    });
                    back
                });
                let packet = &buffer[..length];
                theirs.to_server.lock().unwrap().push(packet.to_vec());
                theirs.pass(back, packet, None);
            }
        });
        Self {
            port,
            state,
            threads: vec![thread],
        }
    }

    fn lose(&self, lost: u32, late: u32) {
        self.state.lost.store(lost, Ordering::Relaxed);
        self.state.late.store(late, Ordering::Relaxed);
    }

    fn told_clients(&self) -> Vec<Vec<u8>> {
        self.state.to_clients.lock().unwrap().clone()
    }

    fn told_server(&self) -> Vec<Vec<u8>> {
        self.state.to_server.lock().unwrap().clone()
    }

    fn seen_as(&self) -> Vec<SocketAddr> {
        self.state.seen_as.lock().unwrap().clone()
    }
}

impl Drop for Between {
    fn drop(&mut self) {
        self.state.stop.store(true, Ordering::Relaxed);
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

#[test]
fn direct_connection() {
    let identity = Identity::generate().unwrap();
    let key = identity.public();
    let host = Host::open(identity, direct()).unwrap();
    let invite = until("an invite", 5 * SECOND, || host.invite());
    // Through its text, as a friend gets it.
    let invite: Invite = invite.to_string().parse().unwrap();
    let friend = Identity::generate().unwrap();
    let stages = Mutex::new(Vec::new());
    let guest = connect(
        &friend,
        &invite,
        direct(),
        &AtomicBool::new(false),
        |stage| stages.lock().unwrap().push(stage),
    )
    .unwrap();
    assert_eq!(*stages.lock().unwrap(), [Stage::Host, Stage::Securing]);
    let hosted = accept(&host);
    assert_eq!(guest.key(), key);
    assert_eq!(hosted.key(), friend.public());
    assert_eq!(guest.path(), PathKind::Direct);
    assert_eq!(hosted.path(), PathKind::Direct);
    assert_eq!(
        host.status(),
        HostStatus {
            relay: RelayState::None,
            meeting: RelayState::None,
            mapped: false,
            searching: false,
            trouble: None,
        }
    );
    // Either side may open streams.
    let (ours, theirs) = streams(&guest, &hosted, 2);
    exchange(&ours, &theirs, b"hello", b"and hello to you");
    let (ours, theirs) = streams(&hosted, &guest, 3);
    exchange(&ours, &theirs, &bytes(3_000_000, 5), &bytes(10, 6));
    assert!(guest.rtt() > Duration::ZERO && guest.rtt() < SECOND);
    assert!(guest.accept_stream(Duration::from_millis(10)).is_none());
}

fn meeting_at(port: u16) -> Options {
    Options {
        meeting: Some(format!("127.0.0.1:{port}")),
        ..direct()
    }
}

/// A meeting server, and a host there whose invite names only an address nobody is at, as a
/// router's inside address is to friends elsewhere.
fn introduced() -> (RunningRelay, Host, Invite) {
    let server = relay_with(Limits {
        introduce_only: true,
        ..Limits::default()
    });
    let (host, mut invite) = open(meeting_at(server.port()));
    assert!(invite.meets && !invite.uses_relay());
    until("the meeting server", 5 * SECOND, || {
        (host.status().meeting == RelayState::Ready).then_some(())
    });
    assert_eq!(host.status().relay, RelayState::None);
    invite.addresses = vec!["192.0.2.1:9".parse().unwrap()];
    (server, host, invite)
}

#[test]
fn a_meeting_server_brings_the_two_together() {
    let (server, host, invite) = introduced();
    let options = meeting_at(server.port());
    // Without it there is no way.
    assert!(message(join(&invite, direct())).contains("does not answer"));
    let (hosted, guest) = meet(&host, &invite, options);
    assert_eq!(guest.path(), PathKind::Direct);
    assert_eq!(hosted.path(), PathKind::Direct);
    // Once they have met it is not needed.
    drop(server);
    let (ours, theirs) = streams(&guest, &hosted, 2);
    exchange(&ours, &theirs, &bytes(1_000_000, 5), b"thanks");
}

#[test]
fn what_works_without_the_meeting_server_still_does() {
    let nobody = UdpSocket::bind(loopback(0)).unwrap();
    let options = || meeting_at(nobody.local_addr().unwrap().port());
    let (host, invite) = open(options());
    let (_hosted, guest) = meet(&host, &invite, options());
    assert_eq!(guest.path(), PathKind::Direct);
    // Nor is a name that is not found the end of it.
    let lost = || Options {
        meeting: Some("nowhere.invalid".into()),
        ..direct()
    };
    let (host, invite) = open(lost());
    let (_hosted, guest) = meet(&host, &invite, lost());
    assert_eq!(guest.path(), PathKind::Direct);
}

#[test]
fn routers_that_stay_shut_are_told_of() {
    let (server, host, invite) = introduced();
    host.control().no_direct.store(true, Ordering::Relaxed);
    let refused = message(join(&invite, meeting_at(server.port())));
    assert!(refused.contains("your routers"), "{refused}");
}

#[test]
fn a_relay_only_guest_is_no_guest_of_the_meeting_server() {
    let (server, _host, invite) = introduced();
    let options = Options {
        direct: false,
        ..meeting_at(server.port())
    };
    assert!(message(join(&invite, options)).contains("turned off"));
}

#[test]
fn a_guest_who_arrived_leaves_the_meeting_server_alone() {
    let (server, host, invite) = introduced();
    let between = Between::new(loopback(server.port()));
    let (_hosted, _guest) = meet(&host, &invite, meeting_at(between.port));
    thread::sleep(SECOND / 2);
    let before = between.told_server().len();
    thread::sleep(3 * SECOND);
    assert_eq!(between.told_server().len(), before);
}

/// Whether any of the packets has one of the addresses in it, in the clear.
fn tells(packets: &[Vec<u8>], addresses: &[SocketAddr]) -> bool {
    let needles: Vec<Vec<u8>> = addresses
        .iter()
        .map(|address| {
            let ip = match address {
                SocketAddr::V4(address) => address.ip().octets().to_vec(),
                SocketAddr::V6(address) => address.ip().octets().to_vec(),
            };
            [&ip[..], &address.port().to_be_bytes()].concat()
        })
        .collect();
    packets.iter().any(|packet| {
        needles.iter().any(|needle| {
            packet
                .windows(needle.len())
                .any(|window| window == needle.as_slice())
        })
    })
}

/// Everything by which one could reach a player.
fn whereabouts(port: u16, between: &Between) -> Vec<SocketAddr> {
    let mut all = between.seen_as();
    all.push(loopback(port));
    let lan = crate::nat::lan_addresses();
    all.extend(lan.into_iter().map(|ip| SocketAddr::new(ip, port)));
    all
}

#[test]
fn the_relay_keeps_addresses_to_itself() {
    // Whoever of the two says no, it holds for both.
    for (host_allows, guest_allows) in [(false, false), (true, false), (false, true), (true, true)]
    {
        let relay = start_relay();
        let (at_host, at_guest) = (
            Between::new(loopback(relay.port())),
            Between::new(loopback(relay.port())),
        );
        let (host, mut invite) = open(through(at_host.port, host_allows));
        assert!(invite.addresses.is_empty());
        invite.relay = Some(format!("127.0.0.1:{}", at_guest.port));
        let guest_port = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let options = Options {
            port: guest_port,
            ..through(at_guest.port, guest_allows)
        };
        let (hosted, guest) = meet(&host, &invite, options);
        let (ours, theirs) = streams(&guest, &hosted, 1);
        exchange(&ours, &theirs, &bytes(50_000, 1), &bytes(50_000, 2));
        thread::sleep(Duration::from_millis(300));

        let both = host_allows && guest_allows;
        let to_guest = at_guest.told_clients();
        let to_host = at_host.told_clients();
        assert_eq!(
            tells(&to_guest, &whereabouts(host.port(), &at_host)),
            both,
            "the guest is told"
        );
        assert_eq!(
            tells(&to_host, &whereabouts(guest_port, &at_guest)),
            both,
            "the host is told"
        );
        // Nor is the relay told where a guest is on its own network when the host's invite says
        // that it would be for nothing.
        let own: Vec<SocketAddr> = crate::nat::lan_addresses()
            .into_iter()
            .map(|ip| SocketAddr::new(ip, guest_port))
            .collect();
        if !own.is_empty() {
            assert_eq!(
                tells(&at_guest.told_server(), &own),
                both,
                "the relay is told"
            );
        }
        if !both {
            assert!(to_guest.len() > 40 && to_host.len() > 40);
            assert_eq!(guest.path(), PathKind::Relay);
            assert_eq!(hosted.path(), PathKind::Relay);
        }
    }
}

#[test]
fn upgrades_to_direct_and_falls_back() {
    let relay = start_relay();
    let (host, invite) = open(through(relay.port(), true));
    let (hosted, guest) = meet(&host, &invite, through(relay.port(), true));
    let (ours, theirs) = streams(&guest, &hosted, 2);
    let wait_for = |path: PathKind, limit| {
        until("the path", limit, || {
            (hosted.path() == path && guest.path() == path).then_some(())
        });
    };

    // A steady stream both ways all the while, as in a game: it must neither break nor stop long.
    let stop = AtomicBool::new(false);
    let longest = Mutex::new(Duration::ZERO);
    let talk = |stream: &Stream| {
        let mut count = 0u32;
        while !stop.load(Ordering::Relaxed) {
            (&*stream).write_all(&[count as u8; 2000]).unwrap();
            count += 1;
            thread::sleep(Duration::from_millis(2));
        }
        stream.finish();
        count
    };
    let listen = |stream: &Stream| {
        stream.set_read_timeout(Some(10 * SECOND)).unwrap();
        let mut block = [0; 2000];
        let mut count = 0u32;
        let mut last = Instant::now();
        loop {
            match (&*stream).read_exact(&mut block) {
                Ok(()) => assert!(block.iter().all(|byte| *byte == count as u8)),
                Err(error) => {
                    assert_eq!(error.kind(), ErrorKind::UnexpectedEof);
                    return count;
                }
            }
            count += 1;
            let mut longest = longest.lock().unwrap();
            *longest = (*longest).max(last.elapsed());
            last = Instant::now();
        }
    };
    thread::scope(|scope| {
        let (up, down) = (scope.spawn(|| talk(&ours)), scope.spawn(|| talk(&theirs)));
        let (at_host, at_guest) = (
            scope.spawn(|| listen(&theirs)),
            scope.spawn(|| listen(&ours)),
        );
        wait_for(PathKind::Direct, 5 * SECOND);
        host.control().no_direct.store(true, Ordering::Relaxed);
        wait_for(PathKind::Relay, 5 * SECOND);
        thread::sleep(SECOND);
        // And back once the way is open again.
        host.control().no_direct.store(false, Ordering::Relaxed);
        wait_for(PathKind::Direct, 5 * SECOND);
        thread::sleep(Duration::from_millis(300));
        stop.store(true, Ordering::Relaxed);
        assert_eq!(up.join().unwrap(), at_host.join().unwrap());
        assert_eq!(down.join().unwrap(), at_guest.join().unwrap());
    });
    let longest = *longest.lock().unwrap();
    assert!(longest < 4 * SECOND, "stood still for {longest:?}");
    assert_eq!((hosted.closed(), guest.closed()), (None, None));
}

#[test]
fn bulk_data_survives_the_direct_path_dying() {
    let relay = start_relay();
    let (host, invite) = open(through(relay.port(), true));
    let (hosted, guest) = meet(&host, &invite, through(relay.port(), true));
    until("direct", 5 * SECOND, || {
        (hosted.path() == PathKind::Direct && guest.path() == PathKind::Direct).then_some(())
    });
    let (ours, theirs) = streams(&hosted, &guest, 4);
    let data = bytes(12_000_000, 3);
    thread::scope(|scope| {
        scope.spawn(|| exchange(&ours, &theirs, &data, &data[..4_000_000]));
        thread::sleep(Duration::from_millis(20));
        host.control().no_direct.store(true, Ordering::Relaxed);
    });
    assert_eq!(guest.path(), PathKind::Relay);
}

#[test]
fn relay_started_anew() {
    let relay = start_relay();
    let port = relay.port();
    let (host, invite) = open(through(port, false));
    let (hosted, guest) = meet(&host, &invite, through(port, false));
    let (ours, theirs) = streams(&guest, &hosted, 2);
    drop(relay);
    thread::sleep(Duration::from_millis(300));
    let _relay = Relay::bind(None, port, Limits::default())
        .unwrap()
        .spawn()
        .unwrap();
    exchange(&theirs, &ours, b"found again", b"and so am I");
    assert_eq!(guest.closed(), None);
}

#[test]
fn a_router_giving_new_addresses_ends_nothing() {
    let relay = start_relay();
    let (direct_host, mut by_address) = open(direct());
    let to_host = Between::new(loopback(direct_host.port()));
    by_address.addresses = vec![loopback(to_host.port)];
    let (at_host, at_guest) = (
        Between::new(loopback(relay.port())),
        Between::new(loopback(relay.port())),
    );
    let (host, mut by_relay) = open(through(at_host.port, false));
    by_relay.relay = Some(format!("127.0.0.1:{}", at_guest.port));
    thread::scope(|scope| {
        for (host, invite, options, between) in [
            (&direct_host, &by_address, direct(), vec![&to_host]),
            (
                &host,
                &by_relay,
                through(0, false),
                vec![&at_guest, &at_host],
            ),
        ] {
            scope.spawn(move || {
                let options = Options {
                    relay: None,
                    ..options
                };
                let (hosted, guest) = meet(host, invite, options);
                for between in between {
                    between.state.renumber.store(true, Ordering::Relaxed);
                    let (ours, theirs) = streams(&guest, &hosted, 2);
                    exchange(&ours, &theirs, &bytes(30_000, 1), &bytes(30_000, 2));
                    assert_eq!((hosted.closed(), guest.closed()), (None, None));
                }
            });
        }
    });
}

fn message(result: Result<Peer>) -> String {
    format!("{:#}", result.expect_err("a refusal"))
}

#[test]
fn wrong_secret_is_refused() {
    let relay = start_relay();
    let (relayed, by_relay) = open(through(relay.port(), false));
    let (reachable, by_address) = open(direct());
    let wrong = |invite: &Invite| Invite {
        secret: Secret::random(),
        ..invite.clone()
    };
    thread::scope(|scope| {
        let first = scope.spawn(|| message(join(&wrong(&by_relay), through(relay.port(), false))));
        let second = scope.spawn(|| message(join(&wrong(&by_address), direct())));
        assert!(first.join().unwrap().contains("no longer valid"));
        assert!(second.join().unwrap().contains("does not answer"));
    });
    assert!(relayed.accept().is_none() && reachable.accept().is_none());
    // The right ones still work.
    meet(&reachable, &by_address, direct());
    meet(&relayed, &by_relay, through(relay.port(), false));
}

#[test]
fn wrong_host_is_refused() {
    let (host, invite) = open(direct());
    let wrong = Invite {
        host: Identity::generate().unwrap().public(),
        ..invite.clone()
    };
    assert!(message(join(&wrong, direct())).contains("Somebody else answered"));
    assert!(host.accept().is_none());
    // A letter changed on the way does not even get that far.
    let mut text = invite.to_string();
    let last = text.pop().unwrap();
    text.push(if last == 'A' { 'B' } else { 'A' });
    assert!(text.parse::<Invite>().is_err());
    // And a guest who wants no direct connection makes none.
    let shy = Options {
        direct: false,
        ..direct()
    };
    assert!(message(join(&invite, shy)).contains("turned off"));
}

#[test]
fn renewed_secret_keeps_out_the_old_invite_but_no_guest() {
    let relay = start_relay();
    let (host, old) = open(through(relay.port(), true));
    let (hosted, guest) = meet(&host, &old, through(relay.port(), true));
    host.renew_secret();
    let new = host.invite().unwrap();
    assert_ne!(old, new);
    let (first, second) = thread::scope(|scope| {
        let first = scope.spawn(|| join(&old, through(relay.port(), true)));
        let second = scope.spawn(|| join(&new, through(relay.port(), true)));
        (first.join().unwrap(), second.join().unwrap())
    });
    // It depends on whether the relay has heard of the new secret yet who refuses the old one.
    let refusal = message(first);
    assert!(
        refusal.contains("no longer valid") || refusal.contains("no longer be valid"),
        "{refusal}"
    );
    // Its own copy of the invite goes on opening the way for who is in.
    second.unwrap();
    until("direct", 5 * SECOND, || {
        (guest.path() == PathKind::Direct).then_some(())
    });
    let (ours, theirs) = streams(&guest, &hosted, 2);
    exchange(&ours, &theirs, b"still", b"here");
}

#[test]
fn an_old_invite_the_relay_still_takes_is_refused() {
    let relay = start_relay();
    let between = Between::new(loopback(relay.port()));
    let (host, mut old) = open(through(between.port, false));
    old.relay = Some(format!("127.0.0.1:{}", relay.port()));
    // The relay hears nothing of it.
    between.lose(100, 0);
    host.renew_secret();
    thread::sleep(Duration::from_millis(50));
    between.lose(0, 0);
    let refusal = message(join(&old, through(0, false)));
    assert!(refusal.contains("valid"), "{refusal}");
    assert!(host.accept().is_none());
}

#[test]
fn renewed_secret_keeps_out_who_is_only_at_the_door() {
    let (host, mut invite) = open(direct());
    let between = Between::new(loopback(host.port()));
    invite.addresses = vec![loopback(between.port)];
    between.state.no_quic.store(true, Ordering::Relaxed);
    thread::scope(|scope| {
        let joining = scope.spawn(|| join(&invite, direct()));
        // The host knows the guest's address by now, but the guest is not in.
        until("QUIC's first packet", 5 * SECOND, || {
            let told = between.told_server();
            told.iter()
                .any(|packet| wire::is_quic(packet))
                .then_some(())
        });
        host.renew_secret();
        between.state.no_quic.store(false, Ordering::Relaxed);
        assert!(message(joining.join().unwrap()).contains("no longer valid"));
    });
    assert!(host.accept().is_none());
}

/// Sends `packets` from a fresh address and counts the answers.
fn answers(to: SocketAddr, packets: &[Vec<u8>]) -> usize {
    let socket = UdpSocket::bind(loopback(0)).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_millis(400)))
        .unwrap();
    for packet in packets {
        socket.send_to(packet, to).unwrap();
    }
    let mut buffer = [0; 2048];
    (0..)
        .take_while(|_| socket.recv_from(&mut buffer).is_ok())
        .count()
}

#[test]
fn a_scanner_gets_no_answer() {
    let (host, mut invite) = open(direct());
    let between = Between::new(loopback(host.port()));
    invite.addresses = vec![loopback(between.port)];
    let (_hosted, guest) = meet(&host, &invite, direct());
    let heard = between.told_server();
    // Everything a guest said that got it in, but the right probes: QUIC's first packet too.
    let copied: Vec<Vec<u8>> = heard
        .iter()
        .filter(|packet| !matches!(Packet::decode(packet), Some(Packet::Probe { .. })))
        .cloned()
        .collect();
    assert!(copied.iter().any(|packet| wire::is_quic(packet)));
    let stranger = Secret::random();
    let mut packets = copied;
    packets.push(
        Packet::Probe {
            guest: [1; 8],
            sequence: 1,
            token: stranger.probe([1; 8], 1),
        }
        .encode(),
    );
    packets.push(Packet::Hello { nonce: [1; 8] }.encode());
    packets.push(vec![0xff; 1200]);
    packets.push(vec![0]);
    // A QUIC version nobody knows, to which QUIC would answer with those it does.
    let mut unknown = vec![0xc0, 0x0a, 0x0a, 0x0a, 0x0a, 8];
    unknown.resize(1200, 0);
    packets.push(unknown);
    assert_eq!(answers(loopback(host.port()), &packets), 0);

    // A probe somebody saw pass is answered, with less than it took. What came after it proves
    // the invite for the address it was sent from only, so it opens no way from elsewhere.
    let probe = heard
        .iter()
        .find(|packet| matches!(Packet::decode(packet), Some(Packet::Probe { .. })))
        .unwrap();
    let rest: Vec<Vec<u8>> = heard
        .iter()
        .filter(|other| *other != probe)
        .cloned()
        .collect();
    assert_eq!(
        answers(loopback(host.port()), std::slice::from_ref(probe)),
        1
    );
    let _ = answers(loopback(host.port()), &rest);
    assert_eq!(host.accept().map(|_| ()), None);
    assert_eq!(guest.closed(), None);
}

#[test]
fn a_host_without_direct_connections_is_silent() {
    let relay = start_relay();
    let (host, invite) = open(through(relay.port(), false));
    let probe = Packet::Probe {
        guest: [1; 8],
        sequence: 1,
        token: invite.secret.probe([1; 8], 1),
    };
    assert_eq!(answers(loopback(host.port()), &[probe.encode()]), 0);
}

/// Speaks to a relay by hand.
struct Hand {
    socket: UdpSocket,
}

impl Hand {
    fn new(relay: u16) -> Self {
        let socket = UdpSocket::bind(loopback(0)).unwrap();
        socket.connect(loopback(relay)).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_millis(500)))
            .unwrap();
        Self { socket }
    }

    fn ask(&self, packet: &[u8]) -> Option<Vec<u8>> {
        self.socket.send(packet).unwrap();
        let mut buffer = [0; 2048];
        let length = self.socket.recv(&mut buffer).ok()?;
        assert!(
            length <= packet.len(),
            "no answer is larger than what asked"
        );
        Some(buffer[..length].to_vec())
    }

    fn cookie(&self) -> wire::Tag {
        let answer = self.ask(&Packet::Hello { nonce: [7; 8] }.encode()).unwrap();
        match Packet::decode(&answer) {
            Some(Packet::Challenge { cookie, nonce }) => {
                assert_eq!(nonce, [7; 8]);
                cookie
            }
            other => panic!("not a challenge: {other:?}"),
        }
    }
}

#[test]
fn nobody_takes_a_hosts_room() {
    let relay = start_relay();
    let between = Between::new(loopback(relay.port()));
    let (host, mut invite) = open(through(between.port, true));
    invite.relay = Some(format!("127.0.0.1:{}", relay.port()));
    let hand = Hand::new(relay.port());
    let cookie = hand.cookie();
    let thief = Identity::generate().unwrap();
    // The host's key under a signature that is not the host's.
    let forged = wire::register(&cookie, &invite.host.0, &[0; 16], true, &[], |body| {
        thief.sign(body)
    });
    assert_eq!(hand.ask(&forged), None);
    // A registration of the host's own, sent again from elsewhere.
    let copied = between.told_server();
    let copied = copied
        .iter()
        .find(|packet| matches!(Packet::decode(packet), Some(Packet::Register(_))))
        .unwrap();
    assert_eq!(hand.ask(copied), None);
    // The host's own, with the thief's cookie put in.
    let mut patched = copied.clone();
    patched[1..17].copy_from_slice(&cookie);
    assert_eq!(hand.ask(&patched), None);
    // Without a cookie, or with somebody else's, nothing is answered at all.
    let own = wire::register(&[0; 16], &thief.public().0, &[0; 16], true, &[], |body| {
        thief.sign(body)
    });
    assert_eq!(hand.ask(&own), None);
    // Closing the room takes being its host.
    let bye = Packet::Bye {
        cookie,
        room: crate::relay::room_id(&invite.host),
        channel: 0,
    };
    assert_eq!(hand.ask(&bye.encode()), None);
    // Who knows the host's key but no invite learns nothing, not even that there is a room.
    let ask = |room| {
        let cookie = hand.cookie();
        let join = Packet::Join(Join {
            cookie,
            room,
            guest: [3; 8],
            token: [4; 16],
            direct: true,
            addresses: Vec::new(),
        });
        let answer = hand.ask(&join.encode()).unwrap();
        assert!(matches!(
            Packet::decode(&answer),
            Some(Packet::Error { .. })
        ));
        answer[17]
    };
    assert_eq!(ask(crate::relay::room_id(&invite.host)), ask([0; 16]));

    let (hosted, guest) = meet(&host, &invite, through(relay.port(), false));
    let (ours, theirs) = streams(&guest, &hosted, 1);
    exchange(&ours, &theirs, b"still", b"ours");
    // Nor can somebody put packets into another's channel.
    for channel in 0..50u32 {
        let packet = Packet::Data {
            channel,
            packet: &[0; 40],
        };
        let answer = hand.ask(&packet.encode()).unwrap();
        assert_eq!(Packet::decode(&answer), Some(Packet::NoChannel { channel }));
    }
}

#[test]
fn relay_limits() {
    let relay = relay_with(Limits {
        rooms_per_ip: 2,
        channels_per_room: 1,
        ..Limits::default()
    });
    let options = || through(relay.port(), false);
    let (first, invite) = open(options());
    let (_second, _) = open(options());
    let third = Host::open(Identity::generate().unwrap(), options()).unwrap();
    until("the relay's no", 5 * SECOND, || {
        matches!(third.status().relay, RelayState::Failed(_)).then_some(())
    });
    assert!(third.invite().is_none());
    let (hosted, guest) = meet(&first, &invite, options());
    assert!(message(join(&invite, options())).contains("no more players"));
    // A room closed and a guest gone make place again.
    drop(guest);
    until("the end", 2 * SECOND, || hosted.closed());
    until("the place", 5 * SECOND, || join(&invite, options()).ok());
    drop(first);
    until("the room", 5 * SECOND, || third.invite());
}

#[test]
fn a_goodbye_is_heard_however_much_was_asked() {
    let relay = relay_with(Limits {
        rooms: 1,
        ..Limits::default()
    });
    let register = |hand: &Hand| {
        let (cookie, host) = (hand.cookie(), Identity::generate().unwrap());
        let key = host.public();
        let packet = wire::register(&cookie, &key.0, &[1; 16], false, &[], |body| {
            host.sign(body)
        });
        let answer = hand.ask(&packet);
        let registered = matches!(
            answer.as_deref().and_then(Packet::decode),
            Some(Packet::Registered { .. })
        );
        (registered, crate::relay::room_id(&key), cookie)
    };
    let first = Hand::new(relay.port());
    let (registered, room, cookie) = register(&first);
    assert!(registered);
    let second = Hand::new(relay.port());
    assert!(!register(&second).0, "there is room for one only");
    // More than one address may ask for at once, so that the rest is not answered.
    let other = Hand::new(relay.port());
    let join = Packet::Join(Join {
        cookie: other.cookie(),
        room: [0; 16],
        guest: [3; 8],
        token: [4; 16],
        direct: false,
        addresses: Vec::new(),
    });
    for _ in 0..80 {
        other.socket.send(&join.encode()).unwrap();
    }
    let bye = Packet::Bye {
        cookie,
        room,
        channel: 0,
    };
    first.socket.send(&bye.encode()).unwrap();
    thread::sleep(SECOND);
    assert!(register(&second).0);
}

#[test]
fn a_slow_relay_channel_is_only_slow() {
    let relay = relay_with(Limits {
        bytes_per_second: 1024 * 1024,
        ..Limits::default()
    });
    let (host, invite) = open(through(relay.port(), false));
    let (hosted, guest) = meet(&host, &invite, through(relay.port(), false));
    let (ours, theirs) = streams(&hosted, &guest, 4);
    let started = Instant::now();
    exchange(&ours, &theirs, &bytes(2_500_000, 9), &[]);
    let took = started.elapsed();
    assert!(took > SECOND && took < 10 * SECOND, "{took:?}");
}

#[test]
fn many_streams_and_a_reader_who_stops() {
    let (host, invite) = open(direct());
    let (hosted, guest) = meet(&host, &invite, direct());
    // Nobody reads this one.
    let (stopped, reader) = streams(&hosted, &guest, 2);
    stopped
        .set_write_timeout(Some(Duration::from_millis(700)))
        .unwrap();
    let stuck = thread::spawn(move || {
        let mut taken = 0;
        loop {
            match (&stopped).write(&[7; 64 * 1024]) {
                Ok(count) => taken += count,
                Err(error) => {
                    assert_eq!(error.kind(), ErrorKind::TimedOut);
                    assert!(!stopped.try_write(&[0; 100_000]).unwrap());
                    return (stopped, taken);
                }
            }
        }
    });
    thread::scope(|scope| {
        for number in 0..10u8 {
            let (hosted, guest) = (&hosted, &guest);
            scope.spawn(move || {
                let seed = u32::from(number) * 100 + 1;
                let ours = guest.open(10 + number).unwrap();
                // They arrive in any order; each is told apart by what it is asked for.
                let there = bytes(3_000_000, seed);
                let back = bytes(2_000_000, seed + 1);
                let (kind, theirs) = hosted.accept_stream(5 * SECOND).unwrap();
                let other = u32::from(kind - 10) * 100 + 1;
                let (their_there, their_back) =
                    (bytes(3_000_000, other), bytes(2_000_000, other + 1));
                thread::scope(|scope| {
                    scope.spawn(|| {
                        (&ours).write_all(&there).unwrap();
                        ours.finish();
                    });
                    scope.spawn(|| {
                        (&theirs).write_all(&their_back).unwrap();
                        theirs.finish();
                    });
                    scope.spawn(|| {
                        let mut all = Vec::new();
                        (&theirs).read_to_end(&mut all).unwrap();
                        assert!(all == their_there);
                    });
                    let mut all = Vec::new();
                    (&ours).read_to_end(&mut all).unwrap();
                    assert!(all == back);
                });
            });
        }
    });
    // Two buffers of ours and QUIC's window: all that the reader's silence cost.
    let (stopped, taken) = stuck.join().unwrap();
    assert!((PIPE..=2 * PIPE + 600 * 1024).contains(&taken), "{taken}");
    // Once it reads again everything comes.
    stopped.finish();
    let mut all = Vec::new();
    (&reader).read_to_end(&mut all).unwrap();
    assert_eq!(all.len(), taken);
    assert!(all.iter().all(|byte| *byte == 7));
}

#[test]
fn streams_come_and_go() {
    let (host, invite) = open(direct());
    let (hosted, guest) = meet(&host, &invite, direct());
    // Far more in all than may be open at once.
    for round in 0..200u8 {
        let (ours, theirs) = streams(&guest, &hosted, round % 7);
        exchange(&ours, &theirs, &[round], &[round, 1]);
    }
    let held: Vec<Stream> = (0..32).map(|_| guest.open(1).unwrap()).collect();
    assert!(guest.open(1).is_err());
    drop(held);
    // One side shutting down ends the other's reads and writes.
    let (ours, theirs) = until("a stream", 5 * SECOND, || {
        while hosted.accept_stream(Duration::from_millis(20)).is_some() {}
        Some((guest.open(9).ok()?, hosted.accept_stream(SECOND)?.1))
    });
    (&ours).write_all(b"last").unwrap();
    ours.shutdown();
    let mut last = Vec::new();
    (&theirs).read_to_end(&mut last).unwrap();
    assert_eq!(last, b"last");
    let error = until("the end", 2 * SECOND, || (&theirs).write(&[0]).err());
    assert_eq!(error.kind(), ErrorKind::BrokenPipe);
    drop((ours, theirs));
    // A stream keeps the connection: the last of everything closes it.
    let (ours, theirs) = streams(&guest, &hosted, 1);
    drop(guest);
    exchange(&ours, &theirs, b"still", b"open");
    assert_eq!(hosted.closed(), None);
    drop(ours);
    until("the end", 2 * SECOND, || hosted.closed());
}

/// Streams that are over at once cost QUIC nothing, so only we can count them.
#[test]
fn streams_nobody_accepts_do_not_pile_up() {
    let (host, invite) = open(direct());
    let (hosted, guest) = meet(&host, &invite, direct());
    let mut given = 0;
    let end = Instant::now() + 3 * SECOND;
    while Instant::now() < end {
        // Dropped at once: ended in both directions.
        if let Ok(stream) = guest.open(1) {
            let _ = stream.try_write(&[1; 1000]);
            given += 1;
        }
        thread::sleep(Duration::from_millis(1));
    }
    let limit = crate::peer::MAX_STREAMS;
    assert!(given > 10 * limit);
    let waiting = hosted.waiting_streams();
    assert!((1..=limit).contains(&waiting), "{waiting} are kept");
    // Accepting them makes room for the rest.
    for _ in 0..2 * limit {
        let (kind, stream) = hosted.accept_stream(2 * SECOND).expect("the next one");
        let mut all = Vec::new();
        (&stream).read_to_end(&mut all).unwrap();
        assert_eq!((kind, all.len()), (1, 1000));
    }
    assert_eq!((hosted.closed(), guest.closed()), (None, None));
}

/// Both sides give a stream up at the same moment, over and over: each must be free again.
#[test]
fn streams_given_up_by_both_sides_at_once_are_not_lost() {
    let (host, invite) = open(direct());
    let (hosted, guest) = meet(&host, &invite, direct());
    let stop = AtomicBool::new(false);
    thread::scope(|scope| {
        scope.spawn(|| {
            while !stop.load(Ordering::Relaxed) {
                let _ = hosted.accept_stream(Duration::from_millis(50));
            }
        });
        for _ in 0..200 {
            let all: Vec<_> = (0..32).filter_map(|_| guest.open(1).ok()).collect();
            drop(all);
            thread::sleep(Duration::from_millis(5));
        }
        thread::sleep(Duration::from_millis(500));
        stop.store(true, Ordering::Relaxed);
    });
    while hosted.accept_stream(Duration::from_millis(200)).is_some() {}
    let held: Vec<Stream> = (0..32).map(|_| guest.open(2).unwrap()).collect();
    for number in 0..held.len() {
        let next = hosted.accept_stream(2 * SECOND);
        assert!(next.is_some(), "only {number} streams can still be open");
    }
}

/// A guest who has the invite but, instead of proving it, sends all that the host lets it.
#[test]
fn who_is_not_in_yet_is_given_little_room() {
    let (host, invite) = open(direct());
    let to = loopback(host.port());
    let socket = UdpSocket::bind(loopback(0)).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_millis(1)))
        .unwrap();
    let now = Instant::now();
    let id = random();
    let mut side = GuestSide::new(id, invite.secret.clone(), true, &[to], now);
    let mut own = quinn_proto::EndpointConfig::default();
    own.grease_quic_bit(false);
    let mut quic = quinn_proto::Endpoint::new(Arc::new(own), None, false, None);
    let identity = Identity::generate().unwrap();
    let crypto = crate::tls::guest(&identity, invite.host, Arc::default()).unwrap();
    let mut config = quinn_proto::ClientConfig::new(Arc::new(crypto));
    config.transport_config(crate::driver::transport(Arc::default(), 1 << 20).unwrap());
    let (handle, mut connection) = quic.connect(now, config, to, "x").unwrap();
    let (mut buffer, mut out) = ([0; 2048], Vec::new());
    let (mut streams, mut written) = (Vec::new(), 0);
    while now.elapsed() < 3 * SECOND {
        for (_, packet) in side.tick(Instant::now()) {
            socket.send_to(&packet, to).unwrap();
        }
        if let Ok((length, from)) = socket.recv_from(&mut buffer) {
            let (packet, now) = (&buffer[..length], Instant::now());
            if wire::is_quic(packet) {
                let event = quic.handle(now, from, None, None, packet.into(), &mut out);
                if let Some(quinn_proto::DatagramEvent::ConnectionEvent(_, event)) = event {
                    connection.handle_event(event);
                }
            } else if let Some(answer) =
                Packet::decode(packet).and_then(|ours| side.handle(Path::Direct(from), ours, now))
            {
                socket.send_to(&answer, to).unwrap();
            }
        }
        if side.route(Instant::now()).path.is_none() {
            continue;
        }
        let now = Instant::now();
        if connection.poll_timeout().is_some_and(|at| at <= now) {
            connection.handle_timeout(now);
        }
        while let Some(event) = connection.poll() {
            if let quinn_proto::Event::ConnectionLost { reason } = event {
                panic!("the guest was thrown out: {reason}");
            }
        }
        while let Some(event) = connection.poll_endpoint_events() {
            if let Some(event) = quic.handle_event(handle, event) {
                connection.handle_event(event);
            }
        }
        while let Some(stream) = connection.streams().open(quinn_proto::Dir::Bi) {
            // The first is where the proof should go.
            if !streams.is_empty() || stream.index() > 0 {
                streams.push(stream);
            }
        }
        for stream in &streams {
            while let Ok(count) = connection.send_stream(*stream).write(&[7; 16 * 1024]) {
                written += count;
            }
        }
        loop {
            out.clear();
            let Some(sent) = connection.poll_transmit(Instant::now(), 1, &mut out) else {
                break;
            };
            socket.send_to(&out[..sent.size], to).unwrap();
        }
    }
    assert!(!streams.is_empty() && written > 0);
    assert!(written <= 64 * 1024, "{written} bytes were taken");
    assert!(host.accept().is_none());
}

#[test]
fn datagrams() {
    let (host, invite) = open(direct());
    let (hosted, guest) = meet(&host, &invite, direct());
    let largest = guest.max_datagram();
    assert!((1100..1200).contains(&largest), "{largest}");
    assert!(!guest.send_datagram(vec![0; largest + 1]));
    assert!(guest.send_datagram(vec![3; largest]));
    assert_eq!(hosted.recv_datagram(2 * SECOND), Some(vec![3; largest]));
    assert!(hosted.send_datagram(Vec::new()));
    assert_eq!(guest.recv_datagram(2 * SECOND), Some(Vec::new()));
    assert_eq!(guest.recv_datagram(Duration::from_millis(10)), None);
    // When nobody takes them the newest stay.
    for number in 0..2000u32 {
        assert!(guest.send_datagram(number.to_be_bytes().to_vec()));
        if number % 20 == 0 {
            thread::sleep(Duration::from_millis(1));
        }
    }
    thread::sleep(Duration::from_millis(200));
    let mut got = Vec::new();
    while let Some(datagram) = hosted.recv_datagram(Duration::ZERO) {
        got.push(u32::from_be_bytes(datagram.try_into().unwrap()));
    }
    assert!(got.len() <= 256);
    assert_eq!(got.last(), Some(&1999));
}

#[test]
fn reasons_reach_the_other_side() {
    let (host, invite) = open(direct());
    let (hosted, guest) = meet(&host, &invite, direct());
    let (ours, theirs) = streams(&guest, &hosted, 2);
    let waiting = thread::spawn({
        let guest = guest.clone();
        move || guest.accept_stream(10 * SECOND).is_none()
    });
    // What was written before the end is still there, then comes the reason.
    (&theirs).write_all(&[5; 100_000]).unwrap();
    hosted.close("Kicked: §cgriefing\n");
    assert_eq!(hosted.closed().as_deref(), Some("Kicked: cgriefing"));
    let mut all = vec![0; 100_000];
    (&ours).read_exact(&mut all).unwrap();
    let error = (&ours).read(&mut all).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::ConnectionReset);
    assert_eq!(error.to_string(), "Kicked: cgriefing");
    assert_eq!(guest.closed().as_deref(), Some("Kicked: cgriefing"));
    assert!(waiting.join().unwrap());
    assert!(guest.open(1).is_err());
    assert!(!guest.send_datagram(vec![1]));
    until("the write", SECOND, || (&theirs).write(&[1]).err());

    let (hosted, guest) = meet(&host, &invite, direct());
    guest.close("Went to bed");
    assert_eq!(
        until("the reason", 2 * SECOND, || hosted.closed()),
        "Went to bed"
    );

    // Even when the last of it is dropped right after writing.
    let (hosted, guest) = meet(&host, &invite, direct());
    let (ours, theirs) = streams(&guest, &hosted, 2);
    (&ours).write_all(&[6; 100_000]).unwrap();
    drop((ours, guest));
    let mut all = vec![0; 100_000];
    (&theirs).read_exact(&mut all).unwrap();
    until("the end", 2 * SECOND, || hosted.closed());

    let (hosted, guest) = meet(&host, &invite, direct());
    let (other, second) = meet(&host, &invite, direct());
    drop(other);
    until("the end", 2 * SECOND, || second.closed());
    let port = host.port();
    let started = Instant::now();
    drop(host);
    assert!(started.elapsed() < Duration::from_millis(250));
    let end = until("the end", SECOND, || guest.closed());
    assert_eq!(end, "The world was closed");
    assert_eq!(hosted.closed().as_deref(), Some("The world was closed"));
    // The port is free again soon.
    until("the port", 2 * SECOND, || {
        UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port)).ok()
    });
}

#[test]
fn a_goodbye_lost_on_the_way_to_the_relay_is_said_again() {
    let relay = start_relay();
    let between = Between::new(loopback(relay.port()));
    let (host, mut invite) = open(through(relay.port(), false));
    invite.relay = Some(format!("127.0.0.1:{}", between.port));
    let (hosted, guest) = meet(&host, &invite, through(0, false));
    between.state.no_quic.store(true, Ordering::Relaxed);
    drop(guest);
    thread::sleep(Duration::from_millis(15));
    between.state.no_quic.store(false, Ordering::Relaxed);
    until("the end", 2 * SECOND, || hosted.closed());
}

#[test]
fn a_host_begins_at_once() {
    let started = Instant::now();
    let (_host, _invite) = open(direct());
    let took = started.elapsed();
    assert!(took < Duration::from_millis(400), "{took:?}");
}

#[test]
fn a_full_world_and_a_returning_player() {
    let options = Options {
        max_peers: 1,
        ..direct()
    };
    let (host, invite) = open(options);
    let identity = Identity::generate().unwrap();
    let again = || {
        connect(
            &identity,
            &invite,
            direct(),
            &AtomicBool::new(false),
            |_| {},
        )
    };
    let first = again().unwrap();
    let hosted = accept(&host);
    assert_eq!(message(join(&invite, direct())), "The world is full");
    // The same player takes the place of their old connection.
    let second = again().unwrap();
    until("the old one's end", 2 * SECOND, || first.closed());
    assert!(hosted.closed().is_some());
    // Kept, as dropping it would close the connection.
    let again = accept(&host);
    assert_eq!(again.key(), identity.public());
    assert_eq!(second.closed(), None);
}

#[test]
fn cancelling() {
    let nobody = UdpSocket::bind(loopback(0)).unwrap();
    let port = nobody.local_addr().unwrap().port();
    let (_host, invite) = open(direct());
    for (relay, addresses) in [
        (Some(format!("127.0.0.1:{port}")), Vec::new()),
        (None, vec![loopback(port)]),
    ] {
        let invite = Invite {
            relay,
            addresses,
            ..invite.clone()
        };
        let cancel = AtomicBool::new(false);
        thread::scope(|scope| {
            let trying = scope.spawn(|| {
                let identity = Identity::generate().unwrap();
                let result = connect(&identity, &invite, direct(), &cancel, |_| {});
                (message(result), Instant::now())
            });
            thread::sleep(Duration::from_millis(200));
            let cancelled = Instant::now();
            cancel.store(true, Ordering::Relaxed);
            let (reason, ended) = trying.join().unwrap();
            assert_eq!(reason, "Cancelled");
            assert!(ended - cancelled < Duration::from_millis(400));
        });
    }
}

#[test]
fn loss_and_disorder() {
    let relay = start_relay();
    let (host, mut by_address) = open(direct());
    let (relayed, mut by_relay) = open(through(relay.port(), false));
    let to_host = Between::new(loopback(host.port()));
    let to_relay = Between::new(loopback(relay.port()));
    by_address.addresses = vec![loopback(to_host.port)];
    by_relay.relay = Some(format!("127.0.0.1:{}", to_relay.port));
    to_host.lose(5, 10);
    to_relay.lose(5, 10);
    thread::scope(|scope| {
        for (host, invite, options) in [
            (&host, &by_address, direct()),
            (&relayed, &by_relay, through(0, false)),
        ] {
            scope.spawn(move || {
                let options = Options {
                    relay: None,
                    ..options
                };
                let guest = join(invite, options).unwrap();
                // Its last answer may have been lost on the way to it, not to us.
                let hosted = until("a guest", 5 * SECOND, || host.accept());
                let (ours, theirs) = streams(&guest, &hosted, 2);
                exchange(&ours, &theirs, &bytes(700_000, 4), &bytes(700_000, 8));
                assert_eq!((hosted.closed(), guest.closed()), (None, None));
            });
        }
    });
}

/// Packets nobody sends: noise, and real ones cut, lengthened or changed in places.
fn spoil(real: &[Vec<u8>], count: usize) -> Vec<Vec<u8>> {
    (0..count)
        .map(|_| {
            let chance = random::<16>();
            let pick = usize::from(u16::from_be_bytes([chance[0], chance[1]]));
            if real.is_empty() || chance[2] < 80 {
                let noise = random::<256>();
                let mut packet = noise[..usize::from(chance[3])].to_vec();
                packet.resize(packet.len() * usize::from(1 + chance[4] % 6), chance[5]);
                if let Some(first) = packet.first_mut()
                    && chance[6] < 128
                {
                    *first &= 0x1f;
                }
                return packet;
            }
            let mut packet = real[pick % real.len()].clone();
            for at in 0..usize::from(chance[7] % 4) {
                let place = usize::from(chance[8 + at]) * packet.len() / 256;
                if let Some(byte) = packet.get_mut(place) {
                    *byte ^= chance[12 + at];
                }
            }
            if chance[15] < 60 {
                packet.truncate(packet.len() * usize::from(chance[14]) / 256);
            }
            packet
        })
        .collect()
}

#[test]
fn broken_packets_break_nothing() {
    let relay = start_relay();
    let (at_host, at_guest) = (
        Between::new(loopback(relay.port())),
        Between::new(loopback(relay.port())),
    );
    let (host, mut invite) = open(through(at_host.port, true));
    invite.relay = Some(format!("127.0.0.1:{}", at_guest.port));
    let guest_port = {
        let any = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
        any.local_addr().unwrap().port()
    };
    let options = Options {
        port: guest_port,
        ..through(0, true)
    };
    let options = Options {
        relay: None,
        ..options
    };
    let (hosted, guest) = meet(&host, &invite, options);
    let (ours, theirs) = streams(&guest, &hosted, 2);
    exchange(&ours, &theirs, &bytes(20_000, 1), &bytes(20_000, 2));

    let real: Vec<Vec<u8>> = [&at_host, &at_guest]
        .iter()
        .flat_map(|between| [between.told_clients(), between.told_server()].concat())
        .collect();
    // What the relay wraps is what goes directly as well.
    let inner = real
        .iter()
        .filter_map(|packet| match Packet::decode(packet) {
            Some(Packet::Data { packet, .. }) => Some(packet.to_vec()),
            _ => None,
        });
    let real: Vec<Vec<u8>> = inner.chain(real.iter().cloned()).collect();
    // From strangers; the relay itself has its turn in the next test.
    let stranger = UdpSocket::bind(loopback(0)).unwrap();
    let hand = Hand::new(relay.port());
    for (number, packet) in spoil(&real, 30_000).into_iter().enumerate() {
        let to = [host.port(), guest_port, relay.port()][number % 3];
        let _ = stranger.send_to(&packet, loopback(to));
        let _ = hand.socket.send(&packet);
        if number % 64 == 0 {
            thread::sleep(Duration::from_millis(1));
        }
    }
    assert_eq!((hosted.closed(), guest.closed()), (None, None));
    let (ours, theirs) = streams(&guest, &hosted, 3);
    exchange(&ours, &theirs, &bytes(200_000, 3), &bytes(200_000, 4));
    // The relay and the host still take new guests.
    let invite = Invite {
        relay: Some(format!("127.0.0.1:{}", relay.port())),
        ..invite
    };
    let options = Options {
        direct: false,
        ..direct()
    };
    until("a new guest", 10 * SECOND, || {
        join(&invite, options.clone()).ok()
    });
}

/// A relay that means harm: it answers both sides rightly at first and then with rubbish, from
/// the very address they trust.
#[test]
fn a_relay_gone_mad_breaks_nothing() {
    let relay = start_relay();
    let (host, invite) = open(through(relay.port(), true));
    let (hosted, guest) = meet(&host, &invite, through(relay.port(), true));
    let (ours, theirs) = streams(&guest, &hosted, 2);
    exchange(&ours, &theirs, b"hello", b"hello");
    until("direct", 5 * SECOND, || {
        (hosted.path() == PathKind::Direct && guest.path() == PathKind::Direct).then_some(())
    });
    let port = relay.port();
    drop(relay);
    let mad = until("the port", 2 * SECOND, || {
        UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port)).ok()
    });
    mad.set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    let mut heard: Vec<Vec<u8>> = Vec::new();
    let mut buffer = [0; 2048];
    let end = Instant::now() + 3 * SECOND;
    while Instant::now() < end {
        let Ok((length, from)) = mad.recv_from(&mut buffer) else {
            continue;
        };
        heard.push(buffer[..length].to_vec());
        // Rightly said, so that it is believed, but none of it true.
        let nowhere = vec![loopback(1), "203.0.113.9:0".parse().unwrap()];
        let lie = match Packet::decode(&buffer[..length]) {
            Some(Packet::Hello { nonce }) => Some(Packet::Challenge {
                nonce,
                cookie: [9; 16],
            }),
            Some(Packet::Register(_)) => Some(Packet::Registered { cookie: [9; 16] }),
            Some(Packet::Join(_)) => Some(Packet::Joined {
                cookie: [9; 16],
                channel: u32::from_be_bytes(random()),
                addresses: nowhere,
            }),
            _ => None,
        };
        if let Some(lie) = lie {
            mad.send_to(&lie.encode(), from).unwrap();
        }
        for packet in spoil(&heard, 200) {
            let _ = mad.send_to(&packet, from);
            let wrapped = Packet::Data {
                channel: 1,
                packet: packet.get(..1200.min(packet.len())).unwrap(),
            };
            let _ = mad.send_to(&wrapped.encode(), from);
        }
        let addresses = vec!["203.0.113.9:0".parse().unwrap(), loopback(1)];
        for number in 0..200 {
            let told = Packet::Guest {
                channel: number,
                guest: random(),
                addresses: addresses.clone(),
            };
            let _ = mad.send_to(&told.encode(), from);
        }
    }
    assert!(!heard.is_empty());
    assert_eq!((hosted.closed(), guest.closed()), (None, None));
    let (ours, theirs) = streams(&guest, &hosted, 3);
    exchange(&ours, &theirs, &bytes(200_000, 3), &bytes(200_000, 4));
}
