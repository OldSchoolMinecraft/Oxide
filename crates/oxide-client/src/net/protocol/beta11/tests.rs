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
    let mut expected = vec![1, 0, 0, 0, 8];
    utf(&mut expected, "Steve");
    utf(&mut expected, "Password");
    expected.extend([0; 9]);
    assert_eq!(login("Steve")?, expected);
    Ok(())
}

#[test]
fn server_packets_decode() -> Result<()> {
    let mut bytes = vec![1, 0, 0, 0, 9, 0, 0, 0, 0];
    bytes.extend(7_i64.to_be_bytes());
    bytes.push(0);
    bytes.extend([5, 0, 0, 0, 7, 0, 4, 1, 20]);
    bytes.extend([103, 0, 0, 36, 1, 20, 1, 200]);
    bytes.extend([104, 0, 0, 1, 1, 20, 1, 1, 44]);
    bytes.extend([100, 2, 0]);
    utf(&mut bytes, "Chest");
    bytes.push(27);
    bytes.push(9);
    bytes.extend([130, 0, 0, 0, 1, 0, 64, 0, 0, 0, 2]);
    for line in ["é", "", "", ""] {
        utf(&mut bytes, line);
    }
    let mut read = Cursor::new(bytes);

    assert!(matches!(
        read_packet(&mut read)?,
        Packet::Login {
            entity: 9,
            seed: 7,
            dimension: 0
        }
    ));
    let Packet::Entity(Update::Equipment { id, slot, stack: s }) = read_packet(&mut read)? else {
        panic!("Expected equipment")
    };
    assert_eq!((id, slot, s), (7, 4, Some(stack(276, 1, 0))));
    let Packet::SetSlot {
        window,
        slot,
        stack: s,
    } = read_packet(&mut read)?
    else {
        panic!("Expected slot")
    };
    assert_eq!((window, slot, s), (0, 36, Some(stack(276, 1, 200))));
    let Packet::WindowItems { stacks, .. } = read_packet(&mut read)? else {
        panic!("Expected window items")
    };
    assert_eq!(stacks, [Some(stack(276, 1, 300))]);
    assert!(matches!(
        read_packet(&mut read)?,
        Packet::OpenWindow {
            id: 2,
            kind: 0,
            slots: 27,
            ..
        }
    ));
    assert!(matches!(read_packet(&mut read)?, Packet::Respawn(None)));
    let Packet::Sign { pos, lines } = read_packet(&mut read)? else {
        panic!("Expected sign")
    };
    assert_eq!((pos, lines[0].as_str()), (IVec3::new(1, 64, 2), "é"));
    assert_eq!(read.position(), read.get_ref().len() as u64);
    // No Packet 17: the server keeps the inventory.
    assert!(read_packet(&mut Cursor::new([17])).is_err());
    Ok(())
}

#[test]
fn client_packets_match_wire() -> Result<()> {
    assert_eq!(
        use_item(None, Some(stack(277, 1, 300))),
        [
            15, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 1, 21, 1, 44
        ]
    );
    assert_eq!(
        window_click(3, 40, 1, 7, None),
        [102, 3, 0, 40, 1, 0, 7, 255, 255]
    );
    let lines = [
        "hé".to_string(),
        String::new(),
        String::new(),
        String::new(),
    ];
    let mut expected = vec![130, 255, 255, 255, 255, 0, 64, 0, 0, 0, 2];
    for line in &lines {
        utf(&mut expected, line);
    }
    assert_eq!(update_sign(IVec3::new(-1, 64, 2), &lines)?, expected);
    let long = ["a".repeat(16), String::new(), String::new(), String::new()];
    assert!(update_sign(IVec3::ZERO, &long).is_err());
    Ok(())
}
