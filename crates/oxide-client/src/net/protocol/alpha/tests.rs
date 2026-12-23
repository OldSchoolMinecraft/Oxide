use super::*;
use std::io::Cursor;

fn utf(bytes: &mut Vec<u8>, value: &str) {
    bytes.extend((value.len() as u16).to_be_bytes());
    bytes.extend(value.as_bytes());
}

fn stack(id: u16, count: u8, damage: u16) -> ItemStack {
    ItemStack { id, count, damage, enchants: Default::default() }
}

#[test]
fn login_matches_wire() -> Result<()> {
    let mut expected = vec![2];
    utf(&mut expected, "Steve");
    assert_eq!(handshake("Steve")?, expected);
    let mut expected = vec![1, 0, 0, 0, 6];
    utf(&mut expected, "Steve");
    utf(&mut expected, "Password");
    expected.extend([0; 9]);
    assert_eq!(login("Steve")?, expected);
    Ok(())
}

#[test]
fn strings_are_java_utf() -> Result<()> {
    let bytes = [3, 0, 4, b'<', 0xC3, 0xA9, b'>', 255, 0, 2, 0xC0, 0x80];
    let mut read = Cursor::new(bytes);
    assert!(matches!(read_packet(&mut read)?, Packet::Chat(s) if s == "<é>"));
    assert!(matches!(read_packet(&mut read)?, Packet::Disconnect(s) if s == "\0"));
    assert_eq!(
        chat("héllo☃")?,
        [3, 0, 6, b'h', 0xC3, 0xA9, b'l', b'l', b'o']
    );
    assert!(chat("☃").is_err());
    assert!(chat(&"a".repeat(101)).is_err());
    Ok(())
}

#[test]
fn server_packets_decode() -> Result<()> {
    let mut bytes = vec![1, 0, 0, 0, 9, 0, 0, 0, 0];
    bytes.extend((-5_i64).to_be_bytes());
    bytes.push(255);
    bytes.extend([5, 255, 255, 255, 253, 0, 2, 0, 1, 64, 0, 0, 255, 255]);
    bytes.extend([9, 17, 1, 20, 3, 0, 33]);
    bytes.extend([18, 0, 0, 0, 4, 104, 18, 0, 0, 0, 4, 1]);
    bytes.extend([20, 0, 0, 0, 8]);
    utf(&mut bytes, "Notch");
    bytes.extend([0, 0, 0, 32, 0, 0, 0, 64, 255, 255, 255, 224, 0, 0, 1, 20]);
    bytes.extend([21, 0, 0, 0, 3, 0, 4, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    bytes.extend([64, 0, 192]);
    let mut read = Cursor::new(bytes);

    let Packet::Login {
        entity,
        seed,
        dimension,
    } = read_packet(&mut read)?
    else {
        panic!("Expected login")
    };
    assert_eq!((entity, seed, dimension), (9, -5, -1));
    let Packet::PlayerInventory { kind, stacks } = read_packet(&mut read)? else {
        panic!("Expected inventory")
    };
    assert_eq!(kind, -3);
    assert_eq!(stacks, [Some(stack(1, 64, 0)), None]);
    assert!(matches!(read_packet(&mut read)?, Packet::Respawn(None)));
    let Packet::Pickup(item) = read_packet(&mut read)? else {
        panic!("Expected pickup")
    };
    assert_eq!(item, stack(276, 3, 33));
    assert!(matches!(
        read_packet(&mut read)?,
        Packet::EntityFlag {
            entity: 4,
            mask: 2,
            on: true
        }
    ));
    assert!(matches!(
        read_packet(&mut read)?,
        Packet::Animation { entity: 4, kind: 1 }
    ));
    let Packet::Entity(Update::EquippedSpawn { held, spawn }) = read_packet(&mut read)? else {
        panic!("Expected player spawn")
    };
    assert_eq!(held, Some(stack(276, 1, 0)));
    let Update::Spawn {
        id: 8,
        kind: Kind::Player(name),
        position,
        ..
    } = *spawn
    else {
        panic!("Expected player")
    };
    assert_eq!(name, "Notch");
    assert_eq!(position, DVec3::new(1., 2., -1.));
    let Packet::Entity(Update::MovingSpawn { velocity, spawn }) = read_packet(&mut read)? else {
        panic!("Expected item spawn")
    };
    assert_eq!(velocity, DVec3::new(0.5, 0., -0.5));
    assert!(matches!(
        *spawn,
        Update::Spawn {
            id: 3,
            kind: Kind::Item {
                id: 4,
                damage: 0,
                count: 2
            },
            ..
        }
    ));
    assert_eq!(read.position(), read.get_ref().len() as u64);
    assert!(read_packet(&mut Cursor::new([100])).is_err());
    Ok(())
}

#[test]
fn tile_entity_round_trips() -> Result<()> {
    let data = Tag::Compound(vec![
        ("id".into(), Tag::String("Sign".into())),
        ("x".into(), Tag::Int(-3)),
        ("y".into(), Tag::Int(70)),
        ("z".into(), Tag::Int(12)),
        ("Text1".into(), Tag::String("hi".into())),
    ]);
    let pos = IVec3::new(-3, 70, 12);
    let bytes = tile_entity(pos, &data)?;
    assert_eq!(bytes[..11], [59, 255, 255, 255, 253, 0, 70, 0, 0, 0, 12]);
    let Packet::TileEntity {
        pos: read,
        data: tag,
    } = read_packet(&mut Cursor::new(bytes))?
    else {
        panic!("Expected tile entity")
    };
    assert_eq!((read, tag), (pos, data));
    Ok(())
}

#[test]
fn client_packets_match_wire() -> Result<()> {
    assert_eq!(
        place(None, None),
        [
            15, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255
        ]
    );
    assert_eq!(held_item(0), [16, 0, 0, 0, 0, 0, 0]);
    assert_eq!(held_item(276), [16, 0, 0, 0, 0, 1, 20]);
    assert_eq!(
        inventory(-2, &[Some(stack(310, 1, 7)), None]),
        [5, 255, 255, 255, 254, 0, 2, 1, 54, 1, 0, 7, 255, 255]
    );
    assert_eq!(
        drop(
            7,
            stack(4, 1, 0),
            DVec3::new(1.5, 2.25, -0.5),
            DVec3::new(0.1, 0.2, -0.1)
        ),
        [
            21, 0, 0, 0, 7, 0, 4, 1, 0, 0, 0, 48, 0, 0, 0, 72, 255, 255, 255, 240, 12, 25, 244
        ]
    );
    assert_eq!(
        digging(1, IVec3::new(1, 64, -1), 1)?,
        [14, 1, 0, 0, 0, 1, 64, 255, 255, 255, 255, 1]
    );
    assert!(digging(4, IVec3::ZERO, 0).is_err());
    assert_eq!(release(), digging(2, IVec3::ZERO, 0)?);
    assert_eq!(animation(5, 104), [18, 0, 0, 0, 5, 104]);
    assert_eq!(quit()[..3], [255, 0, 8]);
    Ok(())
}

#[test]
fn replies_tell_versions_apart() {
    assert!(replied([2, 0, 1, b'-']));
    assert!(replied([255, 0, 9, b'O']));
    assert!(!replied([2, 0, 1, 0]));
    assert!(!replied([255, 0, 9, 0]));
    assert!(!replied([1, 0, 0, 0]));
}
