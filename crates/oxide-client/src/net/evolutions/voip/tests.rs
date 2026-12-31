use super::*;
use std::sync::mpsc;

/// The protocol document's own example.
fn offer(host: &str, port: u16) -> Offer {
    Offer::read(&serde_json::json!({
        "sender": "11111111-2222-3333-4444-555555555555",
        "code": "aB3dE6gH",
        "voipIP": host,
        "voipPort": port,
        "compatabilityVersion": 1,
    }))
    .unwrap()
}

fn bytes(hex: &str) -> Vec<u8> {
    let hex: Vec<u8> = hex.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    hex.chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

const AT: DVec3 = DVec3::new(1.5, 64., -2.5);
const TO_RELAY: &str = "11111111222233334444555555555555 0008 6142336445366748
    3ff8000000000000 4050000000000000 c004000000000000";
const FROM_RELAY: &str = "01 11111111222233334444555555555555
    3ff8000000000000 4050000000000000 c004000000000000 480102";

#[test]
fn packets_match_the_protocols_test_vectors() {
    let offer = offer("voice.example.com", 25866);
    assert_eq!(
        offer.packet(TYPE_HEARTBEAT, AT, &[]),
        bytes(&format!("00 {TO_RELAY}"))
    );
    assert_eq!(
        offer.packet(TYPE_VOICE, AT, &[0x48, 1, 2]),
        bytes(&format!("01 {TO_RELAY} 480102"))
    );
    let voice = bytes(FROM_RELAY);
    assert_eq!(voice.len(), 44);
    let heard = Heard {
        speaker: offer.sender,
        at: AT,
        opus: vec![0x48, 1, 2],
    };
    assert_eq!(read(&voice), Some(heard));
    assert_eq!(read(&voice[..HEARD_HEADER]), None, "no Opus packet");
    assert_eq!(read(&[]), None);
    let mut other = voice.clone();
    other[0] = 0;
    assert_eq!(read(&other), None, "another type");
    let mut nowhere = voice;
    nowhere[25..33].copy_from_slice(&f64::NAN.to_be_bytes());
    assert_eq!(read(&nowhere), None);
}

#[test]
fn only_a_usable_offer_of_version_1_is_taken() {
    let good = serde_json::json!({
        "sender": "11111111-2222-3333-4444-555555555555", "code": "aB3dE6gH",
        "voipIP": "voice.example.com", "voipPort": 25866, "compatabilityVersion": 1,
    });
    let read = Offer::read(&good).unwrap();
    assert!(!format!("{read:?}").contains("aB3dE6gH"), "a secret");
    for (key, value) in [
        ("compatabilityVersion", serde_json::json!(3)),
        ("compatabilityVersion", Value::Null),
        ("sender", "1111".into()),
        ("code", "".into()),
        ("voipIP", "".into()),
        ("voipIP", "a b".into()),
        ("voipPort", 0.into()),
        ("voipPort", 65536.into()),
    ] {
        let mut bad = good.clone();
        bad[key] = value;
        assert_eq!(Offer::read(&bad), None, "{key}: {}", bad[key]);
    }
}

#[test]
fn a_voice_fades_evenly_but_for_the_party() {
    assert_eq!(gain(0., false), 1.);
    assert_eq!(gain(64., false), 0.5);
    assert_eq!(gain(500., false), 0.);
    assert_eq!(gain(500., true), 1.);
}

/// A session against a relay that stands in for the server's.
#[test]
fn a_session_registers_sends_and_hears() {
    let relay = UdpSocket::bind("127.0.0.1:0").unwrap();
    relay
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let offer = offer("127.0.0.1", relay.local_addr().unwrap().port());
    let (sender, heard) = mpsc::channel();
    let session = Relay::open(offer.clone(), AT, move |voice| {
        let _ = sender.send(voice);
    })
    .unwrap();

    let mut datagram = [0; 256];
    let (length, client) = relay.recv_from(&mut datagram).unwrap();
    assert_eq!(datagram[..length], offer.packet(TYPE_HEARTBEAT, AT, &[]));

    let moved = AT + DVec3::X;
    session.set_position(moved);
    session.set_position(DVec3::NAN);
    // The first heartbeat may come before the session has its socket to send on.
    let deadline = Instant::now() + Duration::from_secs(5);
    while session.shared.socket.get().is_none() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(1));
    }
    session.send(&[0x48, 1, 2]);
    let (length, from) = relay.recv_from(&mut datagram).unwrap();
    assert_eq!(from, client, "the same socket");
    assert_eq!(
        datagram[..length],
        offer.packet(TYPE_VOICE, moved, &[0x48, 1, 2])
    );

    // This player's own voice, one from elsewhere, one that is no voice, then another player's.
    let own = bytes(FROM_RELAY);
    let mut other = own.clone();
    other[1] = 0x99;
    relay.send_to(&own, client).unwrap();
    UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .send_to(&other, client)
        .unwrap();
    relay.send_to(&own[..20], client).unwrap();
    relay.send_to(&other, client).unwrap();
    let voice = heard.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!((voice.speaker[0], voice.at), (0x99, AT));
    assert!(heard.recv_timeout(Duration::from_millis(100)).is_err());
    assert!(session.is_open());

    drop(session);
    // The session's thread ends, and with it `heard`'s sender.
    assert_eq!(
        heard.recv_timeout(Duration::from_secs(5)),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
}
