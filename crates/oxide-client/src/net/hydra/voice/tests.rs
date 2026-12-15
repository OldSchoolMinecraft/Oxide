use super::*;
use std::{
    net::{TcpListener, TcpStream},
    sync::mpsc,
    time::Duration,
};

#[test]
fn frames_round_trip() -> Result<()> {
    let bytes = frame(65535, FRAME_END, &[1, 2, 3])?;
    let read = channel::read_frame(&mut &bytes[..], MAX_FRAME)?.expect("a frame");
    assert_eq!(
        server::read_frame(&read)?,
        (65535, FRAME_END, vec![1, 2, 3])
    );
    let bytes = server::heard(-4, 7, 0, &[9; 40]);
    let read = channel::read_frame(&mut &bytes[..], MAX_FRAME)?.expect("a frame");
    assert_eq!(
        decode(&read)?,
        Some(Heard {
            entity: -4,
            seq: 7,
            flags: 0,
            opus: vec![9; 40]
        })
    );
    // As VoiceProtocol.java: no empty packets, none over the limit, a hello of one byte.
    assert!(frame(1, 0, &[]).is_err());
    assert!(frame(1, 0, &[0; MAX_OPUS + 1]).is_err());
    assert_eq!(hello(), vec![0, 0, 0, 2, HELLO, VOICE_VERSION]);
    // A frame without a packet is the server's mistake; another kind is a later server's.
    let empty = Frame {
        kind: FRAME,
        payload: vec![0; 7],
    };
    assert!(decode(&empty).is_err());
    let later = Frame {
        kind: 0x40,
        payload: vec![1],
    };
    assert_eq!(decode(&later)?, None);
    Ok(())
}

/// The link opens a weighted stream, says hello, sends frames and hands on what it hears; a
/// writer that cannot keep up drops the oldest.
#[test]
fn a_link_carries_voices_both_ways() -> Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = listener.local_addr()?;
    let server = std::thread::spawn(move || -> Result<(Multiplexer, VirtualStream)> {
        let (socket, _) = listener.accept()?;
        let mux = Multiplexer::new(socket)?;
        let stream = mux
            .accept_stream_timeout(Duration::from_secs(5))?
            .context("no voice stream")?;
        stream.set_read_timeout(Some(Duration::from_secs(5)));
        let hello = channel::read_frame(&mut &stream, MAX_FRAME)?.context("no hello")?;
        ensure!(
            hello.kind == HELLO && hello.payload == [VOICE_VERSION],
            "hello"
        );
        Ok((mux, stream))
    });
    let client = Multiplexer::new(TcpStream::connect(address)?)?;
    let (heard_tx, heard_rx) = mpsc::channel();
    let link = VoiceLink::open(&client, move |voice| {
        let _ = heard_tx.send(voice);
    })?;
    let (_server_mux, stream) = server.join().expect("server thread")?;
    assert!(link.is_open());

    assert!(link.send(frame(3, 0, &[7; 20])?));
    let sent = channel::read_frame(&mut &stream, MAX_FRAME)?.context("no frame")?;
    assert_eq!(server::read_frame(&sent)?, (3, 0, vec![7; 20]));

    (&stream).write_all(&server::heard(12, 40, FRAME_END, &[5; 30]))?;
    (&stream).flush()?;
    let voice = heard_rx.recv_timeout(Duration::from_secs(5))?;
    assert_eq!((voice.entity, voice.seq, voice.flags), (12, 40, FRAME_END));
    assert_eq!(voice.opus, vec![5; 30]);

    // Dropping the link closes its stream; the server sees the end.
    drop(link);
    let mut buf = [0; 1];
    let mut end = &stream;
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        match end.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => assert!(std::time::Instant::now() < deadline),
        }
    }
    Ok(())
}
