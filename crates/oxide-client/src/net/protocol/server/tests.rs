use super::*;
use crate::protocol;
use std::io::Cursor;

/// Reads the one packet the bytes hold, as the client does.
fn read_back(bytes: &[u8]) -> Packet {
    let mut wire = Cursor::new(bytes);
    let packet = read_packet(&mut wire).unwrap_or_else(|e| panic!("{bytes:?}: {e:#}"));
    assert_eq!(wire.position(), bytes.len() as u64, "{packet:?}");
    packet
}

#[track_caller]
fn assert_reads(bytes: Vec<u8>, expected: Packet) {
    assert_eq!(format!("{:?}", read_back(&bytes)), format!("{expected:?}"));
}

#[track_caller]
fn client(bytes: &[u8]) -> ClientPacket {
    let mut wire = Cursor::new(bytes);
    let packet = read_client_packet(&mut wire).unwrap();
    assert_eq!(wire.position(), bytes.len() as u64, "{packet:?}");
    packet
}

fn refused(bytes: &[u8]) -> bool {
    read_client_packet(&mut Cursor::new(bytes)).is_err()
}

fn stack(id: u16, count: u8, damage: u16) -> Option<ItemStack> {
    Some(ItemStack { id, count, damage })
}

fn lines(lines: [&str; 4]) -> [String; 4] {
    lines.map(str::to_owned)
}

/// One of every packet the client writes.
fn client_samples() -> Vec<Vec<u8>> {
    let pose = Pose {
        feet: DVec3::new(-12.5, 64., 300.25),
        yaw: 45.,
        pitch: -30.,
    };
    let hit = crate::targeting::BlockHit {
        pos: IVec3::new(-3, 127, 9),
        face: 1,
        state: (1, 0),
        bounds: crate::geometry::BoundingBox {
            min: DVec3::ZERO,
            max: DVec3::ONE,
        },
        distance: 1.,
    };
    let mut flying = vec![vec![10, 1]];
    let mut place = protocol::position_with_ground(pose, true).unwrap();
    // Packet 11 is 13 without its look, 12 the look alone.
    let ground = place.pop().unwrap();
    let mut look = vec![12];
    look.extend(place.split_off(33));
    look.push(ground);
    place[0] = 11;
    place.push(ground);
    flying.extend([place, look]);
    let mut input = vec![27];
    for v in [1_f32, -1., 10., 20.] {
        input.extend(v.to_be_bytes());
    }
    input.extend([1, 0]);
    flying.push(input);
    flying.extend([
        vec![0],
        protocol::login("Friend").unwrap(),
        protocol::handshake("Friend").unwrap(),
        protocol::chat("Hello é").unwrap(),
        protocol::use_entity(7, 8, true),
        vec![9, 255],
        protocol::position_with_ground(pose, false).unwrap(),
        protocol::riding(pose, DVec3::new(0.5, 9., -0.25), true).unwrap(),
        protocol::digging(2, IVec3::new(-1, 127, 2), 5).unwrap(),
        protocol::drop_item(),
        protocol::use_item(Some(hit), stack(3, 64, 0)),
        protocol::use_item(None, None),
        protocol::held_slot(8),
        protocol::swing(7),
        vec![19, 0, 0, 0, 7, 1],
        vec![19, 0, 0, 0, 7, 2],
        vec![19, 0, 0, 0, 7, 3],
        vec![101, 4],
        protocol::window_click(4, -999, 1, -5, false, None),
        protocol::window_click(4, 62, 0, 6, true, stack(35, 2, 14)),
        protocol::transaction(4, -5),
        protocol::update_sign(IVec3::new(1, 70, -2), &lines(["a", "", "ccc", "é"])).unwrap(),
        protocol::quit(),
    ]);
    flying
}

#[test]
fn every_client_packet_is_read() {
    use ClientPacket as C;
    let feet = DVec3::new(-12.5, 64., 300.25);
    let look = Some((45., -30.));
    let expected = vec![
        C::Move {
            feet: None,
            look: None,
            on_ground: true,
        },
        C::Move {
            feet: Some(feet),
            look: None,
            on_ground: true,
        },
        C::Move {
            feet: None,
            look,
            on_ground: true,
        },
        C::Input {
            strafe: 1.,
            forward: -1.,
            look: (20., 10.),
            flags: (true, false),
        },
        C::KeepAlive,
        C::Login {
            protocol: 14,
            username: "Friend".into(),
            dimension: EVOLUTIONS_LOGIN_DIMENSION,
        },
        C::Handshake("Friend".into()),
        C::Chat("Hello é".into()),
        C::UseEntity {
            target: 8,
            attack: true,
        },
        C::Respawn,
        C::Move {
            feet: Some(feet),
            look,
            on_ground: false,
        },
        C::Riding {
            motion: DVec3::new(0.5, 0., -0.25),
            look,
            on_ground: true,
        },
        C::Dig {
            status: 2,
            pos: IVec3::new(-1, 127, 2),
            face: 5,
        },
        C::DropItem,
        C::Place {
            hit: Some((IVec3::new(-3, 127, 9), 1)),
            stack: stack(3, 64, 0),
        },
        C::Place {
            hit: None,
            stack: None,
        },
        C::HeldSlot(8),
        C::Swing,
        C::Sneak(true),
        C::Sneak(false),
        C::WakeUp,
        C::CloseWindow(4),
        C::Click {
            window: 4,
            slot: -999,
            button: 1,
            action: -5,
            shift: false,
            stack: None,
        },
        C::Click {
            window: 4,
            slot: 62,
            button: 0,
            action: 6,
            shift: true,
            stack: stack(35, 2, 14),
        },
        C::Transaction {
            window: 4,
            action: -5,
            accepted: true,
        },
        C::Sign {
            pos: IVec3::new(1, 70, -2),
            lines: lines(["a", "", "ccc", "é"]),
        },
        C::Quit("Quitting".into()),
    ];
    let samples = client_samples();
    assert_eq!(samples.len(), expected.len());
    for (bytes, expected) in samples.iter().zip(&expected) {
        assert_eq!(&client(bytes), expected);
    }
    // One stream, given a byte at a time.
    struct Slow(Cursor<Vec<u8>>);
    impl Read for Slow {
        fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
            let n = into.len().min(1);
            self.0.read(&mut into[..n])
        }
    }
    let mut slow = Slow(Cursor::new(samples.concat()));
    for expected in &expected {
        assert_eq!(&read_client_packet(&mut slow).unwrap(), expected);
    }
    let end = read_client_packet(&mut slow).unwrap_err();
    let end = end.root_cause().downcast_ref::<std::io::Error>().unwrap();
    assert_eq!(end.kind(), std::io::ErrorKind::UnexpectedEof);
}

/// A movement packet with its numbers as given.
fn moved(id: u8, numbers: [f64; 4], look: [f32; 2]) -> Vec<u8> {
    let mut bytes = vec![id];
    bytes.extend(numbers.iter().flat_map(|v| v.to_be_bytes()));
    if id == 13 {
        bytes.extend(look.iter().flat_map(|v| v.to_be_bytes()));
    }
    bytes.push(0);
    bytes
}

#[test]
fn impossible_client_values_are_refused() {
    // Movement: not a number, too far, and a stance no player has.
    let good = [1., 64., 65.62, 1.];
    for id in [11, 13] {
        assert!(!refused(&moved(id, good, [0.; 2])));
        for at in 0..4 {
            for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 4e7, -4e7] {
                let mut numbers = good;
                numbers[at] = bad;
                assert!(refused(&moved(id, numbers, [0.; 2])), "{at} {bad}");
            }
        }
        assert!(refused(&moved(id, [1., 64., 64., 1.], [0.; 2])));
        assert!(refused(&moved(id, [1., 64., 66., 1.], [0.; 2])));
        assert!(refused(&moved(id, [1., -999., 64., 1.], [0.; 2])));
        // Riding, the push is no less a number.
        assert!(!refused(&moved(id, [0., -999., -999., 0.], [0.; 2])));
        assert!(refused(&moved(id, [f64::NAN, -999., -999., 0.], [0.; 2])));
    }
    for look in [[f32::NAN, 0.], [0., f32::NAN], [f32::INFINITY, 0.]] {
        assert!(refused(&moved(13, good, look)));
        let mut bytes = vec![12];
        bytes.extend(look.iter().flat_map(|v| v.to_be_bytes()));
        bytes.push(0);
        assert!(refused(&bytes));
    }
    // An angle stays, within a turn.
    let ClientPacket::Move { look, .. } = client(&moved(13, good, [-725., 300.])) else {
        panic!("Expected movement")
    };
    assert_eq!(look, Some((-5., 90.)));
    let ClientPacket::Move { look, .. } = client(&moved(13, good, [f32::MAX, 0.])) else {
        panic!("Expected movement")
    };
    assert!(look.unwrap().0.abs() < 360.);

    let dig = |status, x: i32, y, face| {
        let mut bytes = vec![14, status];
        bytes.extend(x.to_be_bytes());
        bytes.extend([y, 0, 0, 0, 0, face]);
        bytes
    };
    assert!(!refused(&dig(0, 5, 127, 5)));
    assert!(refused(&dig(0, 5, 128, 5)));
    assert!(refused(&dig(0, 5, 127, 6)));
    assert!(refused(&dig(5, 5, 127, 5)));
    assert!(refused(&dig(0, i32::MAX, 127, 5)));
    assert!(refused(&dig(0, i32::MIN, 127, 5)));
    let place = |y, face| vec![15, 0, 0, 0, 0, y, 0, 0, 0, 0, face, 255, 255];
    assert!(!refused(&place(127, 0)));
    assert!(refused(&place(255, 0)));
    assert!(refused(&place(1, 6)));
    assert!(!refused(&place(255, 255)));

    assert!(refused(&[16, 0, 9]));
    assert!(refused(&[16, 255, 255]));
    assert!(refused(&[7, 0, 0, 0, 1, 0, 0, 0, 2, 2]));
    assert!(refused(&[18, 0, 0, 0, 1, 2]));
    assert!(refused(&[19, 0, 0, 0, 1, 4]));
    for (slot, bad) in [(0, false), (162, false), (163, true), (-1, true)] {
        let click = protocol::window_click(1, slot, 0, 1, false, None);
        assert_eq!(refused(&click), bad, "{slot}");
    }
    assert!(refused(&protocol::window_click(1, 0, 2, 1, false, None)));
    let nowhere = protocol::update_sign(IVec3::new(0, 128, 0), &Default::default()).unwrap();
    assert!(refused(&nowhere));

    // Every id a client has no business sending.
    let known = [
        0, 1, 2, 3, 7, 9, 10, 11, 12, 13, 14, 15, 16, 18, 19, 27, 101, 102, 106, 130, 255,
    ];
    for id in (0..=255).filter(|id| !known.contains(id)) {
        let error = read_client_packet(&mut Cursor::new([id; 200])).unwrap_err();
        assert!(format!("{error:#}").contains("Unknown client packet"));
    }
}

#[test]
fn client_text_has_betas_limits() {
    let text = |id, before: &[u8], units: usize| {
        let mut bytes = vec![id];
        bytes.extend(before);
        bytes.extend((units as i16).to_be_bytes());
        bytes.extend([0, b'a'].repeat(units));
        bytes.extend([0; 9]);
        bytes
    };
    for (id, before, limit) in [
        (1, &[0, 0, 0, 14][..], 16),
        (2, &[], 32),
        (3, &[], 100),
        (255, &[], 100),
    ] {
        assert!(!refused(&text(id, before, limit)), "{id}");
        assert!(refused(&text(id, before, limit + 1)), "{id}");
    }
    assert!(refused(&[3, 255, 255]));
    // The length alone is enough to refuse it: nothing more is waited for.
    assert!(
        format!(
            "{:#}",
            read_client_packet(&mut &[3, 127, 255][..]).unwrap_err()
        )
        .contains("string length")
    );
    assert!(refused(&[3, 0, 1, 0, b'\n']));
    let mut sign = vec![130, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0];
    sign.extend([0, 1, 0, 7, 0, 0, 0, 0, 0, 0]);
    let ClientPacket::Sign { lines: read, .. } = client(&sign) else {
        panic!("Expected a sign")
    };
    assert_eq!(read, lines(["!?", "", "", ""]));
}

/// The clicks the client's own inventory makes, on every slot of the largest windows.
#[test]
fn every_window_click_is_read() {
    // The player's own, a chest of 126, and an unknown kind that keeps all 127 of its slots.
    for (kind, slots) in [(4, 0), (0, 127), (9, 127)] {
        let mut slot = -999;
        loop {
            for (button, shift) in [(0, false), (1, false), (0, true)] {
                let mut inventory = crate::inventory::Inventory::default();
                if kind == 4 {
                    inventory.open_player();
                } else {
                    inventory.open(255, kind, String::new(), slots);
                }
                let window = inventory.window.as_mut().unwrap();
                let count = window.slots.len();
                window.slots[count - 1] = stack(31999, 255, 65535);
                if let Some(bytes) = inventory.click(slot, button, shift) {
                    let ClientPacket::Click { slot: read, .. } = client(&bytes) else {
                        panic!("Expected a click")
                    };
                    assert_eq!(read, slot);
                }
                if slot == count as i16 - 1 {
                    assert!(slot < MOST_SLOTS);
                }
            }
            slot = if slot == -999 { 0 } else { slot + 1 };
            if slot > MOST_SLOTS {
                break;
            }
        }
    }
}

/// Marsaglia's xorshift: the same bytes on every run.
struct Noise(u64);

impl Noise {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

#[test]
fn hostile_client_bytes_never_panic_or_run_on() {
    let samples = client_samples();
    for bytes in &samples {
        for end in 0..bytes.len() {
            assert!(refused(&bytes[..end]), "{bytes:?} cut at {end}");
        }
    }
    let mut noise = Noise(0x9e37_79b9_7f4a_7c15);
    /// Counts what is asked for, and never ends: a guest that keeps sending.
    struct Endless<'a> {
        head: Vec<u8>,
        noise: &'a mut Noise,
        read: usize,
    }
    impl Read for Endless<'_> {
        fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
            for byte in &mut *into {
                *byte = match self.head.get(self.read) {
                    Some(&byte) => byte,
                    // Zeros are common, so that lengths and flags are often good.
                    None => self.noise.next() as u8 & self.noise.next() as u8,
                };
                self.read += 1;
            }
            Ok(into.len())
        }
    }
    let check = |head: Vec<u8>, noise: &mut Noise| {
        let mut wire = Endless {
            head,
            noise,
            read: 0,
        };
        let packet = read_client_packet(&mut wire);
        // The longest is a chat message: what is read is also all that is ever kept.
        assert!(wire.read <= 3 + 119 * 2, "{} bytes", wire.read);
        if let Ok(
            ClientPacket::Move {
                feet: Some(at),
                look,
                ..
            }
            | ClientPacket::Riding {
                motion: at, look, ..
            },
        ) = packet
        {
            assert!(at.abs().max_element() <= FARTHEST);
            assert!(look.is_none_or(|(yaw, pitch)| yaw.abs() < 360. && pitch.abs() <= 90.));
        }
    };
    for id in 0..=255 {
        for _ in 0..500 {
            check(vec![id], &mut noise);
        }
    }
    // Real packets with a few bytes changed get past more of the checks.
    for _ in 0..4000 {
        for bytes in &samples {
            let mut bytes = bytes.clone();
            for _ in 0..=noise.next() % 3 {
                let at = noise.next() as usize % bytes.len();
                bytes[at] = noise.next() as u8;
            }
            check(bytes, &mut noise);
        }
    }
}

/// The original Java client's own writing of each server packet, all of its fields zero
/// ("A" for a text), against ours of the same.
#[test]
fn encoders_match_the_java_packets() -> Result<()> {
    let sizes: Vec<(u8, u64)> = serde_json::from_str(include_str!(
        "../../../../tests/fixtures/network/all-clientbound.json"
    ))?;
    let mut wire =
        include_bytes!("../../../../tests/fixtures/network/all-clientbound.bin").as_slice();
    let mut java = std::collections::BTreeMap::new();
    for (id, length) in sizes {
        java.insert(id, &wire[..length as usize]);
        // Each is followed by a KeepAlive.
        wire = &wire[length as usize + 1..];
    }
    let none = Metadata::new();
    let spawned = |kind| spawn(0, &kind, DVec3::ZERO, 0., 0., DVec3::ZERO, &none);
    let zero = IVec3::ZERO;
    let a = lines(["A"; 4]);
    let ours = [
        keep_alive(),
        time(0),
        spawn_point(zero),
        health(0),
        respawn(0),
        sleep(0, zero),
        animation(0, 0),
        spawned(Kind::Player("A".into())),
        spawned(Kind::Item {
            id: 0,
            damage: 0,
            count: 0,
        }),
        collect(0, 0),
        spawned(Kind::Object { kind: 0 }),
        painting(0, "A", zero, 0),
        velocity(0, DVec3::ZERO),
        remove(0),
        step(0, [0; 3]),
        look_to(0, [0; 2]),
        step_and_look(0, [0; 3], [0; 2]),
        teleport(0, DVec3::ZERO, 0., 0.),
        status(0, 0),
        attach(0, Some(0)),
        metadata(0, &none),
        chunk_state(0, 0, false),
        blocks(0, 0, &[]),
        block(zero, 0, 0),
        block_action(zero, 0, 0),
        explosion(DVec3::ZERO, 0., &[]),
        effect(0, zero, 0),
        weather(0),
        open_window(0, 0, "A", 0)?,
        close_window(0),
        set_slot(0, 0, None),
        window_items(0, &[]),
        window_progress(0, 0, 0),
        transaction(0, 0, false),
        sign(zero, &a),
        chat("A"),
        kick("A"),
    ];
    for bytes in &ours {
        assert_eq!(java[&bytes[0]], bytes, "packet {}", bytes[0]);
    }
    // These have a field that is never zero, or a choice of values: their lengths alone.
    for bytes in [
        equipment(0, 0, None),
        position(Pose::default(), false),
        lightning(0, DVec3::ZERO),
    ] {
        assert_eq!(java[&bytes[0]].len(), bytes.len(), "packet {}", bytes[0]);
    }
    // "A" for the name is a unit more than a server's login has.
    assert_eq!(java[&1].len(), login(0, 0, 0).len() + 2);
    Ok(())
}

#[test]
fn world_packets_read_back() -> Result<()> {
    let pos = IVec3::new(-20, 127, 33);
    assert_reads(keep_alive(), Packet::KeepAlive);
    assert_reads(
        login(7, -5, -1),
        Packet::Login {
            entity: 7,
            seed: -5,
            dimension: -1,
        },
    );
    assert_reads(handshake(), Packet::Handshake("-".into()));
    // Neither first answer is taken for an Alpha server's.
    for first in [handshake(), kick("Full")] {
        assert!(!alpha::replied(first[..4].try_into()?));
    }
    assert_reads(chat("§eHi"), Packet::Chat("§eHi".into()));
    assert_reads(time(-3), Packet::Time(-3));
    assert_reads(spawn_point(pos), Packet::SpawnPoint(pos));
    assert_reads(health(-2), Packet::Health(-2));
    assert_reads(respawn(-1), Packet::Respawn(Some(-1)));
    let pose = Pose {
        feet: DVec3::new(-1.5, 70.25, 8.),
        yaw: 400.,
        pitch: -20.,
    };
    assert_reads(position(pose, true), Packet::Position(pose));
    // Beta's own client takes the first height for the eyes.
    let eyes = f64::from_be_bytes(position(pose, true)[9..17].try_into()?);
    assert_eq!(eyes, 70.25 + 1.62);
    assert_reads(
        chunk_state(-3, 4, true),
        Packet::ChunkState {
            cx: -3,
            cz: 4,
            loaded: true,
        },
    );
    assert_reads(block(pos, 35, 14), Packet::Blocks(vec![(pos, 35, 14)]));
    let changed = [
        (IVec3::new(-32, 0, 47), 1, 0),
        (IVec3::new(-17, 127, 32), 255, 15),
        (pos, 35, 14),
    ];
    let mut tall = changed.to_vec();
    tall.insert(1, (IVec3::new(-32, 128, 47), 1, 0));
    tall.insert(1, (IVec3::new(-32, -1, 47), 1, 0));
    assert_reads(blocks(-2, 2, &tall), Packet::Blocks(changed.to_vec()));
    assert_reads(
        block_action(pos, 1, 5),
        Packet::BlockAction {
            pos,
            action: 1,
            parameter: 5,
        },
    );
    let centre = DVec3::new(-20.7, 64.5, 33.2);
    let near = [IVec3::new(-22, 60, 33), IVec3::new(-20, 64, 34)];
    let far = [near[0], IVec3::new(500, 64, 34), near[1]];
    for blocks in [&near[..], &far] {
        assert_reads(
            explosion(centre, 4., blocks),
            Packet::Explosion {
                position: centre,
                strength: 4.,
                blocks: near.to_vec(),
            },
        );
    }
    assert_reads(
        effect(1005, pos, 2257),
        Packet::Effect {
            id: 1005,
            pos,
            data: 2257,
        },
    );
    assert_reads(weather(2), Packet::Weather(2));
    assert_reads(
        lightning(9, DVec3::new(-1.5, 64., 2.25)),
        Packet::Lightning {
            id: 9,
            kind: 1,
            position: DVec3::new(-1.5, 64., 2.25),
        },
    );
    assert_reads(
        sign(
            pos,
            &lines(["one", "", "§4three", "fifteen letters and more"]),
        ),
        Packet::Sign {
            pos,
            lines: lines(["one", "", "§4three", "fifteen letters"]),
        },
    );
    assert_reads(kick("Full"), Packet::Disconnect("Full".into()));
    Ok(())
}

#[test]
fn long_text_is_cut_between_characters() {
    assert_reads(kick(&"a".repeat(300)), Packet::Disconnect("a".repeat(100)));
    assert_reads(chat(&"é".repeat(200)), Packet::Chat("é".repeat(119)));
    // A character of two units is not halved.
    let bells = "🔔".repeat(80);
    assert_reads(chat(&bells), Packet::Chat("🔔".repeat(59)));
    assert_eq!(shortened("", 0), "");
    assert_eq!(shortened("ab", 0), "");
}

#[test]
fn window_packets_read_back() -> Result<()> {
    for title in ["Chest", "é\0漢🔔"] {
        assert_reads(
            open_window(3, 0, title, 54)?,
            Packet::OpenWindow {
                id: 3,
                kind: 0,
                title: title.into(),
                slots: 54,
            },
        );
    }
    assert_reads(close_window(3), Packet::CloseWindow(3));
    let sword = stack(276, 1, 1500);
    assert_reads(
        set_slot(255, -1, sword),
        Packet::SetSlot {
            window: 255,
            slot: -1,
            stack: sword,
        },
    );
    assert_reads(
        window_items(3, &[None, sword, None, stack(31999, 64, 65535)]),
        Packet::WindowItems {
            window: 3,
            stacks: vec![None, sword, None, stack(31999, 64, 65535)],
        },
    );
    // An id Java has no short for is no item, and what follows it is still read right.
    assert_reads(
        window_items(3, &[stack(40000, 1, 0), sword]),
        Packet::WindowItems {
            window: 3,
            stacks: vec![None, sword],
        },
    );
    let Packet::WindowItems { stacks, .. } = read_back(&window_items(3, &[sword; 5000])) else {
        panic!("Expected window items")
    };
    assert_eq!(stacks.len(), 4096);
    assert_reads(
        window_progress(3, 1, 200),
        Packet::WindowProgress {
            window: 3,
            property: 1,
            value: 200,
        },
    );
    assert_reads(
        transaction(3, -9, false),
        Packet::Transaction {
            window: 3,
            action: -9,
            accepted: false,
        },
    );
    Ok(())
}

#[test]
fn entity_packets_read_back() {
    let position = DVec3::new(-3.25, 64.5, 100.);
    let (yaw, pitch) = (turned_by(-100), turned_by(20));
    let entity = |update| Packet::Entity(update);
    for (stack, expected) in [
        (stack(276, 1, 30), stack(276, 1, 30)),
        (None, None),
        (stack(40000, 1, 0), None),
    ] {
        assert_reads(
            equipment(7, 4, stack),
            entity(Update::Equipment {
                id: 7,
                slot: 4,
                stack: expected,
            }),
        );
    }
    let bed = IVec3::new(-4, 70, 5);
    assert_reads(
        sleep(7, bed),
        Packet::Sleep {
            entity: 7,
            pos: bed,
        },
    );
    assert_reads(animation(7, 2), Packet::Animation { entity: 7, kind: 2 });
    assert_reads(
        collect(8, 7),
        Packet::Collect {
            item: 8,
            collector: 7,
        },
    );
    assert_reads(
        velocity(7, DVec3::new(-9., 0.3, 3.9)),
        Packet::Velocity {
            entity: 7,
            velocity: DVec3::new(-3.9, 0.3, 3.9),
        },
    );
    assert_reads(remove(7), entity(Update::Remove(7)));
    let delta = DVec3::new(-4., 0., 3.96875);
    assert_reads(
        step(7, [-128, 0, 127]),
        entity(Update::Relative {
            id: 7,
            delta,
            look: None,
        }),
    );
    assert_reads(
        look_to(7, [-100, 20]),
        entity(Update::Relative {
            id: 7,
            delta: DVec3::ZERO,
            look: Some((yaw, pitch)),
        }),
    );
    assert_reads(
        step_and_look(7, [-128, 0, 127], [-100, 20]),
        entity(Update::Relative {
            id: 7,
            delta,
            look: Some((yaw, pitch)),
        }),
    );
    assert_reads(
        teleport(7, position, yaw, pitch),
        entity(Update::Teleport {
            id: 7,
            position,
            yaw,
            pitch,
        }),
    );
    assert_reads(status(7, 3), entity(Update::Status { id: 7, status: 3 }));
    for (vehicle, id) in [(Some(9), 9), (None, -1)] {
        assert_reads(
            attach(7, vehicle),
            Packet::Attach {
                entity: 7,
                vehicle: id,
            },
        );
    }
    // Every index there is, and none past them.
    let values: Metadata = (0..32).map(|i| (i, 255 - i)).collect();
    let mut more = values.clone();
    more.insert(32, 1);
    more.insert(127, 1);
    assert_reads(
        metadata(7, &more),
        entity(Update::Metadata { id: 7, values }),
    );
}

/// An angle as `read_packet` gives it.
fn turned_by(byte: i8) -> f32 {
    f32::from(byte) * std::f32::consts::TAU / 256.
}

#[test]
fn angles_and_positions_keep_their_wire_values() {
    for byte in i8::MIN..=i8::MAX {
        assert_eq!(turn(turned_by(byte)), byte);
        assert_eq!(turn(turned_by(byte) + 3. * std::f32::consts::TAU), byte);
    }
    assert_eq!(turn(f32::NAN), 0);
    assert_eq!(fixed(DVec3::new(-0.001, 1., 0.99)), IVec3::new(-1, 32, 31));
    for wire in [
        IVec3::new(-1, 0, 5),
        IVec3::new(1_000_001, -77, -960_000_003),
    ] {
        assert_eq!(fixed(wire.as_dvec3() / 32.), wire);
    }
}

#[test]
fn every_kind_of_entity_spawns() {
    let position = DVec3::new(-3.25, 64.5, 100.);
    let (yaw, pitch) = (turned_by(64), turned_by(-10));
    let flags = Metadata::from([(0, 2), (16, 12)]);
    let velocity = DVec3::new(0.5, -0.25, 0.);
    let spawned = |kind: &Kind, velocity| spawn(7, kind, position, yaw, pitch, velocity, &flags);
    let shown = |kind: &Kind, yaw, pitch, metadata| Update::Spawn {
        id: 7,
        kind: kind.clone(),
        position,
        yaw,
        pitch,
        metadata,
    };

    let player = Kind::Player("Friend".into());
    assert_reads(
        spawned(&player, velocity),
        Packet::Entity(Update::EquippedSpawn {
            spawn: Box::new(shown(&player, yaw, pitch, Metadata::new())),
            held: None,
        }),
    );
    let mob = Kind::Mob(95);
    assert_reads(
        spawned(&mob, velocity),
        Packet::Entity(shown(&mob, yaw, pitch, flags.clone())),
    );
    let item = Kind::Item {
        id: 263,
        damage: 1,
        count: 5,
    };
    assert_reads(
        spawned(&item, velocity),
        Packet::Entity(Update::MovingSpawn {
            spawn: Box::new(shown(&item, 0., 0., Metadata::new())),
            velocity,
        }),
    );
    let Packet::Entity(Update::MovingSpawn { velocity: fast, .. }) =
        read_back(&spawned(&item, DVec3::new(3., -3., 0.)))
    else {
        panic!("Expected an item")
    };
    assert_eq!(fast, DVec3::new(127. / 128., -1., 0.));
    for kind in [1, 10, 11, 12, 50, 60, 61, 62, 63, 70, 71, 90] {
        let object = Kind::Object { kind };
        for velocity in [velocity, DVec3::ZERO] {
            // Only an arrow is turned to where it flies.
            let (yaw, pitch) = if kind == 60 && velocity != DVec3::ZERO {
                let (x, y) = (4000_f32, -2000_f32);
                (x.atan2(0.), y.atan2(x))
            } else {
                (0., 0.)
            };
            assert_reads(
                spawned(&object, velocity),
                Packet::Entity(Update::MovingSpawn {
                    spawn: Box::new(shown(&object, yaw, pitch, Metadata::new())),
                    velocity,
                }),
            );
        }
    }
}

#[test]
fn paintings_hang_where_they_hung() {
    for (art, (title, width, height, ..)) in crate::object_mesh::arts().iter().enumerate() {
        for direction in 0..4 {
            for tile in [IVec3::new(5, 64, -9), IVec3::new(-30_000, 1, 30_000)] {
                let (centre, _) = crate::world_entities::painting_place(tile, direction, art as u8);
                let kind = Kind::Painting {
                    title: title.clone(),
                    direction,
                    width: *width,
                    height: *height,
                };
                let none = Metadata::new();
                let bytes = spawn(7, &kind, centre, 0., 0., DVec3::ZERO, &none);
                assert_eq!(bytes, painting(7, title, tile, direction));
                let Packet::Entity(Update::Spawn {
                    id: 7,
                    kind: read,
                    position,
                    ..
                }) = read_back(&bytes)
                else {
                    panic!("Expected a painting")
                };
                assert_eq!((read, position), (kind, centre));
            }
        }
    }
}

#[test]
fn a_whole_chunk_reads_back() -> Result<()> {
    let mut noise = Noise(42);
    // A plain one, and one of noise: the largest a chunk's packet can be.
    for noisy in [false, true] {
        let mut sent = Chunk::new();
        let whole = std::sync::Arc::make_mut(&mut sent);
        if noisy {
            whole.block.fill_with(|| noise.next() as u8);
            for plane in [
                &mut whole.metadata,
                &mut whole.block_light,
                &mut whole.sky_light,
            ] {
                plane.inner.fill_with(|| noise.next() as u8);
            }
        } else {
            whole.block[..5000].fill(1);
        }
        let bytes = chunk(-3, 9, &sent)?;
        assert!(noisy || bytes.len() < 1000, "{} bytes", bytes.len());
        let Packet::Chunk(region) = read_back(&bytes) else {
            panic!("Expected a chunk")
        };
        assert_eq!(region.origin, IVec3::new(-48, 0, 144));
        assert_eq!(region.size, IVec3::new(16, 128, 16));
        let mut terrain = crate::terrain::Terrain::empty();
        terrain.apply_region(&region)?;
        let read = &terrain.chunks[&(-3, 9)];
        assert!(read.block == sent.block);
        assert!(read.metadata.inner == sent.metadata.inner);
        assert!(read.block_light.inner == sent.block_light.inner);
        assert!(read.sky_light.inner == sent.sky_light.inner);
    }
    Ok(())
}
