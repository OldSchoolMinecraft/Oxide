use super::{super::channel, *};
use anyhow::Context;
use std::{
    io::Write,
    net::{TcpListener, TcpStream},
    sync::mpsc,
    thread,
    time::Duration,
};

const SOON: Duration = Duration::from_secs(5);

#[test]
fn frames_round_trip() -> Result<()> {
    let bytes = frame(65535, FRAME_END, &[1, 2, 3])?;
    // As VoiceProtocol.java: a message of type 0x32.
    assert_eq!(bytes, [0, 0, 0, 7, 0x32, 0xFF, 0xFF, FRAME_END, 1, 2, 3]);
    let read = channel::read_frame(&mut &bytes[..], channel::MAX_FRAME)?.expect("a frame");
    assert_eq!(
        server::read_frame(&read)?,
        (65535, FRAME_END, vec![1, 2, 3])
    );
    let bytes = server::heard(-4, 7, 0, &[9; 40]);
    let read = channel::read_frame(&mut &bytes[..], channel::MAX_FRAME)?.expect("a frame");
    assert_eq!(
        decode(&read)?,
        Some(Heard {
            entity: -4,
            seq: 7,
            flags: 0,
            opus: vec![9; 40]
        })
    );
    // No empty packets and none over the limit, and the largest fits its channel.
    assert!(frame(1, 0, &[]).is_err());
    assert!(frame(1, 0, &[0; MAX_OPUS + 1]).is_err());
    assert!(server::heard(1, 1, 0, &[0; MAX_OPUS]).len() - 5 <= MAX_PAYLOAD);
    // A frame without a packet is the server's mistake; another kind is not a voice.
    let empty = Frame {
        kind: VOICE,
        payload: vec![0; 7],
    };
    assert!(decode(&empty).is_err());
    let other = Frame {
        kind: 0x40,
        payload: vec![1],
    };
    assert_eq!(decode(&other)?, None);
    // The same bytes as the plugin's `voice.report` vector.
    let bytes = server::report(100, 93);
    assert_eq!(bytes, [0, 0, 0, 5, 0x33, 0, 100, 0, 93]);
    let read = channel::read_frame(&mut &bytes[..], channel::MAX_FRAME)?.expect("a frame");
    assert_eq!(read_report(&read)?, (100, 93));
    Ok(())
}

/// A link to a stand-in server that welcomed it and offers no datagrams, so that voices
/// travel on the connection.
fn connect(channels: &Arc<Channels>) -> Result<(Link, TcpStream)> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    let client = {
        let channels = channels.clone();
        thread::spawn(move || Link::connect("127.0.0.1", port, "token", channels))
    };
    let (server, _) = listener.accept()?;
    server.set_read_timeout(Some(SOON))?;
    let hello = channel::read_frame(&mut &server, channel::MAX_FRAME)?.context("no HELLO")?;
    ensure!(hello.kind == channel::HELLO, "expected HELLO");
    (&server).write_all(&channel::server::welcome())?;
    let (link, incoming) = client.join().expect("the connecting thread")?;
    let reader = link.clone();
    thread::spawn(move || reader.serve(incoming));
    Ok((link, server))
}

/// Voice chat opens its channels on the connection, sends frames and hands on what it hears;
/// closing it closes the channels and leaves the connection open.
#[test]
fn a_link_carries_voices_both_ways() -> Result<()> {
    let channels = Arc::new(Channels::default());
    let (link, server) = connect(&channels)?;
    let (heard_tx, heard) = mpsc::channel();
    let voice = VoiceLink::open(link.clone(), channels.clone(), move |voice| {
        let _ = heard_tx.send(voice);
    })?;
    assert!(voice.is_open());
    assert!(!voice.uses_datagrams());
    assert!(
        VoiceLink::open(link.clone(), channels.clone(), |_| {}).is_err(),
        "voice chat is open once"
    );

    assert!(voice.send(frame(3, 0, &[7; 20])?));
    let sent = channel::read_frame(&mut &server, channel::MAX_FRAME)?.context("no frame")?;
    assert_eq!(server::read_frame(&sent)?, (3, 0, vec![7; 20]));

    (&server).write_all(&server::heard(12, 40, FRAME_END, &[5; 30]))?;
    let said = heard.recv_timeout(SOON)?;
    assert_eq!((said.entity, said.seq, said.flags), (12, 40, FRAME_END));
    assert_eq!(said.opus, vec![5; 30]);

    // Closing voice chat closes its channels: the server's voices are skipped, the handler is
    // gone, and the connection carries on for the game's other messages.
    drop(voice);
    let (read_tx, read) = mpsc::channel();
    channels.register(0x71, Delivery::Reliable, 1, move |_| {
        let _ = read_tx.send(());
        Ok(())
    })?;
    (&server).write_all(&server::heard(12, 41, 0, &[5; 30]))?;
    // Another channel's message after it: once that is read, the voice has been.
    (&server).write_all(&[0, 0, 0, 1, 0x71])?;
    read.recv_timeout(SOON)?;
    assert_eq!(heard.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    assert!(link.send(channel::emote_stop()));
    let next = channel::read_frame(&mut &server, channel::MAX_FRAME)?.context("no frame")?;
    assert_eq!(next.kind, channel::EMOTE_STOP);
    assert!(link.is_open());

    // And it opens again.
    let (heard_tx, heard) = mpsc::channel();
    let _voice = VoiceLink::open(link.clone(), channels, move |voice| {
        let _ = heard_tx.send(voice);
    })?;
    (&server).write_all(&server::heard(12, 42, 0, &[5; 30]))?;
    assert_eq!(heard.recv_timeout(SOON)?.seq, 42);
    link.close();
    Ok(())
}

/// The server's word that this client's frames are being lost counts as frames dropped, which
/// is what lowers the bitrate; the network's ordinary loss does not.
#[test]
fn reported_loss_counts_as_dropped_frames() -> Result<()> {
    let channels = Arc::new(Channels::default());
    let (link, server) = connect(&channels)?;
    let (heard_tx, heard) = mpsc::channel();
    let voice = VoiceLink::open(link.clone(), channels, move |voice| {
        let _ = heard_tx.send(voice);
    })?;
    // Reports and voices come in the order sent here, so a voice heard means the reports
    // before it were read.
    let after = |seq: u16| -> Result<u64> {
        (&server).write_all(&server::heard(1, seq, 0, &[1]))?;
        assert_eq!(heard.recv_timeout(SOON)?.seq, seq);
        Ok(voice.dropped())
    };
    assert_eq!(after(0)?, 0);
    // Five in a hundred is the network's own; nothing is lost when more came than was sent.
    (&server).write_all(&server::report(100, 95))?;
    (&server).write_all(&server::report(100, 120))?;
    assert_eq!(after(1)?, 0);
    (&server).write_all(&server::report(100, 80))?;
    assert_eq!(after(2)?, 20);
    (&server).write_all(&server::report(50, 0))?;
    assert_eq!(after(3)?, 70);
    // A report cut short is the server breaking the protocol.
    (&server).write_all(&[0, 0, 0, 3, VOICE_REPORT, 0, 1])?;
    let deadline = std::time::Instant::now() + SOON;
    while voice.is_open() {
        assert!(std::time::Instant::now() < deadline, "the link stayed open");
        thread::sleep(Duration::from_millis(5));
    }
    assert!(!voice.send(frame(1, 0, &[1])?));
    Ok(())
}
