use super::*;

/// A pipe with Discord's side scripted: what it will say, and what it was told.
struct Scripted {
    replies: std::io::Cursor<Vec<u8>>,
    heard: Vec<u8>,
}

impl Scripted {
    fn saying(frames: &[(u32, &str)]) -> Self {
        let mut replies = Vec::new();
        for &(opcode, payload) in frames {
            write_frame(&mut replies, opcode, payload.as_bytes()).unwrap();
        }
        Self {
            replies: std::io::Cursor::new(replies),
            heard: Vec::new(),
        }
    }
    /// The frames the client wrote, in order.
    fn heard(&self) -> Vec<(u32, serde_json::Value)> {
        let mut read = &self.heard[..];
        let mut frames = Vec::new();
        while !read.is_empty() {
            let (opcode, payload) = read_frame(&mut read).unwrap();
            frames.push((opcode, serde_json::from_slice(&payload).unwrap()));
        }
        frames
    }
}

impl Read for Scripted {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.replies.read(buffer)
    }
}

impl Write for Scripted {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.heard.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn frames_carry_opcode_and_length() {
    let mut bytes = Vec::new();
    write_frame(&mut bytes, FRAME, b"{\"a\":1}").unwrap();
    assert_eq!(&bytes[..8], &[1, 0, 0, 0, 7, 0, 0, 0]);
    let (opcode, payload) = read_frame(&mut &bytes[..]).unwrap();
    assert_eq!((opcode, &payload[..]), (FRAME, &b"{\"a\":1}"[..]));
    // A length no real frame has is refused before anything is allocated for it.
    let mut huge = Vec::new();
    huge.extend_from_slice(&FRAME.to_le_bytes());
    huge.extend_from_slice(&u32::MAX.to_le_bytes());
    assert!(read_frame(&mut &huge[..]).is_err());
    // A frame cut short is an error, not a short read.
    assert!(read_frame(&mut &bytes[..10]).is_err());
}

#[test]
fn handshake_names_the_application() {
    let mut pipe = Scripted::saying(&[(FRAME, r#"{"cmd":"DISPATCH","evt":"READY","data":{}}"#)]);
    handshake(&mut pipe, "123456789012345678").unwrap();
    assert_eq!(
        pipe.heard(),
        [(
            HANDSHAKE,
            serde_json::json!({ "v": 1, "client_id": "123456789012345678" })
        )]
    );
    // An application Discord does not know closes the pipe.
    let mut refused =
        Scripted::saying(&[(CLOSE, r#"{"code":4000,"message":"Invalid Client ID"}"#)]);
    let error = handshake(&mut refused, "123456789012345678").unwrap_err();
    assert!(error.to_string().contains("Invalid Client ID"), "{error}");
}

#[test]
fn activity_is_sent_and_pings_answered() {
    // Discord pings before it answers the command: the ping is answered with its payload.
    let mut pipe = Scripted::saying(&[
        (PING, r#"{"n":7}"#),
        (FRAME, r#"{"cmd":"SET_ACTIVITY","evt":null,"nonce":"3"}"#),
    ]);
    let activity = Activity {
        details: "Playing singleplayer".into(),
        state: "New World".into(),
        start: 1_800_000_000,
    };
    send_activity(&mut pipe, Some(&activity), 3).unwrap();
    let heard = pipe.heard();
    assert_eq!(heard.len(), 2);
    let (opcode, command) = &heard[0];
    assert_eq!(*opcode, FRAME);
    assert_eq!(command["cmd"], "SET_ACTIVITY");
    assert_eq!(command["nonce"], "3");
    assert_eq!(command["args"]["pid"], std::process::id());
    let shown = &command["args"]["activity"];
    assert_eq!(shown["details"], "Playing singleplayer");
    assert_eq!(shown["state"], "New World");
    assert_eq!(shown["timestamps"]["start"], 1_800_000_000_u64);
    assert_eq!(shown["buttons"][0]["label"], "Get Oxide");
    // The picture is named by its key among the application's art assets.
    assert_eq!(shown["assets"]["large_image"], "oxide");
    assert_eq!(heard[1], (PONG, serde_json::json!({ "n": 7 })));
    // A pipe that ends mid-answer is an error, so the thread looks for Discord again.
    let mut gone = Scripted::saying(&[]);
    assert!(send_activity(&mut gone, Some(&activity), 4).is_err());
    assert!(ping(&mut gone).is_err());
    let mut alive = Scripted::saying(&[(PONG, "{}")]);
    ping(&mut alive).unwrap();
}

#[test]
fn clearing_sends_no_activity() {
    let command = activity_command(None, 42, 9);
    assert_eq!(command["args"]["pid"], 42);
    assert!(command["args"]["activity"].is_null());
}

#[test]
fn lines_fit_what_discord_takes() {
    // An empty state is left out rather than sent: Discord refuses a line under two characters.
    let bare = Activity {
        details: "In the menus".into(),
        state: String::new(),
        start: 5,
    };
    let command = activity_command(Some(&bare), 1, 1);
    assert!(command["args"]["activity"].get("state").is_none());
    assert_eq!(line("  x  "), None);
    assert_eq!(line(" ok\n").as_deref(), Some("ok"));
    // 128 UTF-16 units at most, cut between characters.
    assert_eq!(line(&"a".repeat(300)).unwrap().len(), 128);
    let wide = line(&"\u{1F600}".repeat(100)).unwrap();
    assert_eq!(wide.chars().count(), 64);
}

#[test]
fn application_id_must_be_a_snowflake() {
    assert!(valid_id("123456789012345678"));
    assert!(!valid_id(""));
    assert!(!valid_id("12345"));
    assert!(!valid_id("12345678901234567x"));
    // The first usable one wins; blanks and junk are passed over.
    assert_eq!(
        pick_id([
            None,
            Some("  ".into()),
            Some("not an id".into()),
            Some(" 987654321098765432\n".into()),
            Some("123456789012345678".into()),
        ])
        .as_deref(),
        Some("987654321098765432")
    );
    assert_eq!(pick_id([Some(String::new()), None]), None);
    // Oxide's own application is one, so a build with nothing set has a presence to show.
    assert!(valid_id(OXIDE_APPLICATION));
    assert!(valid_id(APPLICATION_ID));
    assert_eq!(
        pick_id([None, Some(APPLICATION_ID.to_owned())]).as_deref(),
        Some(APPLICATION_ID)
    );
}

#[test]
fn activity_names_places_only_when_detailed() {
    let world = Place::Singleplayer {
        world: " My World ",
        nether: true,
        creative: true,
    };
    let plain = Activity::of(world, false, 10);
    assert_eq!(plain.details, "Playing singleplayer");
    assert_eq!(plain.state, "Creative, in the Nether");
    assert_eq!(plain.start, 10);
    assert_eq!(
        Activity::of(world, true, 10).state,
        "My World (Creative, in the Nether)"
    );
    let survival = Place::Singleplayer {
        world: "",
        nether: false,
        creative: false,
    };
    assert_eq!(Activity::of(survival, true, 0).state, "Survival");
    // A server's address is shown only when asked for.
    let server = Place::Multiplayer {
        server: "play.example.net:25565",
    };
    let hidden = Activity::of(server, false, 0);
    assert_eq!(
        (hidden.details.as_str(), hidden.state.as_str()),
        ("Playing multiplayer", "")
    );
    assert_eq!(
        Activity::of(server, true, 0).state,
        "play.example.net:25565"
    );
    assert_eq!(Activity::of(Place::Menus, true, 0).details, "In the menus");
}

/// With Discord running: its pipe opens, and an application it has never heard of is turned
/// away in a frame this client reads. No activity is set.
#[test]
#[ignore = "needs the Discord desktop app running"]
fn running_discord_refuses_unknown_application() {
    let mut pipe = connect().expect("Discord's pipe");
    let error = handshake(&mut pipe, "100000000000000000").unwrap_err();
    println!("Discord answered: {error}");
    assert!(error.to_string().contains("Discord"), "{error}");
}

/// With Discord running: it knows Oxide's own application, and says it is ready for it. No
/// activity is set.
#[test]
#[ignore = "needs the Discord desktop app running"]
fn running_discord_accepts_oxides_application() {
    let mut pipe = connect().expect("Discord's pipe");
    handshake(&mut pipe, OXIDE_APPLICATION).expect("Discord takes Oxide's application");
}

#[test]
fn presence_without_an_application_stays_quiet() {
    // Clearing before anything was shown starts nothing.
    let mut presence = Presence::new();
    presence.set(None);
    assert!(presence.thread.is_none());
    assert!(!presence.needs_application());
}

#[test]
fn presence_says_when_it_has_no_application_and_looks_again() {
    // A presence that finds no application anywhere, as a build that names an empty one
    // and has none in its data folder. (The real lookup would start talking to Discord.)
    let mut presence = Presence::of(|| None);
    assert!(!presence.needs_application());
    let activity = Activity::of(Place::Menus, false, 0);
    // Something to show and nothing to show it as: no thread, and it says so.
    presence.set(Some(activity.clone()));
    assert!(presence.thread.is_none());
    assert!(presence.needs_application());
    // Asked again at once, it does not look again yet, and still says so.
    let looked = presence.unavailable;
    presence.set(Some(activity));
    assert_eq!(presence.unavailable, looked);
    assert!(presence.needs_application());
    // With nothing to show any more, nothing is missing.
    presence.set(None);
    assert!(!presence.needs_application());
}
