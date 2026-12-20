use super::*;
use std::{
    net::TcpListener,
    sync::mpsc::{self, Receiver},
};

/// The key the stand-in server gives its client.
const KEY: u64 = 0x0102_0304_0506_0708;
/// A realtime and a reliable channel of the tests' own.
const TALK: u8 = 0x71;
const NOTE: u8 = 0x72;
const SOON: Duration = Duration::from_secs(5);

/// A frame of channel `kind`.
fn message(kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut bytes = (1 + payload.len() as u32).to_be_bytes().to_vec();
    bytes.push(kind);
    bytes.extend(payload);
    bytes
}

fn ignore(_: &Frame) -> Result<()> {
    Ok(())
}

/// The HydraProtocol plugin's side, as `NetServer` runs it: one connection, and one UDP socket
/// whose probes are sent back while `echo` is set.
struct Server {
    tcp: TcpStream,
    udp: UdpSocket,
    echo: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    /// Where the client's datagrams last came from.
    client: Arc<Mutex<Option<SocketAddr>>>,
    /// The client's datagrams that were not probes.
    datagrams: Receiver<Vec<u8>>,
}

impl Server {
    /// The next message on the connection.
    fn read(&self) -> Result<Frame> {
        channel::read_frame(&mut &self.tcp, channel::MAX_FRAME)?
            .context("the client closed the connection")
    }

    fn send(&self, frame: &[u8]) -> Result<()> {
        (&self.tcp).write_all(frame)?;
        Ok(())
    }

    /// Offers the UDP port and waits for the client to say its probe came back.
    fn offer(&self) -> Result<()> {
        self.send(&channel::server::datagram_offer(
            KEY,
            self.udp.local_addr()?.port(),
        ))?;
        ensure!(
            channel::server::read_datagram_path(&self.read()?)?,
            "the client's first word of the path is that it is down"
        );
        Ok(())
    }

    fn datagram(&self) -> Result<Vec<u8>> {
        Ok(self.datagrams.recv_timeout(SOON)?)
    }

    fn send_datagram(&self, bytes: &[u8]) -> Result<()> {
        let to = (*lock(&self.client)).context("no datagram came from the client yet")?;
        self.udp.send_to(bytes, to)?;
        Ok(())
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Connects a link to a stand-in server that welcomed it; the link's reader runs.
fn connect(channels: Arc<Channels>) -> Result<(Link, Server)> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    let client = thread::spawn(move || Link::connect("127.0.0.1", port, "token", channels));
    let (tcp, _) = listener.accept()?;
    tcp.set_read_timeout(Some(SOON))?;
    let hello = channel::read_frame(&mut &tcp, channel::MAX_FRAME)?.context("no HELLO")?;
    ensure!(channel::server::read_hello(&hello)? == "token", "token");
    (&tcp).write_all(&channel::server::welcome())?;
    let (link, incoming) = client.join().expect("the connecting thread")?;
    let reader = link.clone();
    thread::spawn(move || reader.serve(incoming));

    let udp = UdpSocket::bind("127.0.0.1:0")?;
    let echo = Arc::new(AtomicBool::new(true));
    let stop = Arc::new(AtomicBool::new(false));
    let from_client = Arc::new(Mutex::new(None));
    let (heard, datagrams) = mpsc::channel();
    {
        let (udp, echo, stop, from_client) = (
            udp.try_clone()?,
            echo.clone(),
            stop.clone(),
            from_client.clone(),
        );
        udp.set_read_timeout(Some(Duration::from_millis(50)))?;
        thread::spawn(move || {
            let mut buffer = [0; 2048];
            while !stop.load(Ordering::Relaxed) {
                let Ok((length, from)) = udp.recv_from(&mut buffer) else {
                    continue;
                };
                let datagram = &buffer[..length];
                if length < DATAGRAM_HEADER || datagram[..8] != KEY.to_be_bytes() {
                    continue;
                }
                *lock(&from_client) = Some(from);
                if datagram[8] != channel::DATAGRAM_PROBE {
                    let _ = heard.send(datagram.to_vec());
                } else if echo.load(Ordering::Relaxed) {
                    let _ = udp.send_to(datagram, from);
                }
            }
        });
    }
    Ok((
        link,
        Server {
            tcp,
            udp,
            echo,
            stop,
            client: from_client,
            datagrams,
        },
    ))
}

/// The type and payload of each message a test channel was handed.
type Heard = Receiver<(u8, Vec<u8>)>;

/// Channels that hand what they are sent to the receiver: TALK (realtime, whose handler fails
/// for a payload of 0xEE) and NOTE (reliable), of at most 16 bytes each.
fn test_channels() -> Result<(Arc<Channels>, Heard)> {
    let channels = Arc::new(Channels::default());
    let (got, heard) = mpsc::channel();
    for (id, delivery) in [(TALK, Delivery::Realtime), (NOTE, Delivery::Reliable)] {
        let got = got.clone();
        channels.register(id, delivery, 16, move |frame| {
            ensure!(frame.payload != [0xEE], "a message the handler refuses");
            let _ = got.send((frame.kind, frame.payload.clone()));
            Ok(())
        })?;
    }
    Ok((channels, heard))
}

fn wait_closed(link: &Link) {
    let deadline = Instant::now() + SOON;
    while link.is_open() {
        assert!(Instant::now() < deadline, "the link stayed open");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_channel_is_registered_once_and_within_its_delivery() -> Result<()> {
    let channels = Channels::default();
    for id in [
        channel::HELLO,
        channel::WELCOME,
        channel::DATAGRAM_OFFER,
        channel::DATAGRAM_PATH,
        channel::DATAGRAM_PROBE,
    ] {
        assert!(
            channels
                .register(id, Delivery::Reliable, 8, ignore)
                .is_err(),
            "{id} is the transport's"
        );
    }
    channels.register(TALK, Delivery::Realtime, MAX_REALTIME_PAYLOAD, ignore)?;
    assert!(
        channels
            .register(TALK, Delivery::Reliable, 8, ignore)
            .is_err(),
        "twice"
    );
    // What must fit a datagram cannot be registered larger than one; what need not, can.
    assert!(
        channels
            .register(NOTE, Delivery::Realtime, MAX_REALTIME_PAYLOAD + 1, ignore)
            .is_err()
    );
    channels.register(NOTE, Delivery::Reliable, MAX_REALTIME_PAYLOAD + 1, ignore)?;
    assert!(
        channels
            .register(0x73, Delivery::Reliable, channel::MAX_FRAME, ignore)
            .is_err(),
        "more than a frame holds"
    );
    channels.unregister(TALK);
    channels.register(TALK, Delivery::Reliable, 8, ignore)?;
    Ok(())
}

#[test]
fn a_message_reaches_only_the_channel_that_may_take_it() -> Result<()> {
    let (channels, heard) = test_channels()?;
    let talk = |payload: &[u8]| Frame {
        kind: TALK,
        payload: payload.to_vec(),
    };
    let note = Frame {
        kind: NOTE,
        payload: vec![2],
    };
    // Nobody's channel: a later server's message, skipped either way.
    let later = Frame {
        kind: 0x7F,
        payload: vec![0; 64],
    };
    channels.deliver(&later, false)?;
    channels.deliver(&later, true)?;
    // A realtime channel takes its messages from the connection and from datagrams.
    channels.deliver(&talk(&[1]), false)?;
    channels.deliver(&talk(&[1]), true)?;
    // A reliable one from the connection alone.
    channels.deliver(&note, true)?;
    channels.deliver(&note, false)?;
    assert_eq!(
        heard.try_iter().collect::<Vec<_>>(),
        [(TALK, vec![1]), (TALK, vec![1]), (NOTE, vec![2])]
    );
    assert!(
        channels.deliver(&talk(&[0; 17]), false).is_err(),
        "too long"
    );
    assert!(channels.deliver(&talk(&[0xEE]), false).is_err(), "refused");
    channels.unregister(TALK);
    channels.deliver(&talk(&[1]), false)?;
    assert!(heard.try_recv().is_err(), "a closed channel hears nothing");
    Ok(())
}

/// Until the server offers datagrams and a probe returns, realtime messages share the
/// connection; from then on they are datagrams, and reliable messages stay where they were.
#[test]
fn realtime_messages_move_to_datagrams_once_a_probe_returns() -> Result<()> {
    let (channels, heard) = test_channels()?;
    let (link, server) = connect(channels)?;
    assert!(!link.uses_datagrams());
    assert!(link.send_realtime(message(TALK, &[1])));
    let frame = server.read()?;
    assert_eq!((frame.kind, frame.payload), (TALK, vec![1]));
    server.send(&message(TALK, &[2]))?;
    assert_eq!(heard.recv_timeout(SOON)?, (TALK, vec![2]));

    server.offer()?;
    assert!(link.uses_datagrams());
    assert!(link.send_realtime(message(TALK, &[3])));
    // The key, the type, the payload: no length.
    assert_eq!(server.datagram()?, [1, 2, 3, 4, 5, 6, 7, 8, TALK, 3]);

    // Not this client's key; a channel that is not realtime; one its handler refuses; one too
    // long for its channel; and too few bytes to be anything. All are lost and nothing more.
    server.send_datagram(&channel::datagram(KEY + 1, &message(TALK, &[4])))?;
    server.send_datagram(&channel::datagram(KEY, &message(NOTE, &[5])))?;
    server.send_datagram(&channel::datagram(KEY, &message(TALK, &[0xEE])))?;
    server.send_datagram(&channel::datagram(KEY, &message(TALK, &[0; 17])))?;
    server.send_datagram(&[1, 2, 3])?;
    server.send_datagram(&channel::datagram(KEY, &message(TALK, &[6])))?;
    assert_eq!(heard.recv_timeout(SOON)?, (TALK, vec![6]));
    assert!(link.is_open());

    // What must arrive still travels on the connection, both ways.
    server.send(&message(NOTE, &[7]))?;
    assert_eq!(heard.recv_timeout(SOON)?, (NOTE, vec![7]));
    assert!(link.send(message(NOTE, &[8])));
    let frame = server.read()?;
    assert_eq!((frame.kind, frame.payload), (NOTE, vec![8]));
    assert_eq!(link.realtime_dropped(), 0);
    link.close();
    Ok(())
}

/// Probes that stop coming back take realtime messages to the connection again, and the
/// server is told; when they return, so do the datagrams.
#[test]
fn a_path_that_stops_is_given_up_and_taken_again() -> Result<()> {
    let (channels, _heard) = test_channels()?;
    let (link, server) = connect(channels)?;
    server.offer()?;

    server.echo.store(false, Ordering::Relaxed);
    assert!(
        !channel::server::read_datagram_path(&server.read()?)?,
        "the client says its probes stopped returning"
    );
    assert!(!link.uses_datagrams());
    assert!(link.send_realtime(message(TALK, &[1])));
    let frame = server.read()?;
    assert_eq!((frame.kind, frame.payload), (TALK, vec![1]));

    server.echo.store(true, Ordering::Relaxed);
    assert!(channel::server::read_datagram_path(&server.read()?)?);
    assert!(link.uses_datagrams());
    assert!(link.send_realtime(message(TALK, &[2])));
    assert_eq!(
        server.datagram()?,
        channel::datagram(KEY, &message(TALK, &[2]))
    );
    link.close();
    Ok(())
}

/// A server with no UDP port, or one whose port nothing answers on: voices stay on TCP.
#[test]
fn without_a_path_realtime_messages_stay_on_the_connection() -> Result<()> {
    let (channels, _heard) = test_channels()?;
    let (link, server) = connect(channels)?;
    server.send(&channel::server::datagram_offer(KEY, 0))?;
    // A port that was free a moment ago: probes to it are refused or vanish.
    let closed = UdpSocket::bind("127.0.0.1:0")?.local_addr()?.port();
    server.send(&channel::server::datagram_offer(KEY, closed))?;
    thread::sleep(PROBE_TIMEOUT);
    assert!(!link.uses_datagrams());
    assert!(link.is_open());
    assert!(link.send_realtime(message(TALK, &[1])));
    let frame = server.read()?;
    assert_eq!((frame.kind, frame.payload), (TALK, vec![1]));
    link.close();
    Ok(())
}

#[test]
fn a_server_that_breaks_the_protocol_is_left() -> Result<()> {
    // A message longer than its channel takes.
    let (channels, _heard) = test_channels()?;
    let (link, server) = connect(channels)?;
    server.send(&message(NOTE, &[0; 17]))?;
    wait_closed(&link);
    assert!(!link.send(message(NOTE, &[1])));
    assert!(!link.send_realtime(message(TALK, &[1])));
    assert!(
        channel::read_frame(&mut &server.tcp, channel::MAX_FRAME).is_ok_and(|end| end.is_none()),
        "the server sees the connection end"
    );

    // One its handler refuses, where it must arrive.
    let (channels, _heard) = test_channels()?;
    let (link, server) = connect(channels)?;
    server.send(&message(TALK, &[0xEE]))?;
    wait_closed(&link);

    // A client's own message.
    let (channels, _heard) = test_channels()?;
    let (link, server) = connect(channels)?;
    server.send(&channel::datagram_path(true))?;
    wait_closed(&link);

    // An offer cut short.
    let (channels, _heard) = test_channels()?;
    let (link, server) = connect(channels)?;
    server.send(&message(channel::DATAGRAM_OFFER, &[1, 2, 3]))?;
    wait_closed(&link);
    Ok(())
}

/// The game sends from its own thread: a server that stops reading costs it messages, never
/// time.
#[test]
fn a_server_that_does_not_read_never_holds_a_sender_up() -> Result<()> {
    let (channels, _heard) = test_channels()?;
    let (link, _server) = connect(channels)?;
    // Far more than the connection's buffers hold: at the end the writer is stuck in a write,
    // and has taken nothing from its queue for a while.
    let note = message(NOTE, &[0; 64 * 1024]);
    let mut queued = 0;
    loop {
        while link.send(note.clone()) {
            queued += 1;
            ensure!(queued < 100_000, "nothing ever backed up");
        }
        thread::sleep(Duration::from_millis(100));
        if !link.send(note.clone()) {
            break;
        }
    }
    // Voices wait up to their limit, and then the oldest go.
    let started = Instant::now();
    let talk = message(TALK, &[0; MAX_REALTIME_PAYLOAD]);
    for _ in 0..REALTIME_LIMIT {
        assert!(link.send_realtime(talk.clone()));
    }
    assert!(!link.send_realtime(talk.clone()));
    assert!(!link.send_realtime(talk));
    assert_eq!(link.realtime_dropped(), 2);
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "a sender waited"
    );
    link.close();
    assert!(!link.is_open());
    Ok(())
}
