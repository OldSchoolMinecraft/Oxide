#[test]
fn clientbound_packets_frame_exactly() -> anyhow::Result<()> {
    use super::*;
    let sizes: Vec<(u8, u64)> = serde_json::from_str(include_str!(
        "../../../tests/fixtures/network/all-clientbound.json"
    ))?;
    assert_eq!(sizes.len(), 50);
    let mut wire = std::io::Cursor::new(
        include_bytes!("../../../tests/fixtures/network/all-clientbound.bin").as_slice(),
    );
    for (id, length) in sizes {
        let start = wire.position();
        assert_eq!(wire.get_ref()[start as usize], id);
        read_packet(&mut wire).with_context(|| format!("Original Java packet 0x{id:02x}"))?;
        assert_eq!(
            wire.position() - start,
            length,
            "packet 0x{id:02x} consumed the wrong number of bytes"
        );
        assert!(matches!(read_packet(&mut wire)?, Packet::KeepAlive));
    }
    assert_eq!(wire.position(), wire.get_ref().len() as u64);
    Ok(())
}
#[test]
fn inventory_and_batch_packets_align() -> anyhow::Result<()> {
    use super::*;
    let mut wire = std::io::Cursor::new(
        include_bytes!("../../../tests/fixtures/network/packet-quirks.bin").as_slice(),
    );
    let Packet::OpenWindow {
        id,
        kind,
        title,
        slots,
    } = read_packet(&mut wire)?
    else {
        bail!("Expected window");
    };
    assert_eq!((id, kind, slots), (7, 1, 9));
    assert_eq!(title, "Custom\0😀�");
    assert!(matches!(
        read_packet(&mut wire)?,
        Packet::SetSlot {
            window: 255,
            slot: 0,
            stack: Some(ItemStack {
                id: 264,
                count: 3,
                damage: 0,
                ..
            })
        }
    ));
    let Packet::WindowItems { window, stacks } = read_packet(&mut wire)? else {
        bail!("Expected items");
    };
    assert_eq!(window, 7);
    assert_eq!(stacks.len(), 46);
    assert_eq!(
        stacks[0],
        Some(ItemStack {
            id: 264,
            count: 3,
            damage: 0,
            enchants: Default::default(),
        })
    );
    assert!(matches!(
        read_packet(&mut wire)?,
        Packet::Transaction {
            window: 7,
            action: i16::MIN,
            accepted: false
        }
    ));
    let Packet::Blocks(blocks) = read_packet(&mut wire)? else {
        bail!("Expected batch");
    };
    assert_eq!(blocks.len(), 32767);
    assert!(
        blocks
            .iter()
            .all(|&(p, id, meta)| p == IVec3::new(-15, 100, 34) && id == 1 && meta == 0)
    );
    assert!(matches!(read_packet(&mut wire)?,Packet::Blocks(b) if b.is_empty()));
    assert!(matches!(read_packet(&mut wire)?, Packet::KeepAlive));
    assert_eq!(wire.position(), wire.get_ref().len() as u64);
    Ok(())
}
#[test]
fn signs_and_riding_sentinels() -> anyhow::Result<()> {
    use super::*;
    let pos = IVec3::new(-19, 65, 16);
    let lines = [
        "Hello".into(),
        "é".into(),
        "123456789012345".into(),
        String::new(),
    ];
    let bytes = update_sign(pos, &lines)?;
    assert!(
        matches!(read_packet(&mut bytes.as_slice())?,Packet::Sign {pos:p,lines:l} if p==pos && l==lines)
    );
    assert!(update_sign(pos, &std::array::from_fn(|_| "1234567890123456".into())).is_err());
    let bytes = riding(
        Pose {
            feet: DVec3::new(100., 64., 100.),
            yaw: 30.,
            pitch: -10.,
        },
        DVec3::new(0.1, 0., -0.2),
        false,
    )?;
    let mut read = &bytes[1..];
    assert_eq!(bytes[0], 13);
    assert_eq!(read.read_java_double()?, 0.1);
    assert_eq!(read.read_java_double()?, -999.);
    assert_eq!(read.read_java_double()?, -999.);
    assert_eq!(read.read_java_double()?, -0.2);
    assert_eq!(read.read_java_float()?, 30.);
    Ok(())
}
#[test]
fn explosion_keeps_framing() -> anyhow::Result<()> {
    use super::*;
    let mut bytes = vec![60];
    for value in [1.25_f64, 64.5, -3.75] {
        bytes.write_java_double(value)?;
    }
    bytes.write_java_float(4.)?;
    bytes.write_java_int(2)?;
    bytes.extend([1, 2, 3, 255, 0, 1]);
    bytes.push(0); // next keepalive
    let mut read = std::io::Cursor::new(bytes);
    assert!(
        matches!(read_packet(&mut read)?, Packet::Explosion {position:p,strength:4.,ref blocks} if blocks.len()==2 && p == DVec3::new(1.25,64.5,-3.75))
    );
    assert!(matches!(read_packet(&mut read)?, Packet::KeepAlive));
    Ok(())
}

#[test]
fn spawn_and_equipment_items() -> Result<()> {
    let mut bytes = vec![20];
    bytes.extend(42_i32.to_be_bytes());
    bytes.write_java_string16("Remote")?;
    for _ in 0..3 {
        bytes.extend(0_i32.to_be_bytes());
    }
    bytes.extend([0, 0]);
    bytes.extend(267_i16.to_be_bytes());
    for slot in 0_i16..5 {
        bytes.push(5);
        bytes.extend(42_i32.to_be_bytes());
        bytes.extend(slot.to_be_bytes());
        bytes.extend((if slot == 0 { 261_i16 } else { 314_i16 - slot }).to_be_bytes());
        bytes.extend(23_i16.to_be_bytes());
    }
    bytes.push(5);
    bytes.extend(42_i32.to_be_bytes());
    bytes.extend(0_i16.to_be_bytes());
    bytes.extend((-1_i16).to_be_bytes());
    bytes.extend(0_i16.to_be_bytes());
    bytes.push(0);
    let mut read = &bytes[..];
    let mut entities = crate::entities::Entities::default();
    let now = std::time::Instant::now();
    for step in 0..7 {
        let Packet::Entity(update) = read_packet(&mut read)? else {
            panic!("equipment discarded");
        };
        entities.apply(update, now)?;
        if step == 0 {
            assert_eq!(entities.tracked[&42].equipment[0].unwrap().id, 267);
        }
        if step == 5 {
            let e = &entities.tracked[&42];
            assert_eq!(e.equipment[0].unwrap().id, 261);
            for slot in 0..5 {
                assert_eq!(e.equipment[slot].unwrap().damage, 23);
            }
        }
    }
    assert!(entities.tracked[&42].equipment[0].is_none());
    assert!(matches!(read_packet(&mut read)?, Packet::KeepAlive));
    assert!(read.is_empty());
    entities.apply(Update::Remove(42), now)?;
    entities.apply(
        Update::Spawn {
            id: 42,
            kind: Kind::Player("Replacement".into()),
            position: DVec3::ZERO,
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        },
        now,
    )?;
    assert!(entities.tracked[&42].equipment.iter().all(Option::is_none));
    Ok(())
}
#[test]
fn drop_and_piston_packets_align() -> Result<()> {
    let mut bytes = vec![21];
    bytes.extend(5_i32.to_be_bytes());
    bytes.extend(1_i16.to_be_bytes());
    bytes.push(1);
    bytes.extend(0_i16.to_be_bytes());
    for _ in 0..3 {
        bytes.extend(32_i32.to_be_bytes());
    }
    bytes.extend([128, 127, 224]);
    bytes.push(54);
    bytes.extend((-17_i32).to_be_bytes());
    bytes.extend(64_i16.to_be_bytes());
    bytes.extend(15_i32.to_be_bytes());
    bytes.extend([1, 5, 0]);
    let mut read = &bytes[..];
    let Packet::Entity(Update::MovingSpawn { velocity, .. }) = read_packet(&mut read)? else {
        panic!("drop lost");
    };
    assert_eq!(velocity, DVec3::new(-1., 127. / 128., -0.25));
    assert!(
        matches!(read_packet(&mut read)?,Packet::BlockAction { pos,action:1,parameter:5 } if pos==IVec3::new(-17,64,15))
    );
    assert!(matches!(read_packet(&mut read)?, Packet::KeepAlive));
    assert!(read.is_empty());
    Ok(())
}
use super::*;

#[test]
fn sign_and_object_packets_align() -> Result<()> {
    let mut bytes = vec![130];
    bytes.extend((-17_i32).to_be_bytes());
    bytes.extend(64_i16.to_be_bytes());
    bytes.extend(15_i32.to_be_bytes());
    for line in ["Fence", "Torch", "Sign", "Boat"] {
        bytes.write_java_string16(line)?;
    }
    bytes.push(21);
    bytes.extend(7_i32.to_be_bytes());
    bytes.extend(344_i16.to_be_bytes());
    bytes.push(21);
    bytes.extend(0_i16.to_be_bytes());
    for _ in 0..3 {
        bytes.extend(32_i32.to_be_bytes());
    }
    bytes.extend([0; 3]);
    bytes.push(23);
    bytes.extend(8_i32.to_be_bytes());
    bytes.push(60);
    for _ in 0..3 {
        bytes.extend(32_i32.to_be_bytes());
    }
    bytes.extend(1_i32.to_be_bytes());
    bytes.extend(8000_i16.to_be_bytes());
    bytes.extend(4000_i16.to_be_bytes());
    bytes.extend(0_i16.to_be_bytes());
    bytes.push(0);
    let mut reader = &bytes[..];
    let Packet::Sign { pos, lines } = read_packet(&mut reader)? else {
        panic!("sign discarded");
    };
    assert_eq!(pos, IVec3::new(-17, 64, 15));
    assert_eq!(lines, ["Fence", "Torch", "Sign", "Boat"]);
    let Packet::Entity(Update::MovingSpawn { spawn, velocity }) = read_packet(&mut reader)? else {
        panic!("item lost");
    };
    assert_eq!(velocity, DVec3::ZERO);
    assert!(matches!(
        *spawn,
        Update::Spawn {
            kind: Kind::Item {
                id: 344,
                count: 21,
                ..
            },
            ..
        }
    ));
    let Packet::Entity(Update::MovingSpawn { spawn, velocity }) = read_packet(&mut reader)? else {
        panic!("arrow lost");
    };
    assert_eq!(velocity, DVec3::new(1., 0.5, 0.));
    let Update::Spawn {
        kind: Kind::Object { kind: 60 },
        yaw,
        pitch,
        ..
    } = *spawn
    else {
        panic!("arrow lost");
    };
    assert!((yaw - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
    assert!((pitch - 0.5_f32.atan()).abs() < 1e-6);
    assert!(matches!(read_packet(&mut reader)?, Packet::KeepAlive));
    Ok(())
}
use crate::terrain::Terrain;
use std::io::Cursor;

#[test]
fn velocity_and_respawn_packets_align() -> Result<()> {
    let mut bytes = vec![28];
    bytes.extend(7_i32.to_be_bytes());
    bytes.extend((-32000_i16).to_be_bytes());
    bytes.extend(2400_i16.to_be_bytes());
    bytes.extend(1_i16.to_be_bytes());
    bytes.extend([9, 255, 8, 0, 0, 0]);
    let mut read = Cursor::new(bytes);
    let Packet::Velocity { entity, velocity } = read_packet(&mut read)? else {
        panic!("Expected velocity")
    };
    assert_eq!(entity, 7);
    assert_eq!(velocity, DVec3::new(-4., 0.3, 0.000125));
    assert!(matches!(read_packet(&mut read)?, Packet::Respawn(Some(-1))));
    assert!(matches!(read_packet(&mut read)?, Packet::Health(0)));
    assert!(matches!(read_packet(&mut read)?, Packet::KeepAlive));
    assert!(read_packet(&mut Cursor::new(vec![28, 0, 0, 0, 7, 0])).is_err());
    Ok(())
}

#[test]
fn interaction_packets_match_wire() -> Result<()> {
    assert_eq!(
        digging(2, IVec3::new(-1, 127, 2), 5)?,
        vec![14, 2, 255, 255, 255, 255, 127, 0, 0, 0, 2, 5]
    );
    assert!(digging(0, IVec3::new(0, 128, 0), 0).is_err());
    assert!(digging(0, IVec3::ZERO, 6).is_err());
    assert_eq!(use_entity(1, 2, true), vec![7, 0, 0, 0, 1, 0, 0, 0, 2, 1]);
    assert_eq!(
        use_item(None, None),
        vec![
            15, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255
        ]
    );
    assert_eq!(
        window_click(1, 27, 1, 2, false, None),
        vec![102, 1, 0, 27, 1, 0, 2, 0, 255, 255]
    );
    let mut bytes = vec![
        100, 1, 0, 0, 5, b'C', 0xc0, 0x80, b'x', b'!', 27, 106, 1, 0, 2, 0, 105, 1, 0, 0, 0, 99,
        101, 1, 0,
    ];
    let mut r = Cursor::new(std::mem::take(&mut bytes));
    let Packet::OpenWindow { title, .. } = read_packet(&mut r)? else {
        panic!()
    };
    assert_eq!(title, "C\0x!");
    assert!(matches!(
        read_packet(&mut r)?,
        Packet::Transaction {
            accepted: false,
            action: 2,
            ..
        }
    ));
    assert!(matches!(
        read_packet(&mut r)?,
        Packet::WindowProgress { value: 99, .. }
    ));
    assert!(matches!(read_packet(&mut r)?, Packet::CloseWindow(1)));
    assert!(matches!(read_packet(&mut r)?, Packet::KeepAlive));
    Ok(())
}
#[test]
fn handshake_and_login_wire_bytes() -> Result<()> {
    assert_eq!(handshake("Hyd")?, vec![2, 0, 3, 0, 72, 0, 121, 0, 100]);
    assert_eq!(
        login("Hyd")?,
        // The final byte is HYDRA_LOGIN_DIMENSION (bits 00 00 01 01), not dimension 0.
        vec![
            1, 0, 0, 0, 14, 0, 3, 0, 72, 0, 121, 0, 100, 0, 0, 0, 0, 0, 0, 0, 0, 5
        ]
    );
    let quit = quit();
    assert_eq!(quit.len(), 3 + 16);
    assert!(
        matches!(read_packet(&mut &quit[..])?, Packet::Disconnect(reason) if reason == "Quitting")
    );
    // A held slot off the hotbar is ignored, not an error.
    assert!(matches!(
        read_packet(&mut &[16, 0, 9][..])?,
        Packet::Ignored
    ));
    assert!(matches!(
        read_packet(&mut &[16, 0, 8][..])?,
        Packet::HeldSlot(8)
    ));
    Ok(())
}

#[test]
fn partial_chunks_cross_boundaries() -> Result<()> {
    let data = [
        1, 2, 3, 4, 5, 6, 7, 8, 0x21, 0x43, 0x65, 0x87, 0x98, 0xba, 0xdc, 0xfe, 0xf0, 0xd2, 0xb4,
        0x96,
    ];
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(&data)?;
    let compressed = encoder.finish()?;
    let mut bytes = vec![51];
    bytes.extend((-1_i32).to_be_bytes());
    bytes.extend(64_i16.to_be_bytes());
    bytes.extend(15_i32.to_be_bytes());
    bytes.extend([1, 1, 1]);
    bytes.extend((compressed.len() as i32).to_be_bytes());
    bytes.extend(compressed);
    // A following keepalive must remain intact after the chunk decoder.
    bytes.push(0);
    let mut stream = Cursor::new(bytes);
    let Packet::Chunk(region) = read_packet(&mut stream)? else {
        bail!("Expected a chunk");
    };
    assert!(matches!(read_packet(&mut stream)?, Packet::KeepAlive));
    let mut terrain = Terrain::empty();
    terrain.apply_region(&region)?;
    assert_eq!(terrain.chunks.len(), 4);
    for (pos, id, state, light, sky) in [
        (IVec3::new(-1, 64, 15), 1, 1, 8, 0),
        (IVec3::new(-1, 65, 15), 2, 2, 9, 15),
        (IVec3::new(-1, 64, 16), 3, 3, 10, 2),
        (IVec3::new(0, 64, 15), 5, 5, 12, 4),
        (IVec3::new(0, 65, 16), 8, 8, 15, 9),
    ] {
        let chunk = &terrain.chunks[&(pos.x.div_euclid(16), pos.z.div_euclid(16))];
        assert_eq!(chunk.get_block(pos), (id, state));
        assert_eq!(chunk.get_block_light(pos), light);
        assert_eq!(chunk.get_sky_light(pos), sky);
    }
    assert_eq!(terrain.block(IVec3::new(-2, 64, 15)), 0);
    Ok(())
}

#[test]
fn clipped_chunks_make_no_ghost_blocks() -> Result<()> {
    // Generated by scripts/TraceVanillaClippedChunks.java using the actual
    // Beta server Chunk.getChunkData, not a replica of our decoder's layout.
    let mut stream =
        Cursor::new(include_bytes!("../../../tests/fixtures/beta-clipped-chunks.bin").as_slice());
    for (origin_y, height, width) in [
        (0, 256, 2),
        (126, 4, 2),
        (127, 3, 2),
        (-2, 4, 2),
        (128, 4, 2),
        (-4, 4, 2),
        (32767, 4, 2),
        (0, 256, 16),
        (120, 16, 16),
    ] {
        let Packet::Chunk(region) = read_packet(&mut stream)? else {
            bail!("Expected chunk at Y={origin_y}, height={height}");
        };
        assert_eq!(region.origin, IVec3::new(-1, origin_y, 15));
        assert_eq!(region.size, IVec3::new(width, height, width));
        assert!(matches!(read_packet(&mut stream)?, Packet::KeepAlive));
        let mut terrain = Terrain::empty();
        // Existing solid terrain verifies that server-sent air clears blocks.
        for cx in -1..=0 {
            for cz in 0..=1 {
                let mut chunk = crate::chunk::Chunk::new();
                std::sync::Arc::make_mut(&mut chunk).block.fill(1);
                terrain.chunks.insert((cx, cz), chunk);
            }
        }
        terrain.apply_region(&region)?;
        let start = origin_y.max(0);
        let end = (origin_y + height).min(128);
        for x in -1_i32..width - 1 {
            for z in 15_i32..15 + width {
                let chunk = &terrain.chunks[&(x.div_euclid(16), z.div_euclid(16))];
                for y in 0..128 {
                    let pos = IVec3::new(x, y, z);
                    let column = x.rem_euclid(16) * 16 + z.rem_euclid(16);
                    let expected_id = if (start..end).contains(&y) {
                        ((column + y) % 41) as u8
                    } else {
                        1
                    };
                    assert_eq!(
                        chunk.get_block(pos).0,
                        expected_id,
                        "{pos:?}, origin={origin_y}, height={height}"
                    );
                    let copied_nibble = end > start
                        && (start / 2..start / 2 + (end - start) / 2).contains(&(y / 2));
                    let (meta, light, sky) = if copied_nibble {
                        if y % 2 == 0 { (1, 5, 9) } else { (2, 6, 10) }
                    } else {
                        (0, 0, 15)
                    };
                    assert_eq!(chunk.get_block(pos).1, meta);
                    assert_eq!(chunk.get_block_light(pos), light);
                    assert_eq!(chunk.get_sky_light(pos), sky);
                }
            }
        }
    }
    assert_eq!(stream.position(), stream.get_ref().len() as u64);
    Ok(())
}

#[test]
fn unused_packets_keep_stream_aligned() -> Result<()> {
    let mut bytes = vec![24];
    bytes.extend([0; 19]);
    // Metadata: byte, UTF-16 string, item stack, then terminator.
    bytes.extend([0, 12, 0x81, 0, 1, 0, b'A', 0xa2, 0, 1, 1, 0, 0, 127]);
    bytes.push(104);
    bytes.extend([0, 0, 2, 0xff, 0xff, 0, 1, 3, 0, 0]);
    bytes.push(100);
    bytes.extend([1, 0, 0, 3, b'B', b'o', b'x', 27]);
    bytes.push(0);
    let mut stream = Cursor::new(bytes);
    assert!(matches!(
        read_packet(&mut stream)?,
        Packet::Entity(Update::Spawn { .. })
    ));
    assert!(matches!(
        read_packet(&mut stream)?,
        Packet::WindowItems { .. }
    ));
    assert!(matches!(
        read_packet(&mut stream)?,
        Packet::OpenWindow {
            id: 1,
            slots: 27,
            ..
        }
    ));
    assert!(matches!(read_packet(&mut stream)?, Packet::KeepAlive));
    assert_eq!(stream.position(), stream.get_ref().len() as u64);
    Ok(())
}

#[test]
fn stance_orders_produce_feet() -> Result<()> {
    for (first, second) in [(64.0_f64, 65.62_f64), (65.62_f64, 64.0_f64)] {
        let mut bytes = vec![13];
        for value in [3.0_f64, first, second, -7.0] {
            bytes.extend(value.to_be_bytes());
        }
        bytes.extend(90_f32.to_be_bytes());
        bytes.extend(10_f32.to_be_bytes());
        bytes.push(0);
        let Packet::Position(pose) = read_packet(&mut &bytes[..])? else {
            bail!("Expected position");
        };
        assert_eq!(pose.feet, DVec3::new(3., 64., -7.));
        let reply = position(pose)?;
        assert_eq!(&reply[9..17], &64.0_f64.to_be_bytes());
        assert_eq!(&reply[17..25], &65.62_f64.to_be_bytes());
    }
    Ok(())
}

#[test]
fn malformed_packets_fail_explicitly() {
    assert!(read_packet(&mut &[254_u8][..]).is_err());
    let mut bytes = vec![51];
    bytes.extend([0; 10]);
    bytes.extend([15, 127, 15]);
    bytes.extend((-1_i32).to_be_bytes());
    assert!(read_packet(&mut &bytes[..]).is_err());
    bytes.truncate(11);
    bytes.extend([15, 255, 15]);
    assert!(read_packet(&mut &bytes[..]).is_err());
}

#[test]
fn entity_deltas_and_metadata_align() -> Result<()> {
    let mut bytes = vec![24];
    bytes.extend(37_i32.to_be_bytes());
    bytes.push(90);
    for coordinate in [-48_i32, 2048, 16] {
        bytes.extend(coordinate.to_be_bytes());
    }
    bytes.extend([192, 8, 0, 2, 16, 14, 127]);
    bytes.push(33);
    bytes.extend(37_i32.to_be_bytes());
    bytes.extend([224, 0, 16, 128, 255]);
    bytes.push(0);
    let mut reader = &bytes[..];
    let Packet::Entity(Update::Spawn {
        id,
        position,
        yaw,
        metadata,
        ..
    }) = read_packet(&mut reader)?
    else {
        bail!("Expected entity spawn");
    };
    assert_eq!(id, 37);
    assert_eq!(position, DVec3::new(-1.5, 64., 0.5));
    assert!((yaw + std::f32::consts::FRAC_PI_2).abs() < 1e-6);
    assert_eq!(metadata.get(&16), Some(&14));
    let Packet::Entity(Update::Relative { delta, look, .. }) = read_packet(&mut reader)? else {
        bail!("Expected entity movement");
    };
    assert_eq!(delta, DVec3::new(-1., 0., 0.5));
    let (yaw, pitch) = look.unwrap();
    assert!((yaw + std::f32::consts::PI).abs() < 1e-6);
    assert!((pitch + 1.40625_f32.to_radians()).abs() < 1e-7);
    assert!(matches!(read_packet(&mut reader)?, Packet::KeepAlive));
    assert!(reader.is_empty());
    Ok(())
}

#[test]
fn grounded_position_sets_flag() -> Result<()> {
    let bytes = position_with_ground(
        Pose {
            feet: DVec3::new(1., 64., 2.),
            yaw: 0.,
            pitch: 0.,
        },
        true,
    )?;
    assert_eq!(bytes.len(), 42);
    assert_eq!(bytes[41], 1);
    Ok(())
}

#[test]
fn establish_channel_reads_host_port_version_and_token() -> Result<()> {
    let bytes = establish_channel("hydra.example.net", 25570, 1, "0123abcd")?;
    assert_eq!(&bytes[..3], &[252, 0, 17]);
    match read_packet(&mut &bytes[..])? {
        Packet::EstablishChannel {
            host,
            port,
            protocol_version,
            token,
        } => assert_eq!(
            (host.as_str(), port, protocol_version, token.as_str()),
            ("hydra.example.net", 25570, 1, "0123abcd")
        ),
        other => panic!("{other:?}"),
    }
    let longest = "h".repeat(HYDRA_CHANNEL_HOST_LIMIT);
    assert!(read_packet(&mut &establish_channel(&longest, 1, 1, "t")?[..]).is_ok());
    let too_long = "h".repeat(HYDRA_CHANNEL_HOST_LIMIT + 1);
    assert!(read_packet(&mut &establish_channel(&too_long, 1, 1, "t")?[..]).is_err());
    let long_token = "t".repeat(HYDRA_CHANNEL_TOKEN_LIMIT + 1);
    assert!(read_packet(&mut &establish_channel("h", 1, 1, &long_token)?[..]).is_err());
    Ok(())
}
