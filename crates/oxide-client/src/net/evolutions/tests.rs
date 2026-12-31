use super::*;
use crate::protocol::{self, Packet, Version};

/// What a server built on Evolutions Core 1.1.0 (278a9b0) writes with the library's own classes
/// and codecs: HANDSHAKE_INITIATION, CLIENT_PRIVILEGES, PLAYER_LIST and a ping.
pub const SESSION: &[u8] = include_bytes!("session.bin");

fn events() -> (Vec<Event>, i64) {
    let mut read = SESSION;
    let mut events = Vec::new();
    loop {
        match protocol::read_versioned(&mut read, Version::Beta173).unwrap() {
            Packet::Evolutions(event) => events.push(event),
            Packet::ServerPing(time) => {
                assert!(read.is_empty());
                return (events, time);
            }
            other => panic!("{other:?}"),
        }
    }
}

fn handshake() -> Event {
    Event::Handshake {
        server: String::new(),
        features: None,
    }
}

fn privileges(ids: &[(&str, bool)]) -> Event {
    Event::Privileges(ids.iter().map(|&(id, on)| (id.to_owned(), on)).collect())
}

#[test]
fn the_java_librarys_session_is_read() {
    let (events, time) = events();
    assert_eq!(time, 0x0123_4567_89AB_CDEF);
    let mut state = State::default();
    for event in events {
        assert_ne!(event, Event::Unknown);
        state.apply(event);
    }
    assert!(state.active() && state.granted(FLY) && !state.granted("XRAY"));
    // The vanished player is not shown to one who is no staff.
    let list = state.list("hydra_test").unwrap();
    assert_eq!(
        list,
        [
            ListedPlayer {
                name: "Hydra_Test".into(),
                display_name: String::new(),
                flags: FLAG_OXIDE,
                ping: Some(12),
            },
            ListedPlayer {
                name: "Notch".into(),
                display_name: "§4[Admin] §cNotch".into(),
                flags: 0,
                ping: Some(42),
            },
        ]
    );
    // Staff are shown the vanished, whose ping is not known.
    let list = state.list("Notch").unwrap();
    assert_eq!((list.len(), list[2].ping), (3, None));
}

#[test]
fn a_channel_offer_is_read_as_the_plugin_writes_it() {
    // The HydraProtocol plugin's EvolutionsManagerTest has the same text.
    let offer = decode(
        r#"{"protocol":1,"type":"oxide:CHANNEL_OFFER","data":{"host":"play.example.net","port":25569,"version":2,"token":"0123abcd"}}"#,
    );
    let expected = Offer {
        host: "play.example.net".into(),
        port: 25569,
        version: 2,
        token: "0123abcd".into(),
    };
    assert_eq!(offer, Event::ChannelOffer(expected));
    assert!(!format!("{offer:?}").contains("0123abcd"));
}

#[test]
fn unreadable_events_are_passed_over() {
    for json in [
        "",
        "[]",
        "{",
        "null",
        r#"{"type":"PLAYER_LIST","data":{"players":[]}}"#,
        r#"{"protocol":2,"type":"DISCONNECT","data":{}}"#,
        r#"{"protocol":1,"type":"PLAYER_LIST"}"#,
        r#"{"protocol":1,"type":"other:THING","data":{}}"#,
    ] {
        assert_eq!(decode(json), Event::Unknown, "{json}");
    }
    // A missing field has its default, and a player without a name is left out.
    assert_eq!(
        decode(r#"{"protocol":1,"type":"HANDSHAKE_INITIATION"}"#),
        handshake()
    );
    let list = decode(
        r#"{"protocol":1,"type":"PLAYER_LIST","data":{"players":[{"ping":1},3,{"username":"A","ping":99999}]}}"#,
    );
    let Event::PlayerList(players) = list else {
        panic!("{list:?}")
    };
    assert_eq!(players.len(), 1);
    assert_eq!(players[0].listed.ping, Some(u16::MAX));
}

#[test]
fn privileges_merge_and_end_with_the_session() {
    let mut state = State::default();
    state.apply(privileges(&[(FLY, true)]));
    assert!(!state.granted(FLY), "nothing counts before a handshake");
    state.apply(handshake());
    assert!(
        state.active() && !state.granted(FLY),
        "denied until granted"
    );
    state.apply(privileges(&[(FLY, true)]));
    state.apply(privileges(&[(SEE_LIST, true)]));
    assert!(state.granted(FLY) && state.granted(SEE_LIST));
    state.apply(privileges(&[(FLY, false)]));
    assert!(!state.granted(FLY) && state.granted(SEE_LIST));
    state.apply(privileges(&[(DEVELOPER, true)]));
    assert!(state.granted(FLY));
    // A proxy moved the player: the next server starts from nothing.
    state.apply(handshake());
    assert!(state.active() && !state.granted(FLY));
    state.apply(privileges(&[(FLY, true)]));
    state.apply(Event::Disconnect("bye".into()));
    assert!(!state.active() && !state.granted(FLY));
}

#[test]
fn the_list_is_asked_for_once_and_while_it_is_shown() {
    let start = Instant::now();
    let later = start + LIST_REFRESH;
    let mut state = State::default();
    state.apply(handshake());
    assert_eq!(state.request(start), None, "not granted yet");
    state.apply(privileges(&[(SEE_LIST, true)]));
    let request = state.request(start).unwrap();
    assert_eq!(decode(&request), Event::PlayerList(Vec::new()));
    assert_eq!(state.request(later), None, "nobody looks");
    state.show_list();
    assert_eq!(state.request(start), None, "too soon");
    state.show_list();
    assert!(state.request(later).is_some());
    // A server that says it has no list is not asked.
    state.apply(Event::Handshake {
        server: String::new(),
        features: Some(vec!["core:ping".into()]),
    });
    state.apply(privileges(&[(SEE_LIST, true)]));
    assert_eq!(state.request(later), None);
}

#[test]
fn a_shown_name_has_its_rank_once() {
    assert_eq!(shown_name("A", "", "", ""), "");
    assert_eq!(shown_name("A", "A", "&c", ""), "§cA");
    assert_eq!(shown_name("A", "&6[Mod] A", "&6[Mod] ", ""), "§6[Mod] A");
    assert_eq!(shown_name("A", "Nick", "[Mod] ", " &7*"), "[Mod] Nick §7*");
    assert_eq!(shown_name("A", "A & B", "", ""), "A & B");
}

#[test]
fn events_round_trip_and_keep_to_the_limit() {
    let packet = protocol::event(&response()).unwrap();
    // For the Java library to read, when the two are compared.
    if let Some(path) = std::env::var_os("OXIDE_EVOLUTIONS_RESPONSE") {
        std::fs::write(path, &packet).unwrap();
    }
    let units = i32::from_be_bytes(packet[1..5].try_into().unwrap()) as usize;
    assert_eq!((packet[0], packet.len()), (221, 5 + units * 2));
    let read = |packet: &[u8]| protocol::read_versioned(&mut &*packet, Version::Beta173);
    assert!(read(&packet).is_ok());
    assert!(read(&packet[..packet.len() - 1]).is_err(), "cut short");
    for length in [-1, protocol::EVENT_LIMIT as i32 + 1] {
        let mut packet = vec![221];
        packet.extend(length.to_be_bytes());
        assert!(read(&packet).is_err());
    }
    assert!(protocol::event(&"x".repeat(protocol::EVENT_LIMIT + 1)).is_err());
}
