use super::*;

fn classic_walk() -> ClientStatus<'static> {
    ClientStatus {
        classic_walk: true,
        ..Default::default()
    }
}

/// The same byte vectors `ChannelTest.framesRoundTrip` checks on the plugin's side.
#[test]
fn frames_match_the_plugin() -> Result<()> {
    assert_eq!(hello("ab")?, [0, 0, 0, 5, 0x01, 0, 2, b'a', b'b']);
    assert_eq!(server::emote_stopped(7), [0, 0, 0, 5, 0x11, 0, 0, 0, 7]);
    assert_eq!(emote_stop(), [0, 0, 0, 1, 0x11]);
    assert_eq!(server::welcome(), [0, 0, 0, 1, 0x02]);
    assert_eq!(
        client_status("Oxide", "1.0", classic_walk())?,
        [
            0, 0, 0, 19, 0x03, 0, 5, b'O', b'x', b'i', b'd', b'e', 0, 3, b'1', b'.', b'0', 0, 0, 0,
            5, 0, 0
        ]
    );
    // A young pet number 5, called Bo, beside a player who walks classic: 0x0503, and
    // 0x0507 from this client, which says it is Oxide (`FLAG_OXIDE`).
    let status = ClientStatus {
        classic_walk: true,
        pet: 5,
        pet_young: true,
        pet_name: "Bo",
    };
    assert_eq!(
        client_status("Oxide", "1.0", status)?,
        [
            0, 0, 0, 21, 0x03, 0, 5, b'O', b'x', b'i', b'd', b'e', 0, 3, b'1', b'.', b'0', 0, 0, 5,
            7, 0, 2, b'B', b'o'
        ]
    );
    assert_eq!(
        server::player_status(7, 1),
        [0, 0, 0, 11, 0x04, 0, 0, 0, 7, 0, 0, 0, 1, 0, 0]
    );
    assert_eq!(
        server::player_status_named(7, 0x0503, "Bo")?,
        [0, 0, 0, 13, 0x04, 0, 0, 0, 7, 0, 0, 5, 3, 0, 2, b'B', b'o']
    );
    // A pet a block east of its owner and two north, turned a quarter, looking up a little,
    // sitting still.
    let told = Told {
        offset: [32, 0, -64],
        yaw: 64,
        pitch: -3,
        bits: 17,
    };
    assert_eq!(
        pet_state(told),
        [0, 0, 0, 10, 0x05, 0, 32, 0, 0, 0xFF, 0xC0, 64, 0xFD, 17]
    );
    assert_eq!(
        server::pet_state_of(7, told),
        [
            0, 0, 0, 14, 0x05, 0, 0, 0, 7, 0, 32, 0, 0, 0xFF, 0xC0, 64, 0xFD, 17
        ]
    );
    let mut permissions = vec![0, 0, 0, 22, 0x20, 0, 2, 0, 7];
    permissions.extend(b"oxide.a");
    permissions.extend([0, 8]);
    permissions.extend(b"-oxide.b");
    assert_eq!(server::permissions(&["oxide.a", "-oxide.b"])?, permissions);
    Ok(())
}

#[test]
fn status_and_permissions_round_trip() -> Result<()> {
    let bytes = client_status("Oxide", "0.9.1", classic_walk())?;
    let frame = read_frame(&mut &bytes[..], MAX_FRAME)?.expect("a frame");
    assert_eq!(
        server::read_client_status(&frame)?,
        (
            "Oxide".into(),
            "0.9.1".into(),
            FLAG_CLASSIC_WALK | FLAG_OXIDE,
            String::new()
        )
    );
    // Whatever else it says, the client says it is Oxide.
    assert_eq!(ClientStatus::default().flags(), FLAG_OXIDE);
    let pet = |pet, pet_young| ClientStatus {
        classic_walk: false,
        pet,
        pet_young,
        pet_name: "",
    };
    assert_eq!(pet(73, false).flags(), (73 << PET_SHIFT) | FLAG_OXIDE);
    assert_eq!(
        pet(255, true).flags(),
        PET_MASK | FLAG_PET_YOUNG | FLAG_OXIDE
    );
    assert_eq!(pet(0, true).flags(), FLAG_OXIDE, "no pet, none to be young");
    assert!(
        decode(&frame).is_err(),
        "a server never sends CLIENT_STATUS"
    );

    let bytes = server::player_status(-3, FLAG_CLASSIC_WALK | 0x8000_0000);
    let frame = read_frame(&mut &bytes[..], MAX_FRAME)?.expect("a frame");
    assert_eq!(
        decode(&frame)?,
        Some(Event::PlayerStatus {
            entity: -3,
            flags: FLAG_CLASSIC_WALK | 0x8000_0000,
            pet_name: String::new()
        })
    );

    // The server's mark for an Oxide player, as ChannelProtocol.FLAG_OXIDE, in the status it
    // sends of them.
    assert_eq!(FLAG_OXIDE, 4);
    let bytes = server::player_status(12, FLAG_OXIDE | FLAG_CLASSIC_WALK);
    let frame = read_frame(&mut &bytes[..], MAX_FRAME)?.expect("a frame");
    assert_eq!(
        decode(&frame)?,
        Some(Event::PlayerStatus {
            entity: 12,
            flags: FLAG_OXIDE | FLAG_CLASSIC_WALK,
            pet_name: String::new()
        })
    );

    // A pet's name goes both ways as it was typed, color codes and all.
    let named = ClientStatus {
        classic_walk: false,
        pet: 64,
        pet_young: false,
        pet_name: "&6Mr Chönks",
    };
    let bytes = client_status("Oxide", "1", named)?;
    let frame = read_frame(&mut &bytes[..], MAX_FRAME)?.expect("a frame");
    assert_eq!(server::read_client_status(&frame)?.3, "&6Mr Chönks");
    let bytes = server::player_status_named(9, 64 << PET_SHIFT, "&6Mr Chönks")?;
    let frame = read_frame(&mut &bytes[..], MAX_FRAME)?.expect("a frame");
    assert_eq!(
        decode(&frame)?,
        Some(Event::PlayerStatus {
            entity: 9,
            flags: 64 << PET_SHIFT,
            pet_name: "&6Mr Chönks".into()
        })
    );
    // Without a pet no name is sent, and one too long for the message is cut where it fits.
    assert_eq!(ClientStatus { pet: 0, ..named }.sent_pet_name(), "");
    let long = "é".repeat(100);
    let cut = ClientStatus {
        pet_name: &long,
        ..named
    };
    assert_eq!(cut.sent_pet_name(), "é".repeat(64));
    assert!(client_status("Oxide", "1", cut).is_ok());
    // A status from a server that knows of no names ends after the flags.
    let frame = Frame {
        kind: PLAYER_STATUS,
        payload: vec![0, 0, 0, 9, 0, 0, 0x40, 0],
    };
    assert_eq!(
        decode(&frame)?,
        Some(Event::PlayerStatus {
            entity: 9,
            flags: 64 << PET_SHIFT,
            pet_name: String::new()
        })
    );
    // A name longer than a name may be is not one.
    let mut payload = vec![0, 0, 0, 9, 0, 0, 0x40, 0, 0, 129];
    payload.extend([b'a'; 129]);
    let frame = Frame {
        kind: PLAYER_STATUS,
        payload,
    };
    assert!(decode(&frame).is_err());

    let bytes = server::permissions(&["-oxide.staff.vanish", "oxide.staff.*"])?;
    let frame = read_frame(&mut &bytes[..], MAX_FRAME)?.expect("a frame");
    assert_eq!(
        decode(&frame)?,
        Some(Event::Permissions(vec![
            "-oxide.staff.vanish".into(),
            "oxide.staff.*".into()
        ]))
    );
    let bytes = server::permissions(&[])?;
    let frame = read_frame(&mut &bytes[..], MAX_FRAME)?.expect("a frame");
    assert_eq!(decode(&frame)?, Some(Event::Permissions(Vec::new())));

    // A later server may add fields after the ones this client reads.
    let mut frame = Frame {
        kind: PLAYER_STATUS,
        payload: vec![0, 0, 0, 5, 0, 0, 0, 1, 0, 1, b'x', 9, 9],
    };
    assert_eq!(
        decode(&frame)?,
        Some(Event::PlayerStatus {
            entity: 5,
            flags: 1,
            pet_name: "x".into()
        })
    );
    // A count that runs past the frame, and one past the limit, are errors.
    frame = Frame {
        kind: PERMISSIONS,
        payload: vec![0, 2, 0, 1, b'x'],
    };
    assert!(decode(&frame).is_err());
    frame = Frame {
        kind: PERMISSIONS,
        payload: ((MAX_PERMISSIONS + 1) as u16).to_be_bytes().to_vec(),
    };
    assert!(decode(&frame).is_err());
    Ok(())
}

#[test]
fn emotes_round_trip() -> Result<()> {
    let clip = r#"{"format":1,"name":"Wävé","length":10,"bones":{}}"#;
    let bytes = server::emote_played(42, 1500, "wave", clip)?;
    let frame = read_frame(&mut &bytes[..], MAX_FRAME)?.expect("a frame");
    assert_eq!(
        decode(&frame)?,
        Some(Event::EmotePlayed {
            entity: 42,
            elapsed: Duration::from_millis(1500),
            id: "wave".into(),
            clip: clip.into(),
        })
    );
    let bytes = emote_play("wave", clip)?;
    let frame = read_frame(&mut &bytes[..], MAX_FRAME)?.expect("a frame");
    assert_eq!(
        server::read_emote_play(&frame)?,
        ("wave".into(), clip.into())
    );
    let bytes = server::emote_stopped(-3);
    let frame = read_frame(&mut &bytes[..], MAX_FRAME)?.expect("a frame");
    assert_eq!(decode(&frame)?, Some(Event::EmoteStopped { entity: -3 }));
    Ok(())
}

#[test]
fn stream_of_frames_ends_cleanly() -> Result<()> {
    let mut bytes = server::welcome();
    bytes.extend(server::emote_stopped(1));
    let mut read = &bytes[..];
    assert_eq!(read_frame(&mut read, MAX_FRAME)?.unwrap().kind, WELCOME);
    assert_eq!(read_frame(&mut read, MAX_FRAME)?.unwrap().kind, EMOTE_STOP);
    assert!(read_frame(&mut read, MAX_FRAME)?.is_none());
    // A frame cut short is an error, not a clean end.
    let cut = &server::emote_stopped(1)[..6];
    assert!(read_frame(&mut &cut[..], MAX_FRAME).is_err());
    assert!(read_frame(&mut &[0u8, 0][..], MAX_FRAME).is_err());
    Ok(())
}

#[test]
fn bad_frames_are_rejected() -> Result<()> {
    assert!(
        read_frame(&mut &[0u8, 0, 0, 0][..], MAX_FRAME).is_err(),
        "empty"
    );
    assert!(
        read_frame(&mut &[0x7f, 0, 0, 0, 0x10][..], MAX_FRAME).is_err(),
        "huge"
    );
    // An EMOTE_PLAY whose clip runs past the frame.
    let frame = Frame {
        kind: EMOTE_PLAY,
        payload: vec![0, 0, 0, 1, 0, 0, 0, 0, 0, 1, b'x', 0, 0, 0x10, 0],
    };
    assert!(decode(&frame).is_err());
    let frame = Frame {
        kind: EMOTE_PLAY,
        payload: [0, 0, 0, 1]
            .into_iter()
            .chain((-1_i32).to_be_bytes())
            .collect(),
    };
    assert!(decode(&frame).is_err(), "negative elapsed");
    // Unknown messages are skipped.
    let frame = Frame {
        kind: 0x7e,
        payload: vec![1, 2, 3],
    };
    assert_eq!(decode(&frame)?, None);
    assert!(emote_play(&"x".repeat(MAX_EMOTE_ID + 1), "{}").is_err());
    assert!(emote_play("x", &" ".repeat(MAX_CLIP + 1)).is_err());
    Ok(())
}

/// Where a pet is goes both ways as it was told. One told further from its owner than the
/// server lets a pet be is not acted on, and half a state is a broken message.
#[test]
fn pet_states_round_trip() -> Result<()> {
    let told = Told {
        offset: [-512, 37, 512],
        yaw: -128,
        pitch: 127,
        bits: 0xFF,
    };
    let frame = |bytes: Vec<u8>| -> Result<Frame> {
        read_frame(&mut &bytes[..], MAX_FRAME)?.context("no frame")
    };
    assert_eq!(server::read_pet_state(&frame(pet_state(told))?)?, told);
    assert_eq!(
        decode(&frame(server::pet_state_of(9, told))?)?,
        Some(Event::PetState { entity: 9, told })
    );
    // A later server's fields after the ones known here are ignored.
    let mut longer = server::pet_state_of(9, told);
    longer[3] += 2;
    longer.extend([7, 7]);
    assert_eq!(
        decode(&frame(longer)?)?,
        Some(Event::PetState { entity: 9, told })
    );
    let beyond = Told {
        offset: [0, 513, 0],
        ..told
    };
    assert_eq!(decode(&frame(server::pet_state_of(9, beyond))?)?, None);
    let mut short = server::pet_state_of(9, told);
    short[3] -= 1;
    short.pop();
    assert!(decode(&frame(short)?).is_err());
    Ok(())
}

/// VOICE_CONFIG and VOICE_STATE as `ChannelProtocol.java` has them; a config of a later
/// version is passed over, and one that may not be heard may not be spoken in either.
#[test]
fn voice_config_and_state_round_trip() -> Result<()> {
    let bytes = server::voice_config(true, true, 48, 24_000);
    let frame = read_frame(&mut &bytes[..], MAX_FRAME)?.expect("a frame");
    assert_eq!(
        decode(&frame)?,
        Some(Event::VoiceConfig(VoiceConfig {
            available: true,
            may_speak: true,
            range: 48,
            max_bitrate: 24_000,
        }))
    );
    let bytes = server::voice_config(false, true, 0, 32_000);
    let frame = read_frame(&mut &bytes[..], MAX_FRAME)?.expect("a frame");
    assert!(matches!(
        decode(&frame)?,
        Some(Event::VoiceConfig(VoiceConfig {
            available: false,
            may_speak: false,
            ..
        }))
    ));
    let mut later = read_frame(
        &mut &server::voice_config(true, true, 48, 24_000)[..],
        MAX_FRAME,
    )?
    .expect("a frame");
    later.payload[0] = VOICE_VERSION + 1;
    assert_eq!(decode(&later)?, None);

    for listening in [true, false] {
        let bytes = voice_state(listening);
        let frame = read_frame(&mut &bytes[..], MAX_FRAME)?.expect("a frame");
        assert_eq!(server::read_voice_state(&frame)?, listening);
        assert!(decode(&frame).is_err(), "a server never sends VOICE_STATE");
    }
    Ok(())
}

/// PLAYER_LIST as the plugin's `ChannelProtocol.playerList` writes it, and no more players
/// than it ever sends.
#[test]
fn player_lists_round_trip() -> Result<()> {
    // One player, "A", on Oxide and of unknown ping: u16 count, string name, string display
    // name, i32 flags, i16 ping.
    let one = vec![ListedPlayer {
        name: "A".into(),
        display_name: String::new(),
        flags: FLAG_OXIDE,
        ping: None,
    }];
    let expected: [u8; 18] = [
        0,
        0,
        0,
        14,
        PLAYER_LIST,
        0,
        1,
        0,
        1,
        b'A',
        0,
        0,
        0,
        0,
        0,
        4,
        0xFF,
        0xFF,
    ];
    assert_eq!(server::player_list(&one)?, expected);
    let players = vec![
        ListedPlayer {
            name: "Alice".into(),
            display_name: String::new(),
            flags: FLAG_OXIDE | FLAG_VOICE,
            ping: Some(42),
        },
        ListedPlayer {
            name: "Bob".into(),
            display_name: "\u{a7}6~Bobby".into(),
            flags: 0,
            ping: None,
        },
    ];
    let bytes = server::player_list(&players)?;
    let frame = read_frame(&mut &bytes[..], MAX_FRAME)?.expect("a frame");
    assert_eq!(decode(&frame)?, Some(Event::PlayerList(players)));
    assert!(decode(&frame)?.is_some_and(|event| match event {
        Event::PlayerList(players) => players[0].oxide() && !players[1].oxide(),
        _ => false,
    }));
    let empty = read_frame(&mut &server::player_list(&[])?[..], MAX_FRAME)?.expect("a frame");
    assert_eq!(decode(&empty)?, Some(Event::PlayerList(Vec::new())));
    let too_many = Writer::new(PLAYER_LIST)
        .short(MAX_LISTED_PLAYERS as u16 + 1)
        .frame();
    let frame = read_frame(&mut &too_many[..], MAX_FRAME)?.expect("a frame");
    assert!(decode(&frame).is_err());
    Ok(())
}

/// The server's PING comes back as it went.
#[test]
fn pings_go_back_as_they_came() -> Result<()> {
    let bytes = Writer::new(PING).int(-12345).frame();
    let frame = read_frame(&mut &bytes[..], MAX_FRAME)?.expect("a frame");
    assert_eq!(decode(&frame)?, Some(Event::Ping(-12345)));
    assert_eq!(ping(-12345), bytes, "the answer is the same frame");
    Ok(())
}

#[test]
fn emote_denied_is_read() -> Result<()> {
    let bytes = server::emote_denied("wave", "Not here.")?;
    let frame = read_frame(&mut &bytes[..], MAX_FRAME)?.expect("a frame");
    assert_eq!(frame.kind, EMOTE_DENIED);
    assert_eq!(
        decode(&frame)?,
        Some(Event::EmoteDenied {
            id: "wave".into(),
            message: "Not here.".into()
        })
    );
    Ok(())
}

/// The same vector `EmoteHashTest` checks on the plugin's side: what decides is the clip's
/// tokens, not how it is laid out.
#[test]
fn emote_fingerprints_match_the_plugin() {
    const EXPECTED: &str = "6469ab72c760d651e13393c9749200490f5975c1c9e89b0c1aa50b73c4f63555";
    let laid_out = "\u{feff}{\r\n  \"name\": \"Big Wave\",\r\n  \"length\": [1, 2]\r\n}\n";
    let packed = "{\"name\":\"Big Wave\",\"length\":[1,2]}";
    assert_eq!(emote_fingerprint(packed), EXPECTED);
    assert_eq!(emote_fingerprint(laid_out), EXPECTED);
    // Escaped quotes do not end a string early.
    assert_ne!(
        emote_fingerprint(r#"{"a":"x\" y"}"#),
        emote_fingerprint(r#"{"a":"x\"y"}"#)
    );
}

/// Writes the fingerprints of the built-in emotes as this client sends them, for the plugin's
/// `builtin-emotes.txt`: `cargo test -- --ignored builtin_emote_fingerprints --nocapture`.
#[test]
#[ignore]
fn builtin_emote_fingerprints() {
    for clip in &crate::emote::Library::built_in().clips {
        println!("{} {}", emote_fingerprint(&clip.source), clip.id);
    }
}

/// The transport's and voice chat's messages, byte for byte as the plugin's
/// `golden/wire-format.txt` records them (`datagram.*` and `voice.*` there).
#[test]
fn transport_messages_match_the_plugin() -> Result<()> {
    use crate::hydra::voice;
    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }
    const KEY: u64 = 0x0102_0304_0506_0708;
    let offer = server::datagram_offer(KEY, 25569);
    assert_eq!(hex(&offer), "0000000b08010203040506070863e1");
    assert_eq!(hex(&datagram_path(true)), "000000020901");
    assert_eq!(hex(&datagram_path(false)), "000000020900");
    // As datagrams: the key, then the message without its length.
    assert_eq!(
        hex(&datagram(KEY, &datagram_probe(7))),
        "01020304050607080a00000007"
    );
    let said = voice::frame(300, voice::FRAME_END, &[1, 2, 3])?;
    assert_eq!(hex(&said), "0000000732012c01010203");
    assert_eq!(
        hex(&datagram(u64::MAX - 1, &said)),
        "fffffffffffffffe32012c01010203"
    );
    assert_eq!(
        hex(&voice::server::heard(0x0A0B_0C0D, 300, 1, &[4, 5, 6, 7])),
        "0000000c320a0b0c0d012c0104050607"
    );
    assert_eq!(hex(&voice::server::report(100, 93)), "00000005330064005d");

    let offer = read_frame(&mut &offer[..], MAX_FRAME)?.expect("a frame");
    assert_eq!(read_datagram_offer(&offer)?, (KEY, 25569));
    let short = Frame {
        kind: DATAGRAM_OFFER,
        payload: vec![0; 9],
    };
    assert!(read_datagram_offer(&short).is_err());
    for kind in [
        HELLO,
        WELCOME,
        DATAGRAM_OFFER,
        DATAGRAM_PATH,
        DATAGRAM_PROBE,
    ] {
        assert!(is_transport_message(kind));
        assert!(!DECODED.contains(&kind));
    }
    assert!(!is_transport_message(voice::frame(1, 0, &[1])?[4]));
    Ok(())
}
