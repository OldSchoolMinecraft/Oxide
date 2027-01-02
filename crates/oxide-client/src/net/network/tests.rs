#[test]
fn tick_budget_defers_after_stall() -> Result<()> {
    let interval = Duration::from_millis(50);
    let now = Instant::now() - Duration::from_secs(1);
    let mut next_tick = now - interval * 30;
    let mut ticks = 0;
    for remaining in (0..=10).rev() {
        // Ticks that begin once the time is spent: one, whole, and the rest later.
        let ran = run_local_ticks(&mut next_tick, false, now, now, |_| {
            ticks += 1;
            Ok(false)
        })?;
        assert_eq!(ran, 1);
        assert_eq!(ticks, 11 - remaining);
        assert_eq!(next_tick, now + interval - interval * remaining);
    }
    let ran = run_local_ticks(&mut next_tick, false, now, now, |_| {
        panic!("a tick before its deadline");
    })?;
    assert_eq!(ran, 0);
    // A tick in parts is counted once, at its end, and takes one interval.
    let now = next_tick;
    let mut left = 3;
    for part in 1..=3 {
        let ran = run_local_ticks(&mut next_tick, part > 1, now, now, |_| {
            left -= 1;
            Ok(left > 0)
        })?;
        assert_eq!(ran, u32::from(part == 3));
        assert_eq!(next_tick, now + interval);
    }
    Ok(())
}

#[test]
fn remote_mount_and_sleep_state() -> Result<()> {
    use super::*;
    use crate::entities::{Kind, Update};
    let (mut session, packets, sent, _peer) = packet_session()?;
    session.entities.own_id = Some(7);
    session
        .terrain
        .chunks
        .insert((0, 0), crate::chunk::Chunk::new());
    let bed = IVec3::new(8, 64, 8);
    session.terrain.set_remote_block(bed, 26, 3);
    for (id, kind) in [
        (8, Kind::Player("Rider".into())),
        (12, Kind::Object { kind: 1 }),
    ] {
        deliver(
            &mut session,
            &packets,
            Packet::Entity(Update::Spawn {
                id,
                kind,
                position: bed.as_dvec3(),
                yaw: 0.,
                pitch: 0.,
                metadata: Default::default(),
            }),
        )?;
    }
    deliver(
        &mut session,
        &packets,
        Packet::Attach {
            entity: 8,
            vehicle: 12,
        },
    )?;
    assert_eq!(session.entities.tracked[&8].riding, Some(12));
    let now = Instant::now() + Duration::from_millis(50);
    session.entities.advance(now, &session.terrain);
    let expected = crate::entity_pose::rider_feet(&session.entities.tracked[&12], now);
    assert!(
        session.entities.tracked[&8]
            .transform(now)
            .0
            .abs_diff_eq(expected, 1e-8)
    );
    deliver(&mut session, &packets, Packet::Entity(Update::Remove(12)))?;
    assert_eq!(session.entities.tracked[&8].riding, None);
    deliver(
        &mut session,
        &packets,
        Packet::Sleep {
            entity: 8,
            pos: bed,
        },
    )?;
    assert_eq!(session.entities.tracked[&8].sleeping, Some(bed));
    deliver(
        &mut session,
        &packets,
        Packet::Animation { entity: 8, kind: 3 },
    )?;
    assert_eq!(session.entities.tracked[&8].sleeping, None);
    deliver(
        &mut session,
        &packets,
        Packet::Sleep {
            entity: 7,
            pos: bed,
        },
    )?;
    session.wake()?;
    assert_eq!(sent.try_recv()?, [19, 0, 0, 0, 7, 3]);
    assert_eq!(
        session.sleeping,
        Some(bed),
        "Java waits for the wake animation packet"
    );
    let start = Instant::now();
    session.sleep_tick = start;
    session.advance_sleep(start + Duration::from_millis(250));
    assert_eq!(
        session.sleep_timer, 5,
        "EntityPlayer.sleepTimer counts in bed"
    );
    deliver(
        &mut session,
        &packets,
        Packet::Animation { entity: 7, kind: 3 },
    )?;
    assert_eq!(session.sleeping, None);
    assert_eq!(
        session.sleep_timer, 100,
        "wakeUpPlayer(false, ..) starts the lightening"
    );
    session.advance_sleep(start + Duration::from_millis(750));
    assert_eq!(session.sleep_timer, 0);
    Ok(())
}
#[test]
fn predicted_edits_reach_mesher() -> Result<()> {
    use super::*;
    let (mut s, _packets, _, _peer) = packet_session()?;
    s.terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    let pos = IVec3::new(8, 64, 8);
    s.terrain.set_remote_block(pos - IVec3::Y, 1, 0);
    let mut stream = crate::chunk_stream::ChunkStream::new()?;
    // A pre-edit job must never overwrite the predicted edit when it finishes.
    stream.invalidate(&s.terrain, (0, 0));
    stream.dispatch(&s.terrain, (0, 0))?;
    for place in [true, false] {
        let plan = crate::placement::Placement {
            blocks: vec![(pos, 35, 14)],
        };
        let hit = crate::targeting::BlockHit {
            pos,
            face: 1,
            state: (35, 14),
            bounds: crate::shapes::selection(pos, 35, 14).unwrap(),
            distance: 2.,
        };
        if place {
            assert!(s.predict_placement(&plan, Instant::now()));
        } else {
            assert!(s.predict_break(hit, Instant::now()));
        }
        // A single edit remeshes only the sections around it.
        let marked = s.dirty.sections(&(0, 0));
        assert_ne!(marked, 0);
        assert_ne!(marked, crate::terrain::ALL_SECTIONS);
        for (key, sections) in std::mem::take(&mut s.dirty) {
            stream.invalidate_sections(&s.terrain, key, sections);
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            stream.dispatch(&s.terrain, (0, 0))?;
            if let Some((key, sections)) = stream.next_ready()? {
                assert_eq!(key, (0, 0));
                let rebuilt = sections
                    .iter()
                    .fold(0, |mask, section| mask | 1 << section.section);
                // A pending full-column job folds into the same rebuild.
                assert_eq!(rebuilt & marked, marked);
                for section in &sections {
                    let expected =
                        crate::mesh::PreparedChunk::new(&crate::mesh::Mesh::build_section(
                            &s.terrain,
                            (0, 0),
                            usize::from(section.section),
                        ))
                        .opaque;
                    let prepared = &section.prepared;
                    assert_eq!(prepared.opaque.indices, expected.indices);
                    assert_eq!(
                        bytemuck::cast_slice::<_, u8>(&prepared.opaque.vertices),
                        bytemuck::cast_slice::<_, u8>(&expected.vertices)
                    );
                }
                break;
            }
            ensure!(
                Instant::now() < deadline,
                "predicted mesh did not reach upload queue"
            );
            thread::sleep(Duration::from_millis(1));
        }
    }
    Ok(())
}
#[test]
fn lightning_fire_is_local_and_expires() -> Result<()> {
    let (mut s, packets, _, _peer) = packet_session()?;
    for x in -1..=1 {
        for z in -1..=1 {
            s.terrain.chunks.insert((x, z), crate::chunk::Chunk::new());
        }
    }
    let pos = IVec3::new(8, 64, 8);
    s.terrain.set_remote_block(pos - IVec3::Y, 1, 0);
    deliver(
        &mut s,
        &packets,
        Packet::Lightning {
            id: 9,
            kind: 1,
            position: pos.as_dvec3(),
        },
    )?;
    let now = Instant::now();
    s.advance_lightning(now, 2);
    assert_eq!(s.terrain.block(pos), 51);
    assert!(s.dirty.contains(&(0, 0)));
    s.expire_block_predictions(now + Duration::from_secs(5));
    assert_eq!(s.terrain.block(pos), 0);
    s.lightning.clear();
    s.lightning
        .push(crate::lightning::Strike::new(pos.as_dvec3(), 173, now));
    s.advance_lightning(now, 2);
    assert_eq!(s.terrain.block(pos), 51);
    deliver(&mut s, &packets, Packet::Blocks(vec![(pos, 51, 0)]))?;
    s.expire_block_predictions(now + Duration::from_secs(5));
    assert_eq!(
        s.terrain.block(pos),
        51,
        "confirmed fire belongs to the server"
    );
    deliver(&mut s, &packets, Packet::Blocks(vec![(pos, 0, 0)]))?;
    assert_eq!(s.terrain.block(pos), 0);
    Ok(())
}
#[test]
fn placement_predicts_and_reconciles() -> Result<()> {
    use super::*;
    let (mut s, packets, _, _peer) = packet_session()?;
    s.terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    let base = IVec3::new(8, 63, 8);
    let pos = base + IVec3::Y;
    s.terrain.set_remote_block(base, 1, 0);
    let hit = crate::targeting::BlockHit {
        pos: base,
        face: 1,
        state: (1, 0),
        bounds: crate::shapes::selection(base, 1, 0).unwrap(),
        distance: 2.,
    };
    let stack = crate::inventory::ItemStack {
        id: 35,
        count: 16,
        damage: 14,
    };
    s.inventory.slots[36] = Some(stack);
    let plan =
        crate::placement::plan(&s.terrain, hit, stack, DVec3::new(10., 64., 10.), 0.).unwrap();
    let now = Instant::now();
    assert!(s.predict_placement(&plan, now));
    assert_eq!(
        s.terrain.block_state(pos),
        (35, 14),
        "placement must appear before server reply"
    );
    assert_eq!(s.inventory.slots[36], Some(stack));
    deliver(&mut s, &packets, Packet::Blocks(vec![(pos, 35, 14)]))?;
    assert!(s.block_predictions.is_empty());
    s.expire_block_predictions(now + Duration::from_secs(5));
    assert_eq!(s.terrain.block_state(pos), (35, 14));

    s.terrain.set_remote_block(pos, 8, 3);
    assert!(s.predict_placement(&plan, now));
    s.expire_block_predictions(now + Duration::from_secs(4));
    assert_eq!(
        s.terrain.block_state(pos),
        (8, 3),
        "timeout must restore displaced liquid metadata"
    );

    s.terrain.set_remote_block(pos, 0, 0);
    assert!(s.predict_placement(&plan, now));
    deliver(&mut s, &packets, Packet::Blocks(vec![(pos, 0, 0)]))?;
    assert_eq!(
        s.terrain.block(pos),
        0,
        "protected placement must be rejected immediately"
    );
    assert!(s.block_predictions.is_empty());

    let door = crate::placement::Placement {
        blocks: vec![(pos, 64, 1), (pos + IVec3::Y, 64, 9)],
    };
    assert!(s.predict_placement(&door, now));
    assert_eq!(s.terrain.block_state(pos + IVec3::Y), (64, 9));
    deliver(&mut s, &packets, Packet::Blocks(vec![(pos, 0, 0)]))?;
    assert_eq!(
        s.terrain.block(pos + IVec3::Y),
        0,
        "rejecting a two-block placement must also remove its other half"
    );
    assert!(s.block_predictions.is_empty());
    assert!(s.predict_placement(&door, now));
    s.expire_block_predictions(now + Duration::from_secs(4));
    assert_eq!(s.terrain.block(pos), 0);
    assert_eq!(s.terrain.block(pos + IVec3::Y), 0);

    assert!(s.predict_placement(&door, now));
    deliver(
        &mut s,
        &packets,
        Packet::ChunkState {
            cx: 0,
            cz: 0,
            loaded: false,
        },
    )?;
    assert!(s.block_predictions.is_empty());
    s.expire_block_predictions(now + Duration::from_secs(5));
    assert!(!s.terrain.chunks.contains_key(&(0, 0)));
    Ok(())
}

#[test]
fn slab_on_slab_predicts_a_double_slab() -> Result<()> {
    use super::*;
    let (mut s, packets, _, _peer) = packet_session()?;
    s.terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    let below = IVec3::new(8, 63, 8);
    let pos = below + IVec3::Y;
    let slab = crate::block::SLAB;
    let plan = crate::placement::Placement {
        blocks: vec![(pos, slab, 2)],
    };
    let now = Instant::now();
    s.terrain.set_remote_block(below, slab, 2);
    assert!(s.predict_placement(&plan, now));
    assert_eq!(s.terrain.block(pos), 0, "no slab shows above the pair");
    assert_eq!(s.terrain.block_state(below), (crate::block::DOUBLE_SLAB, 2));
    deliver(
        &mut s,
        &packets,
        Packet::Blocks(vec![(below, crate::block::DOUBLE_SLAB, 2), (pos, 0, 0)]),
    )?;
    assert!(s.block_predictions.is_empty());

    // Another kind of slab below stays as it is.
    s.terrain.set_remote_block(below, slab, 1);
    assert!(s.predict_placement(&plan, now));
    assert_eq!(s.terrain.block_state(pos), (slab, 2));
    assert_eq!(s.terrain.block_state(below), (slab, 1));
    Ok(())
}

#[test]
fn stale_echo_keeps_predicted_break() -> Result<()> {
    use super::*;
    let (mut s, packets, _, _peer) = packet_session()?;
    s.terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    let pos = IVec3::new(8, 64, 8);
    let plan = crate::placement::Placement {
        blocks: vec![(pos, 1, 0)],
    };
    let hit = crate::targeting::BlockHit {
        pos,
        face: 1,
        state: (1, 0),
        bounds: crate::shapes::selection(pos, 1, 0).unwrap(),
        distance: 2.,
    };
    let now = Instant::now();
    assert!(s.predict_placement(&plan, now));
    assert!(s.predict_break(hit, now));
    assert_eq!(s.terrain.block(pos), 0);
    deliver(&mut s, &packets, Packet::Blocks(vec![(pos, 1, 0)]))?;
    assert_eq!(
        s.terrain.block(pos),
        0,
        "older placement echo must not flash the mined block back in"
    );
    deliver(&mut s, &packets, Packet::Blocks(vec![(pos, 0, 0)]))?;
    assert!(s.block_predictions.is_empty());
    s.expire_block_predictions(now + Duration::from_secs(5));
    assert_eq!(s.terrain.block(pos), 0);

    assert!(s.predict_placement(&plan, now));
    assert!(s.predict_break(hit, now));
    deliver(&mut s, &packets, Packet::Blocks(vec![(pos, 1, 0)]))?;
    s.expire_block_predictions(Instant::now() + Duration::from_secs(5));
    assert_eq!(
        s.terrain.block(pos),
        1,
        "unconfirmed later edits roll back to the latest server-confirmed state"
    );
    Ok(())
}
#[test]
fn breaks_predict_and_reconcile() -> Result<()> {
    use super::*;
    let (mut session, packets, _, _peer) = packet_session()?;
    session
        .terrain
        .chunks
        .insert((0, 0), crate::chunk::Chunk::new());
    let pos = IVec3::new(15, 64, 8);
    let now = Instant::now();
    let hit = |state| crate::targeting::BlockHit {
        pos,
        face: 1,
        state,
        bounds: crate::shapes::selection(pos, state.0, state.1).unwrap(),
        distance: 2.,
    };
    session.terrain.set_remote_block(pos, 1, 0);
    assert!(session.predict_break(hit((1, 0)), now));
    assert_eq!(
        session.terrain.block(pos),
        0,
        "must disappear before any server packet"
    );
    assert!(
        session.dirty.contains(&(0, 0)) && session.dirty.contains(&(1, 0)),
        "both sides of the chunk boundary need remeshing"
    );
    assert!(
        !session.predict_break(hit((1, 0)), now),
        "duplicate completion must not overwrite rollback state"
    );
    deliver(&mut session, &packets, Packet::Blocks(vec![(pos, 0, 0)]))?;
    assert!(session.block_predictions.is_empty());
    assert_eq!(
        session.changes.last(),
        Some(&(pos, (1, 0), (0, 0))),
        "acceptance must preserve the old block for statistics"
    );
    session.expire_block_predictions(now + Duration::from_secs(5));
    assert_eq!(
        session.terrain.block(pos),
        0,
        "accepted block must stay removed"
    );

    session.terrain.set_remote_block(pos, 63, 3);
    let lines = [
        "original".into(),
        "sign".into(),
        String::new(),
        String::new(),
    ];
    session.terrain.update_sign(pos, lines.clone());
    assert!(session.predict_break(hit((63, 3)), now));
    assert!(session.terrain.sign((pos.x, pos.y, pos.z)).is_none());
    deliver(&mut session, &packets, Packet::Blocks(vec![(pos, 63, 3)]))?;
    assert_eq!(
        session.terrain.block_state(pos),
        (63, 3),
        "protected-block rejection must restore it"
    );
    assert_eq!(session.terrain.sign((pos.x, pos.y, pos.z)), Some(&lines));
    assert!(session.block_predictions.is_empty());

    assert!(session.predict_break(hit((63, 3)), now));
    session.expire_block_predictions(now + Duration::from_millis(3999));
    assert_eq!(session.terrain.block(pos), 0);
    session.expire_block_predictions(now + Duration::from_secs(4));
    assert_eq!(
        session.terrain.block_state(pos),
        (63, 3),
        "Java's 80-tick fallback must restore unconfirmed terrain"
    );
    assert_eq!(session.terrain.sign((pos.x, pos.y, pos.z)), Some(&lines));

    assert!(session.predict_break(hit((63, 3)), now));
    deliver(&mut session, &packets, Packet::Blocks(vec![(pos, 35, 14)]))?;
    session.expire_block_predictions(now + Duration::from_secs(5));
    assert_eq!(
        session.terrain.block_state(pos),
        (35, 14),
        "new authoritative blocks must win"
    );
    assert!(session.terrain.sign((pos.x, pos.y, pos.z)).is_none());
    assert!(
        session.inventory.slots.iter().all(Option::is_none),
        "prediction must not invent drops or tools"
    );
    Ok(())
}
#[test]
fn explosions_and_mount_lifecycle() -> Result<()> {
    use super::*;
    let (mut s, packets, _, _peer) = packet_session()?;
    s.entities.own_id = Some(7);
    s.terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    let p = IVec3::new(15, 64, 8);
    s.terrain.set_remote_block(p, 1, 0);
    deliver(
        &mut s,
        &packets,
        Packet::Explosion {
            position: p.as_dvec3(),
            strength: 4.,
            blocks: vec![p],
        },
    )?;
    assert_eq!(s.terrain.block(p), 0);
    assert!(s.dirty.contains(&(1, 0)));
    assert_eq!(s.explosions[0].2, vec![p]);
    assert_eq!(
        s.sounds
            .iter()
            .filter(|sound| sound.name == "random.explode")
            .count(),
        1
    );
    deliver(
        &mut s,
        &packets,
        Packet::Attach {
            entity: 7,
            vehicle: 12,
        },
    )?;
    assert_eq!(s.vehicle, Some(12));
    deliver(
        &mut s,
        &packets,
        Packet::Entity(crate::entities::Update::Remove(12)),
    )?;
    assert_eq!(s.vehicle, None);
    Ok(())
}
#[test]
#[ignore = "requires an isolated vanilla server running the vehicles regression world"]
fn vanilla_vehicle_riding_motion() -> Result<()> {
    use super::*;
    let mut s = Session::join(&std::env::var("OXIDE_TEST_SERVER")?, "Oxide_Fixture")?;
    fn ride(s: &mut Session, kind: u8) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(15);
        let id = loop {
            s.poll()?;
            s.entities.advance(Instant::now(), &s.terrain);
            if let Some((&id, _)) = s
            .entities
            .tracked
            .iter()
            .find(|(_, e)| matches!(e.kind, crate::entities::Kind::Object { kind: object } if object==kind))
        {
            break id;
        }
            ensure!(Instant::now() < deadline, "Vehicle did not load");
            thread::sleep(Duration::from_millis(20));
        };
        let mut player =
            crate::player::Player::new(s.dismount_position.take().unwrap_or(s.entities.own_feet));
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            s.poll()?;
            s.entities.advance(Instant::now(), &s.terrain);
            if let Some(pose) = s.correction.take() {
                player.teleport(pose.feet);
            }
            let delta = s.entities.tracked[&id].current_position() - player.feet;
            if delta.x * delta.x + delta.z * delta.z < if kind == 10 { 0.2 } else { 9. } {
                break;
            }
            ensure!(
                Instant::now() < deadline,
                "Could not approach vehicle: {:?}",
                player.feet
            );
            let yaw = (-delta.x).atan2(delta.z).to_degrees() as f32;
            player.advance(
                0.05,
                &s.terrain,
                crate::player::Input {
                    forward: 1.,
                    ..Default::default()
                },
                yaw,
            );
            s.update_position(
                Pose {
                    feet: player.feet,
                    yaw,
                    pitch: 0.,
                },
                player.on_ground,
            )?;
            thread::sleep(Duration::from_millis(50));
        }
        s.send(protocol::use_entity(s.entities.own_id.unwrap(), id, false))?;
        let deadline = Instant::now() + Duration::from_secs(5);
        while s.vehicle != Some(id) {
            s.poll()?;
            s.entities.advance(Instant::now(), &s.terrain);
            ensure!(
                Instant::now() < deadline,
                "Vehicle {kind} did not mount at {:?}; target {:?}; attached {:?}",
                s.entities.own_feet,
                s.entities.tracked[&id].current_position(),
                s.vehicle
            );
            thread::sleep(Duration::from_millis(20));
        }
        let start = s.entities.tracked[&id].current_position();
        for _ in 0..40 {
            s.poll()?;
            s.entities.advance(Instant::now(), &s.terrain);
            ensure!(
                s.disconnected.is_none(),
                "Disconnected: {:?}",
                s.disconnected
            );
            s.riding_motion = DVec3::new(0.02, 0., 0.);
            let feet = s.entities.tracked[&id].current_position() - DVec3::Y * 0.8;
            s.update_position(
                Pose {
                    feet,
                    yaw: -90.,
                    pitch: 0.,
                },
                false,
            )?;
            thread::sleep(Duration::from_millis(50));
        }
        s.poll()?;
        s.entities.advance(Instant::now(), &s.terrain);
        ensure!(
            kind == 10 || s.entities.tracked[&id].current_position().distance(start) > 0.05,
            "Mounted vehicle {kind} did not move: start={start:?} end={:?}",
            s.entities.tracked[&id].current_position()
        );
        s.send(protocol::use_entity(s.entities.own_id.unwrap(), id, false))?;
        let deadline = Instant::now() + Duration::from_secs(5);
        while s.vehicle.is_some() {
            s.poll()?;
            s.entities.advance(Instant::now(), &s.terrain);
            ensure!(Instant::now() < deadline, "Vehicle did not dismount");
            thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    }
    if let Ok(kind) = std::env::var("OXIDE_VEHICLE_KIND") {
        ride(&mut s, kind.parse()?)?;
    } else {
        ride(&mut s, 10)?;
        ride(&mut s, 1)?;
    }
    Ok(())
}

#[test]
#[ignore = "requires an isolated vanilla server with Oxide_Fixture opped"]
fn vanilla_sign_text_roundtrip() -> Result<()> {
    let mut s = Session::join(&std::env::var("OXIDE_TEST_SERVER")?, "Oxide_Fixture")?;
    s.send(protocol::chat("/give Oxide_Fixture 323 1")?)?;
    let mut player = crate::player::Player::new(s.spawn.unwrap().feet);
    let deadline = Instant::now() + Duration::from_secs(10);
    let slot = loop {
        s.poll()?;
        if let Some(slot) = s.inventory.slots[36..45]
            .iter()
            .position(|slot| slot.is_some_and(|item| item.id == 323))
        {
            break slot as u8;
        }
        if let Some(pose) = s.correction.take() {
            player.teleport(pose.feet);
        }
        player.advance(0.05, &s.terrain, crate::player::Input::default(), 0.);
        // Beta's queued /give throws the item where the player looks; look down so it lands in reach.
        s.update_position(
            Pose {
                feet: player.feet,
                yaw: 0.,
                pitch: 90.,
            },
            player.on_ground,
        )?;
        ensure!(Instant::now() < deadline, "Sign item was not delivered");
        thread::sleep(Duration::from_millis(50));
    };
    s.select_slot(slot)?;
    let p = player.feet.floor().as_ivec3() - IVec3::Y;
    let hit = crate::targeting::BlockHit {
        pos: p,
        face: 1,
        state: s.terrain.block_state(p),
        distance: 2.,
        bounds: crate::geometry::BoundingBox::CUBE.offset(p.as_dvec3()),
    };
    s.send(protocol::use_item(Some(hit), s.inventory.held()))?;
    let p = p + IVec3::Y;
    let deadline = Instant::now() + Duration::from_secs(5);
    while !matches!(s.terrain.block(p), 63 | 68) {
        s.poll()?;
        s.update_position(
            Pose {
                feet: player.feet,
                yaw: 0.,
                pitch: 0.,
            },
            true,
        )?;
        ensure!(Instant::now() < deadline, "Sign was not placed");
        thread::sleep(Duration::from_millis(50));
    }
    let lines = [
        "Writable".into(),
        "Beta 1.7.3".into(),
        "123456789012345".into(),
        "Done".into(),
    ];
    s.send(protocol::update_sign(p, &lines)?)?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while s.terrain.sign((p.x, p.y, p.z)) != Some(&lines) {
        s.poll()?;
        s.update_position(
            Pose {
                feet: player.feet,
                yaw: 0.,
                pitch: 0.,
            },
            true,
        )?;
        ensure!(
            Instant::now() < deadline,
            "Sign text was not echoed by vanilla"
        );
        thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}
use super::*;
use crate::wire::WriteJavaExt;
use std::{io::Read, net::TcpListener};

type PacketSession = (Session, SyncSender<Packet>, Receiver<Vec<u8>>, TcpStream);

#[test]
#[ignore = "requires run-acceptance.py --server-jar; disposable regression fixture selected by OXIDE_REGRESSION_SCENE"]
fn regression_world_arrives_from_java() -> Result<()> {
    use glam::IVec3;
    let address = std::env::var("OXIDE_TEST_SERVER")?;
    let name = std::env::var("OXIDE_REGRESSION_SCENE")?;
    let data: serde_json::Value =
        serde_json::from_str(include_str!("../../../../../data/regression-scenes.json"))?;
    let scene = data["worlds"]
        .as_array()
        .unwrap()
        .iter()
        .find(|scene| scene["name"] == name)
        .context("Unknown regression world")?;
    let markers: Vec<_> = scene["markers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                IVec3::new(
                    row[0].as_i64().unwrap() as i32,
                    row[1].as_i64().unwrap() as i32,
                    row[2].as_i64().unwrap() as i32,
                ),
                row[3].as_u64().unwrap() as u8,
            )
        })
        .collect();
    let mut session = Session::join(&address, "Oxide_Fixture")?;
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        session.poll()?;
        ensure!(
            session.disconnected.is_none(),
            "Fixture disconnected: {:?}",
            session.disconnected
        );
        let blocks = markers
            .iter()
            .all(|(pos, id)| session.terrain.block(*pos) == *id);
        let signs = name != "save-compatibility"
            || session
                .terrain
                .sign((12, 64, 8))
                .is_some_and(|lines| lines[0] == "Oxide save" && lines[3] == "round trip");
        let vehicle =
            name != "vehicles"
                || session.entities.tracked.values().any(|entity| {
                    matches!(entity.kind, crate::entities::Kind::Object { kind: 10 })
                });
        if blocks && signs && vehicle {
            break;
        }
        ensure!(
            Instant::now() < deadline,
            "Regression fixture {name} did not arrive; blocks={blocks} signs={signs} vehicle={vehicle}"
        );
        session.update_position(session.spawn.unwrap(), true)?;
        thread::sleep(Duration::from_millis(20));
    }
    if name == "save-compatibility" {
        assert_eq!(session.terrain.block_state(IVec3::new(14, 64, 8)), (35, 14));
        let mut player = crate::player::Player::new(session.spawn.unwrap().feet);
        let goal = glam::DVec3::new(6.5, 64., 8.5);
        let deadline = Instant::now() + Duration::from_secs(20);
        let pose = loop {
            session.poll()?;
            ensure!(
                session.disconnected.is_none(),
                "Disconnected approaching saved chest: {:?}",
                session.disconnected
            );
            if let Some(correction) = session.correction.take() {
                player.teleport(correction.feet);
            }
            let delta = goal - player.feet;
            let distance = glam::DVec2::new(delta.x, delta.z).length();
            let yaw = (-delta.x).atan2(delta.z).to_degrees() as f32;
            player.advance(
                crate::player::TICK,
                &session.terrain,
                crate::player::Input {
                    forward: if distance > 0.5 { 1. } else { 0. },
                    ..Default::default()
                },
                yaw,
            );
            let pose = Pose {
                feet: player.feet,
                yaw,
                pitch: 0.,
            };
            session.update_position(pose, player.on_ground)?;
            if distance < 0.75
                && player.on_ground
                && player.velocity.x.abs() + player.velocity.z.abs() < 0.02
            {
                break pose;
            }
            ensure!(Instant::now() < deadline, "Could not walk to saved chest");
            thread::sleep(Duration::from_millis(50));
        };
        let pos = IVec3::new(8, 64, 8);
        session.interact(crate::interactions::Command::Use(Some(
            crate::targeting::BlockHit {
                pos,
                face: 4,
                state: (54, 0),
                distance: 2.,
                bounds: crate::shapes::selection(pos, 54, 0).unwrap(),
            },
        )))?;
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            session.poll()?;
            if let Some(window) = &session.inventory.window
                && window.slots[0].is_some_and(|stack| stack.id == 264 && stack.count == 7)
                && window.slots[1].is_some_and(|stack| stack.id == 278 && stack.damage == 42)
                && window.slots[2]
                    .is_some_and(|stack| stack.id == 35 && stack.damage == 14 && stack.count == 64)
            {
                break;
            }
            ensure!(
                Instant::now() < deadline,
                "Saved chest counts/damage/metadata did not arrive"
            );
            session.update_position(pose, true)?;
            thread::sleep(Duration::from_millis(20));
        }
    }
    println!(
        "JAVA FIXTURE VERIFIED: {name}: {} static markers, sign/vehicle checks where applicable; mechanics and Rust save I/O are separate",
        markers.len()
    );
    Ok(())
}

#[test]
fn full_worker_queue_cancels() -> Result<()> {
    let (sender, _receiver) = mpsc::sync_channel(1);
    sender.send(1)?;
    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = Arc::clone(&stop);
    let worker = thread::spawn(move || send_until_stopped(&sender, 2, &worker_stop));
    stop.store(true, Ordering::Relaxed);
    let started = Instant::now();
    assert!(worker.join().unwrap().is_err());
    assert!(started.elapsed() < Duration::from_secs(1));
    Ok(())
}

#[test]
fn closed_queue_drains_then_disconnects() -> Result<()> {
    let (mut session, packets, _sent, _peer) = packet_session()?;
    packets.send(Packet::Chat("last server message".into()))?;
    drop(packets);
    let deadline = Instant::now() + Duration::from_secs(1);
    while session.disconnected.is_none() {
        session.poll()?;
        ensure!(
            Instant::now() < deadline,
            "Closed event queue stayed connected"
        );
    }
    assert_eq!(session.chat.back().unwrap().0, "last server message");
    assert!(session.connection.is_none());
    Ok(())
}

#[test]
fn drop_joins_reader_with_full_queue() -> Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = listener.local_addr()?;
    let server = thread::spawn(move || -> Result<()> {
        let (mut peer, _) = listener.accept()?;
        peer.set_write_timeout(Some(Duration::from_secs(2)))?;
        peer.set_read_timeout(Some(Duration::from_secs(2)))?;
        let mut bytes = vec![2]; // offline handshake
        bytes.write_java_string16("-")?;
        bytes.push(1); // login: entity id, unused string, seed, dimension
        bytes.extend(1_i32.to_be_bytes());
        bytes.write_java_string16("")?;
        bytes.extend(173_i64.to_be_bytes());
        bytes.push(0);
        for _ in 0..256 {
            bytes.push(3);
            bytes.write_java_string16("queue saturation")?;
        }
        peer.write_all(&bytes)?;
        // Drain until the client shuts down, including its handshake/login.
        let mut buffer = [0; 1024];
        while peer.read(&mut buffer).unwrap_or(0) != 0 {}
        Ok(())
    });
    let connection = Connection::connect(
        &address.to_string(),
        "Queue_Test",
        protocol::Version::Beta173,
    )?;
    // Let the event channel fill without consuming anything.
    thread::sleep(Duration::from_millis(100));
    let started = Instant::now();
    drop(connection);
    assert!(started.elapsed() < Duration::from_secs(1));
    server.join().unwrap()?;
    Ok(())
}

#[test]
fn weather_packets_start_and_stop_rain() -> Result<()> {
    let (mut session, sender, _sent, _peer) = packet_session()?;
    for (reason, expected) in [(1, true), (0, true), (2, false)] {
        let packet = crate::protocol::read_packet(&mut std::io::Cursor::new([70, reason]))?;
        deliver(&mut session, &sender, packet)?;
        assert_eq!(session.raining, expected);
    }
    Ok(())
}

#[test]
fn position_echoed_on_game_thread() -> Result<()> {
    let (mut session, packets, sent, _peer) = packet_session()?;
    let pose = Pose {
        feet: DVec3::new(130.25, 70., -8.5),
        yaw: 90.,
        pitch: 10.,
    };
    deliver(&mut session, &packets, Packet::Position(pose))?;
    assert_eq!(session.correction.map(|p| p.feet), Some(pose.feet));
    assert_eq!(sent.try_recv()?, protocol::position(pose)?);
    assert!(sent.try_recv().is_err(), "exactly one echo");
    Ok(())
}

#[test]
fn position_and_look_packets_echo() -> Result<()> {
    let (mut session, packets, sent, _peer) = packet_session()?;
    session.look = (45., -10.);
    // Packet 11 as some servers send it to place the player: x, y, stance, z, ground.
    let mut bytes = vec![11];
    for v in [-102.5_f64, 64., 65.62, 701.5] {
        bytes.extend(v.to_be_bytes());
    }
    bytes.push(1);
    let packet = protocol::read_packet(&mut &bytes[..])?;
    deliver(&mut session, &packets, packet)?;
    let placed = Pose {
        feet: DVec3::new(-102.5, 64., 701.5),
        yaw: 45.,
        pitch: -10.,
    };
    assert_eq!(session.spawn.map(|p| p.feet), Some(placed.feet));
    assert_eq!(
        session.correction.map(|p| (p.yaw, p.pitch)),
        Some((45., -10.))
    );
    assert_eq!(sent.try_recv()?, protocol::position(placed)?);
    // Packet 12 turns the player without moving them.
    let mut bytes = vec![12];
    bytes.extend(90_f32.to_be_bytes());
    bytes.extend(5_f32.to_be_bytes());
    bytes.push(0);
    let packet = protocol::read_packet(&mut &bytes[..])?;
    deliver(&mut session, &packets, packet)?;
    let turned = session.correction.unwrap();
    assert_eq!(
        (turned.feet, turned.yaw, turned.pitch),
        (placed.feet, 90., 5.)
    );
    assert_eq!(sent.try_recv()?, protocol::position(turned)?);
    Ok(())
}

#[test]
fn socket_open_starts_login_stage() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let (cancel, stage) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU8::new(0)));
    let (c, s) = (cancel.clone(), stage.clone());
    let join = thread::spawn(move || Session::join_cancellable(&address, "Oxide", None, &c, &s));
    let socket = listener.accept().unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while stage.load(Ordering::Relaxed) != 1 {
        assert!(Instant::now() < deadline, "stage stayed at connecting");
        thread::sleep(Duration::from_millis(5));
    }
    cancel.store(true, Ordering::Relaxed);
    // Closing wakes the reader thread; Windows shutdown alone does not.
    drop(socket);
    assert!(join.join().unwrap().is_err());
    assert_eq!(
        stage.load(Ordering::Relaxed),
        1,
        "no login was sent, so no terrain stage"
    );
}

#[test]
fn movement_ticks_at_twenty_hz() {
    let start = Instant::now();
    for fps in [30_u32, 60, 75, 144, 240] {
        let frame = Duration::from_secs(1) / fps;
        let mut last = start;
        let sent = (1..=fps * 10)
            .filter(|&i| {
                let next = next_movement_tick(last, start + frame * i);
                if let Some(next) = next {
                    last = next;
                }
                next.is_some()
            })
            .count();
        assert!((199..=201).contains(&sent), "{fps} fps sent {sent} in 10 s");
    }
    // A stall resumes at the normal rate instead of bursting the missed ticks.
    let stalled = start + Duration::from_secs(2);
    assert_eq!(next_movement_tick(start, stalled), Some(stalled));
    assert_eq!(
        next_movement_tick(stalled, stalled + Duration::from_millis(16)),
        None
    );
}

fn packet_session() -> Result<PacketSession> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let socket = TcpStream::connect(listener.local_addr()?)?;
    let (peer, _) = listener.accept()?;
    let (packets, events) = mpsc::sync_channel(256);
    let (outgoing, sent) = mpsc::sync_channel(256);
    let connection = Connection {
        events,
        outgoing,
        stop: Arc::new(AtomicBool::new(false)),
        socket: Socket::Tcp(socket),
        peer: None,
        dismissed: Arc::default(),
        threads: Vec::new(),
        version: protocol::Version::Beta173,
        address: String::new(),
        username: String::new(),
        hydra: crate::hydra::HydraChannel::default(),
    };
    Ok((Session::from_connection(connection), packets, sent, peer))
}

#[test]
fn self_disguise_needs_server_confirmation() -> Result<()> {
    use crate::entities::Kind;
    let (mut session, packets, sent, _peer) = packet_session()?;
    for message in [
        "/md pig",
        "<Other> [MobDisguise] You have been disguised as a pig!",
        "[MobDisguise] You don't have permission for this mob!",
        "[MobDisguise] You have been disguised as a enderman!",
    ] {
        deliver(&mut session, &packets, Packet::Chat(message.into()))?;
        assert_eq!(session.own_disguise, None);
    }
    for (message, expected) in [
        (
            "§a[MobDisguise] §fYou have been disguised as a pig!",
            Some(Kind::Mob(90)),
        ),
        ("[MobDisguise] Invalid mob type!", Some(Kind::Mob(90))),
        (
            "[MobDisguise] You have been disguised as a cow!",
            Some(Kind::Mob(92)),
        ),
        (
            "[MobDisguise] You have been changed back to human form!",
            None,
        ),
        (
            "[MobDisguise] You are currently disguised as a wolf",
            Some(Kind::Mob(95)),
        ),
        ("[MobDisguise] You are currently NOT disguised!", None),
        (
            "[MobDisguise] You have been disguised as a pig!",
            Some(Kind::Mob(90)),
        ),
        // `/md p Notch`: another player, in the mob's place.
        (
            "[MobDisguise] You have disguised as player Notch",
            Some(Kind::Player("Notch".into())),
        ),
        // Not a name the game could hold: the disguise before it stands.
        (
            "[MobDisguise] You have disguised as player No tch!",
            Some(Kind::Player("Notch".into())),
        ),
        (
            "§a[MobDisguise] §fYou are currently disguised as player Leow_Flow1",
            Some(Kind::Player("Leow_Flow1".into())),
        ),
        (
            "[MobDisguise] You have undisguised as a different player and returned back to normal!",
            None,
        ),
        (
            "[MobDisguise] You have disguised as player Notch",
            Some(Kind::Player("Notch".into())),
        ),
        (
            "[MobDisguise] You have been disguised as a cow!",
            Some(Kind::Mob(92)),
        ),
    ] {
        deliver(&mut session, &packets, Packet::Chat(message.into()))?;
        assert_eq!(session.own_disguise, expected, "{message}");
    }
    deliver(
        &mut session,
        &packets,
        Packet::Chat("[MobDisguise] You have been disguised as a pig!".into()),
    )?;
    deliver(&mut session, &packets, Packet::Respawn(Some(0)))?;
    assert_eq!(session.own_disguise, None);
    assert!(session.entities.tracked.is_empty());
    assert!(
        sent.try_recv().is_err(),
        "self disguise must not send game commands"
    );
    Ok(())
}

/// A Bukkit server wraps a chat line that is too long into two, and MobDisguise's word
/// that a player disguise is off is too long: it is read from both lines together.
#[test]
fn self_disguise_reads_messages_the_server_wrapped() -> Result<()> {
    use crate::{chat_links::tests::bukkit_wrap, entities::Kind};
    let (mut session, packets, _sent, _peer) = packet_session()?;
    let notch = Some(Kind::Player("Notch".into()));
    let back = bukkit_wrap(
        "[MobDisguise] You have undisguised as a different player and returned back to normal!",
    );
    assert_eq!(
        back,
        [
            "[MobDisguise] You have undisguised as a different player and ",
            "returned back to normal!"
        ]
    );
    // `deliver` ends with a chat line of its own, so lines that belong together are sent
    // ahead of it, and the last of them delivered.
    for prefix in ["", "§a"] {
        deliver(
            &mut session,
            &packets,
            Packet::Chat("[MobDisguise] You have disguised as player Notch".into()),
        )?;
        assert_eq!(session.own_disguise, notch);
        deliver(
            &mut session,
            &packets,
            Packet::Chat(format!("{prefix}{}", back[0])),
        )?;
        assert_eq!(session.own_disguise, notch, "half the message says nothing");
        packets.send(Packet::Chat(format!("{prefix}{}", back[0])))?;
        deliver(
            &mut session,
            &packets,
            Packet::Chat(format!("{prefix}{}", back[1])),
        )?;
        assert_eq!(session.own_disguise, None);
    }
    // A name wide enough to be cut is read whole as well.
    let wide = bukkit_wrap("[MobDisguise] You are currently disguised as player WWWWWWWW_MMMMMMM");
    assert_eq!(wide.len(), 2, "{wide:?}");
    packets.send(Packet::Chat(wide[0].clone()))?;
    deliver(&mut session, &packets, Packet::Chat(wide[1].clone()))?;
    assert_eq!(
        session.own_disguise,
        Some(Kind::Player("WWWWWWWW_MMMMMMM".into()))
    );
    // The end of that message after a line that is not its start is nothing, and a
    // message of its own straight after a full line is still read.
    deliver(&mut session, &packets, Packet::Chat(back[1].clone()))?;
    assert!(session.own_disguise.is_some());
    packets.send(Packet::Chat(back[0].clone()))?;
    deliver(
        &mut session,
        &packets,
        Packet::Chat("[MobDisguise] You have been disguised as a pig!".into()),
    )?;
    assert_eq!(session.own_disguise, Some(Kind::Mob(90)));
    Ok(())
}

#[test]
fn login_chat_keeps_text_unsent() -> Result<()> {
    let (mut session, packets, sent, _peer) = packet_session()?;
    let message = "<Player> please /login synthetic-password";
    deliver(&mut session, &packets, Packet::Chat(message.into()))?;
    assert!(session.chat.iter().any(|(line, _)| line == message));
    assert!(
        sent.try_recv().is_err(),
        "receiving chat must never send a password"
    );
    Ok(())
}

#[test]
fn custom_crafting_matches_java() -> Result<()> {
    use crate::inventory::ItemStack;
    for (kind, wire, expected) in [
        (
            1,
            include_bytes!("../../../tests/fixtures/network/custom-craft-1.bin").as_slice(),
            include_bytes!("../../../tests/fixtures/network/custom-click-1.bin").as_slice(),
        ),
        (
            4,
            include_bytes!("../../../tests/fixtures/network/custom-craft-4.bin").as_slice(),
            include_bytes!("../../../tests/fixtures/network/custom-click-4.bin").as_slice(),
        ),
    ] {
        let (mut session, packets, sent, _peer) = packet_session()?;
        let id = if kind == 4 {
            session.inventory.open_player();
            0
        } else {
            session.inventory.open(7, 1, "Crafting".into(), 9);
            7
        };
        let mut wire = std::io::Cursor::new(wire);
        for _ in 0..3 {
            deliver(&mut session, &packets, protocol::read_packet(&mut wire)?)?;
        }
        assert!(matches!(
            protocol::read_packet(&mut wire)?,
            Packet::KeepAlive
        ));
        assert_eq!(wire.position(), wire.get_ref().len() as u64);
        assert_eq!(
            session.inventory.window.as_ref().unwrap().slots[0],
            Some(ItemStack {
                id: 264,
                count: 3,
                damage: 0
            })
        );
        session.inventory.pointer_down(0, 1, false);
        session.send_inventory_clicks()?;
        assert_eq!(
            sent.recv_timeout(Duration::from_secs(1))?,
            expected,
            "window kind {kind}"
        );
        assert_eq!(
            session.inventory.cursor,
            Some(ItemStack {
                id: 264,
                count: 3,
                damage: 0
            })
        );
        deliver(
            &mut session,
            &packets,
            Packet::Transaction {
                window: id,
                action: 1,
                accepted: true,
            },
        )?;
        let custom = Some(ItemStack {
            id: 266,
            count: 2,
            damage: 0,
        });
        deliver(
            &mut session,
            &packets,
            Packet::SetSlot {
                window: id,
                slot: 0,
                stack: custom,
            },
        )?;
        deliver(
            &mut session,
            &packets,
            Packet::SetSlot {
                window: id,
                slot: if kind == 4 { 36 } else { 37 },
                stack: None,
            },
        )?;
        assert_eq!(session.inventory.window.as_ref().unwrap().slots[0], custom);
    }
    Ok(())
}

#[test]
fn rejections_target_existing_containers() -> Result<()> {
    let (mut session, packets, sent, _peer) = packet_session()?;
    deliver(
        &mut session,
        &packets,
        Packet::Transaction {
            window: 99,
            action: 1,
            accepted: false,
        },
    )?;
    assert!(sent.try_recv().is_err());
    deliver(
        &mut session,
        &packets,
        Packet::Transaction {
            window: 0,
            action: i16::MIN,
            accepted: false,
        },
    )?;
    assert_eq!(sent.try_recv()?, protocol::transaction(0, i16::MIN));
    session.inventory.open(7, 0, "Chest".into(), 27);
    deliver(
        &mut session,
        &packets,
        Packet::Transaction {
            window: 7,
            action: 42,
            accepted: false,
        },
    )?;
    assert_eq!(sent.try_recv()?, protocol::transaction(7, 42));
    Ok(())
}

/// EntityClientPlayerMP.closeScreen: the window closes and Packet101 goes out at once, even with
/// a click the server has not answered yet; a slow server must not hold the screen open.
#[test]
fn closing_does_not_wait_for_the_server() -> Result<()> {
    use crate::inventory::ItemStack;
    let stone = Some(ItemStack {
        id: 1,
        count: 5,
        damage: 0,
    });
    for (id, kind, slots) in [(7, 0, 27u8), (8, 2, 3), (9, 1, 9), (0, 4, 0)] {
        let (mut session, packets, sent, _peer) = packet_session()?;
        if id == 0 {
            session.inventory.open_player();
        } else {
            session.inventory.open(id, kind, "Window".into(), slots);
        }
        let top = session.inventory.window.as_ref().unwrap().top_slots;
        let mut stacks = vec![None; top + 36];
        stacks[top] = stone;
        deliver(
            &mut session,
            &packets,
            Packet::WindowItems {
                window: id,
                stacks: stacks.clone(),
            },
        )?;
        // Pick the stone up; the server has not answered when the player closes.
        session.inventory.pointer_down(top as i16, 0, false);
        session.send_inventory_clicks()?;
        assert_eq!(session.inventory.slots[9], None);
        session.close_window()?;
        // EntityPlayerMP.updateHeldItem's cursor, for a click answered after the close, is
        // what the server throws: no item is left on the cursor.
        deliver(
            &mut session,
            &packets,
            Packet::SetSlot {
                window: 255,
                slot: -1,
                stack: stone,
            },
        )?;
        assert_eq!(session.inventory.cursor, None);
        assert!(
            session.inventory.window.is_none(),
            "window {id} stayed open awaiting the server"
        );
        assert_eq!(sent.try_recv()?[0], 102);
        assert_eq!(sent.try_recv()?, vec![101, id], "window {id}");
        assert!(sent.try_recv().is_err());

        // The server refuses the click and sends the window back before it reads the close.
        // Window 0 is always the player's (NetClientHandler.func_20089_a), so only its refusal
        // is answered.
        deliver(
            &mut session,
            &packets,
            Packet::Transaction {
                window: id,
                action: 1,
                accepted: false,
            },
        )?;
        if id == 0 {
            assert_eq!(sent.try_recv()?, protocol::transaction(0, 1));
        }
        assert!(sent.try_recv().is_err());
        deliver(
            &mut session,
            &packets,
            Packet::WindowItems { window: id, stacks },
        )?;
        assert_eq!(session.inventory.slots[9], stone, "window {id}");
        assert!(session.inventory.window.is_none());
    }
    Ok(())
}

/// Clicks predicted before the close are sent before it, even when the outgoing queue was full.
#[test]
fn closing_sends_the_clicks_it_showed_first() -> Result<()> {
    let (mut session, _, sent, _peer) = packet_session()?;
    session.inventory.open(7, 0, "Chest".into(), 27);
    session.inventory.cursor = Some(crate::inventory::ItemStack {
        id: 1,
        count: 8,
        damage: 0,
    });
    let outgoing = session.connection.as_ref().unwrap().outgoing.clone();
    while outgoing.try_send(vec![0]).is_ok() {}
    assert!(session.inventory.click_now(0, 1, false));
    session.close_window()?;
    assert!(session.inventory.window.is_none());
    assert_eq!(session.inventory.cursor, None);
    // Reopening before the queue drains must not put a newer click ahead of the close.
    session.inventory.open_player();
    session.inventory.window.as_mut().unwrap().slots[9] = Some(crate::inventory::ItemStack {
        id: 1,
        count: 1,
        damage: 0,
    });
    session.inventory.pointer_down(9, 0, false);
    let mut order = Vec::new();
    for _ in 0..4 {
        while let Ok(packet) = sent.try_recv() {
            if packet != [0] {
                order.push(packet[0]);
            }
        }
        session.send_inventory_clicks()?;
    }
    while let Ok(packet) = sent.try_recv() {
        if packet != [0] {
            order.push(packet[0]);
        }
    }
    assert_eq!(order, [102, 101, 102]);
    Ok(())
}

fn deliver(session: &mut Session, sender: &SyncSender<Packet>, packet: Packet) -> Result<()> {
    sender.send(packet)?;
    sender.send(Packet::Chat("test barrier".into()))?;
    session.chat.clear();
    let deadline = Instant::now() + Duration::from_secs(2);
    while session.chat.is_empty() {
        session.poll()?;
        ensure!(Instant::now() < deadline, "Packet delivery timed out");
    }
    Ok(())
}

#[test]
fn collect_animation_and_fire_metadata() -> Result<()> {
    use crate::entities::{Kind, Update};
    use glam::DVec3;
    let (mut session, packets, _, _peer) = packet_session()?;
    session.entities.own_id = Some(1);
    session.entities.own_feet = DVec3::new(8., 1., 8.);
    deliver(
        &mut session,
        &packets,
        Packet::Entity(Update::Metadata {
            id: 1,
            values: [(0, 1)].into(),
        }),
    )?;
    assert_eq!(session.entities.own_flags, 1);
    deliver(
        &mut session,
        &packets,
        Packet::Entity(Update::Spawn {
            id: 12,
            kind: Kind::Item {
                id: 1,
                damage: 0,
                count: 3,
            },
            position: DVec3::new(5., 1., 8.),
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        }),
    )?;
    deliver(
        &mut session,
        &packets,
        Packet::Collect {
            item: 12,
            collector: 1,
        },
    )?;
    assert!(!session.entities.tracked.contains_key(&12));
    assert_eq!(session.entities.pickups.len(), 1);
    let pickup = &session.entities.pickups[0];
    let start = pickup.started;
    assert!((session.entities.pickup_target(pickup, start).y - 2.62).abs() < 1e-6);
    deliver(&mut session, &packets, Packet::Entity(Update::Remove(12)))?;
    assert_eq!(session.entities.pickups.len(), 1);
    session
        .entities
        .advance(start + Duration::from_millis(150), &session.terrain);
    assert!(session.entities.pickups.is_empty());
    Ok(())
}

/// ItemBow.onItemRightClick runs on the client too: the arrow leaves its own inventory at
/// once, hotbar first, and a block that ignores the click passes it on to the bow.
#[test]
fn bow_takes_an_arrow_before_the_server_says_so() -> Result<()> {
    use crate::{interactions::Command, inventory::ItemStack};
    let (mut s, _, sent, _peer) = packet_session()?;
    let stack = |id, count| {
        Some(ItemStack {
            id,
            count,
            damage: 0,
        })
    };
    s.inventory.selected = 0;
    s.inventory.slots[36] = stack(261, 1);
    s.inventory.slots[9] = stack(262, 5);
    s.inventory.slots[38] = stack(262, 1);
    s.interact(Command::Use(None))?;
    assert_eq!(s.inventory.slots[38], None, "the hotbar's arrows go first");
    assert_eq!(s.inventory.slots[9], stack(262, 5));
    assert_eq!(sent.try_recv()?[0], 15);
    assert!(sent.try_recv().is_err());

    s.terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    let hit = |s: &mut Session, id| {
        let pos = IVec3::new(8, 63, 8);
        s.terrain.set_remote_block(pos, id, 0);
        crate::targeting::BlockHit {
            pos,
            face: 1,
            state: (id, 0),
            bounds: crate::shapes::selection(pos, id, 0).unwrap(),
            distance: 2.,
        }
    };
    // Stone does nothing with the click: Packet15 at it, then another at the air.
    let stone = hit(&mut s, 1);
    s.interact(Command::Use(Some(stone)))?;
    assert_eq!(s.inventory.slots[9], stack(262, 4));
    assert_eq!(sent.try_recv()?[10], 1);
    assert_eq!(sent.try_recv()?[10], 255);
    // A chest opens instead, and the bow stays drawn.
    let chest = hit(&mut s, crate::block::CHEST);
    s.interact(Command::Use(Some(chest)))?;
    assert_eq!(s.inventory.slots[9], stack(262, 4));
    assert_eq!(sent.try_recv()?[10], 1);
    assert!(sent.try_recv().is_err());

    // No arrows, no change; and nothing but a bow takes one.
    s.inventory.slots[9] = None;
    s.interact(Command::Use(None))?;
    s.inventory.slots[9] = stack(262, 2);
    s.inventory.slots[36] = stack(280, 1);
    s.interact(Command::Use(None))?;
    assert_eq!(s.inventory.slots[9], stack(262, 2));
    Ok(())
}

#[test]
fn inventory_pipeline_retries_full_queue() -> Result<()> {
    let (mut session, _, sent, _peer) = packet_session()?;
    session.inventory.open_player();
    session.inventory.cursor = Some(crate::inventory::ItemStack {
        id: 1,
        count: 8,
        damage: 0,
    });
    session.inventory.pointer_down(9, 1, false);
    session.send_inventory_clicks()?;
    session.inventory.pointer_move(10);
    session.send_inventory_clicks()?;
    assert_eq!(session.inventory.slots[9].unwrap().count, 1);
    assert_eq!(session.inventory.slots[10].unwrap().count, 1);
    assert_eq!(session.inventory.cursor.unwrap().count, 6);
    assert_eq!(sent.try_recv().unwrap()[0], 102);
    assert_eq!(sent.try_recv().unwrap()[0], 102);
    while session
        .connection
        .as_ref()
        .unwrap()
        .outgoing
        .try_send(vec![0])
        .is_ok()
    {}
    session.inventory.pointer_move(11);
    session.send_inventory_clicks()?;
    assert_eq!(session.inventory.slots[11].unwrap().count, 1);
    assert_eq!(sent.recv().unwrap(), vec![0]);
    session.send_inventory_clicks()?;
    let mut clicks = 0;
    while let Ok(packet) = sent.try_recv() {
        if packet[0] == 102 {
            clicks += 1;
        }
    }
    assert_eq!(
        clicks, 1,
        "a full outgoing queue must neither lose nor duplicate the click"
    );
    Ok(())
}

#[test]
fn hurt_status_and_furnace_properties() -> Result<()> {
    use crate::entities::Update;
    let (mut session, packets, _, _peer) = packet_session()?;
    session.entities.own_id = Some(7);
    session.entities.own_feet = glam::DVec3::new(8., 10., 8.);
    deliver(
        &mut session,
        &packets,
        Packet::Entity(Update::Status { id: 7, status: 2 }),
    )?;
    assert_eq!(session.sounds.len(), 1);
    assert_eq!(session.sounds[0].name, "random.hurt");
    assert_eq!(session.sounds[0].position, session.entities.own_feet);
    deliver(&mut session, &packets, Packet::Health(18))?;
    assert_eq!(
        session.sounds.len(),
        1,
        "health synchronization must not duplicate the status sound"
    );
    deliver(
        &mut session,
        &packets,
        Packet::OpenWindow {
            id: 12,
            kind: 2,
            title: "Furnace".into(),
            slots: 3,
        },
    )?;
    for (property, value) in [(0, 100), (1, 400), (2, 1600)] {
        deliver(
            &mut session,
            &packets,
            Packet::WindowProgress {
                window: 12,
                property,
                value,
            },
        )?;
    }
    deliver(
        &mut session,
        &packets,
        Packet::WindowProgress {
            window: 13,
            property: 0,
            value: 199,
        },
    )?;
    assert_eq!(
        session.inventory.window.as_ref().unwrap().progress,
        [100, 400, 1600]
    );
    Ok(())
}

#[test]
fn break_sounds_keep_packet_order() -> Result<()> {
    use glam::IVec3;
    let (mut session, packets, _, _peer) = packet_session()?;
    let p = IVec3::new(8, 10, 8);
    for (id, data) in [
        (2001, 3),
        (1001, 0),
        (2001, 17),
        (2001, 18),
        (1000, 0),
        (2001, 0),
    ] {
        deliver(&mut session, &packets, Packet::Effect { id, pos: p, data })?;
    }
    assert_eq!(
        session
            .sounds
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>(),
        vec![
            "step.gravel",
            "random.click",
            "step.wood",
            "step.grass",
            "random.click"
        ]
    );
    for sound in session
        .sounds
        .iter()
        .filter(|s| s.name.starts_with("step."))
    {
        assert_eq!(sound.position, p.as_dvec3() + glam::DVec3::splat(0.5));
        assert_eq!((sound.volume, sound.pitch), (1., 0.8));
    }
    Ok(())
}

#[test]
fn other_players_placements_are_heard() -> Result<()> {
    use crate::entities::{Kind, Update};
    use glam::{DVec3, IVec3};
    let (mut session, packets, _, _peer) = packet_session()?;
    session
        .terrain
        .chunks
        .insert((0, 0), crate::chunk::Chunk::new());
    deliver(
        &mut session,
        &packets,
        Packet::Entity(Update::Spawn {
            id: 40,
            kind: Kind::Player("Builder".into()),
            position: DVec3::new(6., 10., 8.),
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        }),
    )?;
    deliver(
        &mut session,
        &packets,
        Packet::Entity(Update::Equipment {
            id: 40,
            slot: 0,
            stack: Some(crate::inventory::ItemStack {
                id: 4,
                count: 12,
                damage: 0,
            }),
        }),
    )?;
    // Water flowing in by them is the server's, and silent.
    let p = IVec3::new(8, 10, 8);
    deliver(&mut session, &packets, Packet::Blocks(vec![(p, 8, 1)]))?;
    assert!(session.sounds.is_empty());
    deliver(&mut session, &packets, Packet::Blocks(vec![(p, 0, 0)]))?;
    // The swing comes first, then the block.
    deliver(
        &mut session,
        &packets,
        Packet::Animation {
            entity: 40,
            kind: 1,
        },
    )?;
    deliver(&mut session, &packets, Packet::Blocks(vec![(p, 4, 0)]))?;
    let names = session
        .sounds
        .iter()
        .map(|s| s.name.as_str())
        .collect::<Vec<_>>();
    assert_eq!(names, vec!["step.stone"]);
    assert_eq!(session.sounds[0].position, p.as_dvec3() + DVec3::splat(0.5));
    // A block they did not place, from a swing already spent, stays silent.
    deliver(
        &mut session,
        &packets,
        Packet::Blocks(vec![(p + IVec3::Y, 4, 0)]),
    )?;
    assert_eq!(session.sounds.len(), 1);
    Ok(())
}

#[test]
fn sound_packets_trigger_effects() -> Result<()> {
    use crate::entities::{Kind, Update};
    use glam::{DVec3, IVec3};
    let (mut session, packets, _, _peer) = packet_session()?;
    session
        .terrain
        .chunks
        .insert((0, 0), crate::chunk::Chunk::new());
    let p = IVec3::new(8, 10, 8);
    session.terrain.set_remote_block(p, 25, 0);
    deliver(
        &mut session,
        &packets,
        Packet::BlockAction {
            pos: p,
            action: 4,
            parameter: 24,
        },
    )?;
    assert_eq!(session.sounds[0].name, "note.bassattack");
    assert_eq!(session.sounds[0].pitch, 2.);
    assert_eq!(
        session.particles[0].0,
        crate::ambient_particles::Spawned::Note
    );
    session.terrain.set_remote_block(p, 33, 5);
    deliver(
        &mut session,
        &packets,
        Packet::BlockAction {
            pos: p,
            action: 0,
            parameter: 5,
        },
    )?;
    assert_eq!(session.sounds[1].name, "tile.piston.out");
    deliver(
        &mut session,
        &packets,
        Packet::Entity(Update::Spawn {
            id: 12,
            kind: Kind::Mob(92),
            position: p.as_dvec3(),
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        }),
    )?;
    deliver(
        &mut session,
        &packets,
        Packet::Entity(Update::Status { id: 12, status: 2 }),
    )?;
    assert_eq!(session.sounds[2].name, "mob.cowhurt");
    assert_eq!(session.sounds[2].volume, 0.4);
    deliver(
        &mut session,
        &packets,
        Packet::Explosion {
            position: DVec3::new(8., 10., 8.),
            strength: 4.,
            blocks: vec![],
        },
    )?;
    assert_eq!(session.sounds[3].name, "random.explode");
    assert_eq!(session.sounds[3].volume, 4.);
    assert!((0.56..0.84).contains(&session.sounds[3].pitch));
    Ok(())
}

#[test]
fn remote_drops_and_piston_cleanup() -> Result<()> {
    use crate::entities::{Kind, Update};
    use glam::{DVec3, IVec3};
    let (mut session, packets, _, _peer) = packet_session()?;
    session
        .terrain
        .chunks
        .insert((0, 0), crate::chunk::Chunk::new());
    let p = IVec3::new(8, 10, 8);
    session.terrain.set_remote_block(p, 12, 0);
    deliver(
        &mut session,
        &packets,
        Packet::Entity(Update::MovingSpawn {
            spawn: Box::new(Update::Spawn {
                id: 12,
                kind: Kind::Object { kind: 70 },
                position: p.as_dvec3() + DVec3::splat(0.5),
                yaw: 0.,
                pitch: 0.,
                metadata: Default::default(),
            }),
            velocity: DVec3::ZERO,
        }),
    )?;
    assert_eq!(session.terrain.block(p), 0);
    deliver(
        &mut session,
        &packets,
        Packet::Velocity {
            entity: 12,
            velocity: DVec3::new(0.1, 0.3, -0.1),
        },
    )?;
    assert_eq!(
        session.entities.tracked[&12].drop_motion.velocity,
        DVec3::new(0.1, 0.3, -0.1)
    );
    session.terrain.set_remote_block(p, 33, 5);
    deliver(
        &mut session,
        &packets,
        Packet::BlockAction {
            pos: p,
            action: 0,
            parameter: 5,
        },
    )?;
    assert_eq!(session.terrain.pistons.len(), 1);
    deliver(
        &mut session,
        &packets,
        Packet::Blocks(vec![(p + IVec3::X, 4, 0)]),
    )?;
    assert!(session.terrain.pistons.is_empty());
    session.terrain.set_remote_block(p, 33, 5);
    deliver(
        &mut session,
        &packets,
        Packet::BlockAction {
            pos: p,
            action: 0,
            parameter: 5,
        },
    )?;
    assert!(!session.terrain.pistons.is_empty());
    deliver(
        &mut session,
        &packets,
        Packet::ChunkState {
            cx: 0,
            cz: 0,
            loaded: false,
        },
    )?;
    assert!(session.terrain.pistons.is_empty());
    Ok(())
}

#[test]
fn animation_packets_start_remote_swings() -> Result<()> {
    let (mut session, packets, _sent, _peer) = packet_session()?;
    let now = Instant::now();
    session.entities.own_id = Some(7);
    session.entities.apply(
        crate::entities::Update::Spawn {
            id: 8,
            kind: crate::entities::Kind::Player("Remote".into()),
            position: glam::DVec3::ZERO,
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        },
        now,
    )?;
    deliver(
        &mut session,
        &packets,
        Packet::Animation { entity: 8, kind: 1 },
    )?;
    let at = Instant::now() + Duration::from_millis(175);
    session.entities.advance(at, &session.terrain);
    let progress = session.entities.tracked[&8].attack_progress(at);
    assert!(
        progress > 0. && progress < 1.,
        "Swing packet did not animate model"
    );
    // Own/unknown IDs and unrelated animation kinds cannot restart it.
    for (entity, kind) in [(7, 1), (999, 1), (8, 3), (8, 99)] {
        deliver(&mut session, &packets, Packet::Animation { entity, kind })?;
    }
    assert_eq!(progress, session.entities.tracked[&8].attack_progress(at));
    deliver(
        &mut session,
        &packets,
        Packet::Animation { entity: 8, kind: 2 },
    )?;
    assert!(session.entities.tracked[&8].hurt(Instant::now()));
    Ok(())
}

#[test]
fn knockback_obeys_id_and_order() -> Result<()> {
    use glam::DVec3;
    // Keep the outgoing queue open: the position packet below is echoed.
    let (mut session, packets, _sent, _peer) = packet_session()?;
    session.entities.own_id = Some(7);
    deliver(
        &mut session,
        &packets,
        Packet::Velocity {
            entity: 7,
            velocity: DVec3::new(0.4, 0.3, -0.2),
        },
    )?;
    deliver(
        &mut session,
        &packets,
        Packet::Velocity {
            entity: 8,
            velocity: DVec3::ONE,
        },
    )?;
    assert_eq!(session.velocity, Some(DVec3::new(0.4, 0.3, -0.2)));
    let pose = Pose {
        feet: DVec3::new(8.5, 1., 8.5),
        yaw: 0.,
        pitch: 0.,
    };
    deliver(&mut session, &packets, Packet::Position(pose))?;
    assert_eq!(session.velocity, None);
    deliver(
        &mut session,
        &packets,
        Packet::Velocity {
            entity: 7,
            velocity: DVec3::Y,
        },
    )?;
    assert_eq!(session.velocity, Some(DVec3::Y));
    Ok(())
}

#[test]
#[ignore = "requires a disposable vanilla Beta server with Oxide_Survival opped; OXIDE_TEST_SERVER selects its address"]
fn vanilla_survival_death_and_respawn() -> Result<()> {
    let address = std::env::var("OXIDE_TEST_SERVER").unwrap_or_else(|_| "127.0.0.1:25566".into());
    let mut session = Session::join(&address, "Oxide_Survival")?;
    let dimension = session.dimension;
    let own_id = session.entities.own_id;
    // Keep ordinary movement heartbeats running through the server's spawn
    // grace period. Beta also delivers player health during movement updates.
    let ready_at = Instant::now() + Duration::from_secs(4);
    while Instant::now() < ready_at {
        session.poll()?;
        if let Some(pose) = session.spawn {
            session.update_position(pose, false)?;
        }
        thread::sleep(Duration::from_millis(10));
    }
    session.send(protocol::chat("/kill")?)?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while session.health > 0 {
        session.poll()?;
        if let Some(pose) = session.spawn {
            session.update_position(pose, false)?;
        }
        ensure!(
            session.disconnected.is_none(),
            "Disconnected before death: {:?}",
            session.disconnected
        );
        ensure!(Instant::now() < deadline, "Server did not confirm death");
        thread::sleep(Duration::from_millis(10));
    }
    session.request_respawn()?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while !session.respawned
        || session.spawn.is_none()
        || session.health <= 0
        || session.terrain.chunks.is_empty()
    {
        session.poll()?;
        if let Some(pose) = session.spawn {
            session.update_position(pose, false)?;
        }
        ensure!(
            session.disconnected.is_none(),
            "Disconnected during respawn: {:?}",
            session.disconnected
        );
        ensure!(Instant::now() < deadline, "Server did not complete respawn");
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(session.dimension, dimension);
    assert_eq!(session.entities.own_id, own_id);
    assert!(!session.terrain.chunks.is_empty());
    assert!(!session.respawn_requested);
    println!(
        "VANILLA VERIFIED: server-confirmed death, protocol 14 respawn, health reset and spawn position, terrain streaming resumes"
    );
    Ok(())
}

#[test]
fn respawn_and_sneak_keep_server_authority() -> Result<()> {
    use glam::{DVec3, IVec3};
    let (mut session, packets, sent, _peer) = packet_session()?;
    session.entities.own_id = Some(7);
    session.dimension = -1;
    session.seed = Some(173);
    session.spawn = Some(Pose {
        feet: DVec3::new(8.5, 1., 8.5),
        yaw: 0.,
        pitch: 0.,
    });
    session
        .terrain
        .chunks
        .insert((0, 0), crate::chunk::Chunk::new());
    session.inventory.slots[36] = Some(crate::inventory::ItemStack {
        id: 276,
        count: 1,
        damage: 42,
    });
    session.inventory.open_player();
    session.request_respawn()?;
    assert!(
        sent.try_recv().is_err(),
        "Living players cannot request respawn"
    );
    session.set_sneaking(true)?;
    session.set_sneaking(true)?;
    session.set_sneaking(false)?;
    assert_eq!(sent.try_recv()?, [19, 0, 0, 0, 7, 1]);
    assert_eq!(sent.try_recv()?, [19, 0, 0, 0, 7, 2]);
    assert!(sent.try_recv().is_err());
    session.sleeping = Some(IVec3::ZERO);
    deliver(&mut session, &packets, Packet::Health(0))?;
    assert!(session.inventory.window.is_none());
    assert!(session.sleeping.is_none());
    assert_eq!(session.inventory.slots[36].unwrap().damage, 42);
    session.request_respawn()?;
    session.request_respawn()?;
    assert_eq!(sent.try_recv()?, [9, 255]);
    assert!(sent.try_recv().is_err(), "Respawn request must not repeat");
    session.last_position = Instant::now() - Duration::from_secs(1);
    session.update_position(session.spawn.unwrap(), true)?;
    assert!(sent.try_recv().is_err(), "Dead player sent movement");
    deliver(&mut session, &packets, Packet::Respawn(Some(-1)))?;
    assert_eq!(session.health, 20);
    assert!(session.respawned);
    assert!(session.spawn.is_none());
    assert!(session.inventory.slots.iter().all(Option::is_none));
    assert_eq!(session.terrain.chunks.len(), 1);
    assert_eq!(session.seed, Some(173));
    assert_eq!(session.entities.own_id, Some(7));
    deliver(&mut session, &packets, Packet::Respawn(Some(0)))?;
    assert_eq!(session.dimension, 0);
    assert!(session.terrain.chunks.is_empty());
    assert!(session.dirty.contains(&(0, 0)));
    Ok(())
}

#[test]
#[ignore = "requires an isolated Beta Java server; OXIDE_TEST_SERVER selects its address"]
fn real_server_chunk_boundary_streaming() -> Result<()> {
    use crate::chunk_stream::ChunkStream;
    use std::collections::{BTreeMap, BTreeSet};
    let address = std::env::var("OXIDE_TEST_SERVER").unwrap_or_else(|_| "127.0.0.1:25566".into());
    let mut session = Session::join(&address, "Oxide_Stream")?;
    let spawn = session.spawn.context("Missing spawn")?;
    let initial: BTreeSet<_> = session.terrain.chunks.keys().copied().collect();
    session.dirty.extend(initial.iter().copied());
    let mut stream = ChunkStream::new()?;
    let mut visible = BTreeMap::new();
    let mut arrivals = BTreeSet::new();
    let mut unloads = 0;
    let mut uploaded = 0;
    let mut service = Vec::new();
    for tick in 0..200 {
        let started = Instant::now();
        session.poll()?;
        for (key, sections) in std::mem::take(&mut session.dirty) {
            stream.invalidate_sections(&session.terrain, key, sections);
            if !session.terrain.chunks.contains_key(&key) {
                unloads += usize::from(visible.remove(&key).is_some());
            } else if !initial.contains(&key) {
                arrivals.insert(key);
            }
        }
        uploaded += stream.upload_ready(|key, sections| {
            visible.insert(
                key,
                sections
                    .iter()
                    .map(|section| {
                        section.prepared.opaque.indices.len()
                            + section.prepared.water.mesh.indices.len()
                    })
                    .sum::<usize>(),
            );
        })?;
        let feet = spawn.feet + glam::DVec3::new(f64::from(tick.min(96)), 10., 0.);
        stream.dispatch(
            &session.terrain,
            (
                (feet.x.floor() as i32).div_euclid(16),
                (feet.z.floor() as i32).div_euclid(16),
            ),
        )?;
        service.push(started.elapsed().as_secs_f64() * 1000.);
        session.update_position(Pose { feet, ..spawn }, false)?;
        ensure!(
            session.disconnected.is_none(),
            "Disconnected: {:?}",
            session.disconnected
        );
        thread::sleep(Duration::from_millis(25).saturating_sub(started.elapsed()));
    }
    ensure!(
        // Check new chunk arrivals; unload timing depends on the Java server view distance.
        arrivals.len() >= 12 && uploaded > initial.len(),
        "Insufficient boundary streaming: {} arrivals, {unloads} unloads, {uploaded} uploads",
        arrivals.len()
    );
    ensure!(
        visible
            .keys()
            .all(|key| session.terrain.chunks.contains_key(key)),
        "Unloaded mesh remained visible"
    );
    service.sort_by(f64::total_cmp);
    println!(
        "96-block live flight: {} new chunk coordinates, {unloads} visible unloads, {uploaded} mesh results; CPU poll/dispatch/drain median={:.3}ms p95={:.3}ms max={:.3}ms (excludes GPU/draw/entities)",
        arrivals.len(),
        service[service.len() / 2],
        service[(service.len() - 1) * 95 / 100],
        service.last().unwrap()
    );
    Ok(())
}

#[test]
#[ignore = "requires an isolated Beta Java server; OXIDE_TEST_SERVER selects its address"]
fn real_server_player_and_entity_stream() -> Result<()> {
    let address = std::env::var("OXIDE_TEST_SERVER").unwrap_or_else(|_| "127.0.0.1:25566".into());
    let mut session = Session::join(&address, "Oxide_Parity")?;
    let mut player =
        crate::player::Player::new(session.spawn.context("Missing server spawn")?.feet);
    for tick in 0..120 {
        let started = Instant::now();
        session.poll()?;
        if let Some(pose) = session.correction.take() {
            player.teleport(pose.feet);
        }
        let input = crate::player::Input {
            forward: if (60..75).contains(&tick) { 1. } else { 0. },
            ..Default::default()
        };
        player.advance(crate::player::TICK, &session.terrain, input, 0.);
        session.update_position(
            Pose {
                feet: player.feet,
                yaw: 0.,
                pitch: 0.,
            },
            player.on_ground,
        )?;
        if let Some(reason) = &session.disconnected {
            bail!("{reason}");
        }
        thread::sleep(Duration::from_millis(50).saturating_sub(started.elapsed()));
    }
    ensure!(
        player.on_ground && !player.waiting_for_chunks,
        "Player did not land on streamed terrain: {:?}",
        player.feet
    );
    let entities = crate::entity_mesh::build(&session.entities, Instant::now(), 0.);
    ensure!(
        entities
            .vertices
            .iter()
            .all(|v| v.position.iter().all(|x| x.is_finite())),
        "Invalid live entity geometry"
    );
    println!(
        "Grounded at {:?}; {} loaded chunks; {} tracked entities; {} entity triangles",
        player.feet,
        session.terrain.chunks.len(),
        session.entities.tracked.len(),
        entities.indices.len() / 3
    );
    Ok(())
}

/// Run only against an isolated disposable vanilla world. Supply items with its console:
/// give Oxide_Parity 278 1; give Oxide_Parity 1 64; give Oxide_Parity 54 2
#[test]
#[ignore = "requires a disposable vanilla Beta server; OXIDE_TEST_SERVER selects its address"]
fn vanilla_interaction_roundtrip() -> Result<()> {
    use crate::{
        block,
        interactions::{Command, Controller, InteractionInput},
        targeting::BlockHit,
    };
    use glam::{DVec3, IVec3};
    #[track_caller]
    fn wait(s: &mut Session, predicate: impl Fn(&Session) -> bool) -> Result<()> {
        let caller = std::panic::Location::caller();
        let deadline = Instant::now() + Duration::from_secs(15);
        while !predicate(s) {
            s.poll()?;
            if let Some(e) = &s.disconnected {
                bail!("{e}");
            }
            let pose = s.spawn.unwrap();
            s.update_position(pose, true)?;
            ensure!(
                Instant::now() < deadline,
                "Timed out waiting for vanilla interaction response at {caller}; pose={:?}; slots={:?}; entities={:?}",
                s.spawn,
                s.inventory.slots,
                s.entities
                    .tracked
                    .values()
                    .map(|e| (&e.kind, e.transform(Instant::now()).0))
                    .collect::<Vec<_>>()
            );
            thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }
    fn select(s: &mut Session, id: u16) -> Result<()> {
        let slot = s
            .inventory
            .hotbar()
            .iter()
            .position(|v| v.is_some_and(|v| v.id == id))
            .context("Required item is not in hotbar")?;
        s.select_slot(slot as u8)
    }
    let address = std::env::var("OXIDE_TEST_SERVER").unwrap_or_else(|_| "127.0.0.1:25566".into());
    let mut s = Session::join(&address, "Oxide_Parity")?;
    println!(
        "LIVE READY: give Oxide_Parity 278 1 / give Oxide_Parity 1 64 / give Oxide_Parity 54 2"
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut player = crate::player::Player::new(s.spawn.unwrap().feet);
    while ![278, 1, 54].iter().all(|id| {
        s.inventory
            .hotbar()
            .iter()
            .any(|v| v.is_some_and(|v| v.id == *id))
    }) {
        s.poll()?;
        if let Some(e) = &s.disconnected {
            bail!("{e}");
        }
        if let Some(pose) = s.correction.take() {
            player.teleport(pose.feet);
        }
        let target = s
            .entities
            .tracked
            .values()
            .filter(|e| match e.kind {
                crate::entities::Kind::Item { id, .. } if matches!(id, 278 | 1 | 54) => !s
                    .inventory
                    .hotbar()
                    .iter()
                    .any(|v| v.is_some_and(|v| v.id == id as u16)),
                _ => false,
            })
            .map(|e| e.transform(Instant::now()).0)
            .min_by(|a, b| {
                a.distance_squared(player.feet)
                    .total_cmp(&b.distance_squared(player.feet))
            });
        let (forward, yaw) = target.map_or((0., 0.), |p| {
            let delta = p - player.feet;
            let yaw = (-delta.x).atan2(delta.z).to_degrees() as f32;
            (
                if delta.x * delta.x + delta.z * delta.z > 0.25 {
                    1.
                } else {
                    0.
                },
                yaw,
            )
        });
        player.advance(
            0.05,
            &s.terrain,
            crate::player::Input {
                forward,
                jump: forward > 0.
                    && player.on_ground
                    && player.velocity.x.abs() + player.velocity.z.abs() < 0.02,
                ..Default::default()
            },
            yaw,
        );
        let pose = Pose {
            feet: player.feet,
            yaw,
            pitch: 0.,
        };
        s.update_position(pose, player.on_ground)?;
        s.spawn = Some(pose);
        ensure!(
            Instant::now() < deadline,
            "Could not collect console-given fixture items; slots={:?}",
            s.inventory.slots
        );
        thread::sleep(Duration::from_millis(50));
    }
    let feet = s.spawn.unwrap().feet;
    let eye = feet + DVec3::Y * 1.62;
    let center = feet.floor().as_ivec3();
    let mut floors = Vec::new();
    for dx in -3..=3 {
        for dz in -3..=3 {
            for dy in -2..=0 {
                let pos = center + IVec3::new(dx, dy, dz);
                let state = s.terrain.block_state(pos);
                if crate::registry::block(state.0).is_some_and(|b| b.opaque)
                    && s.terrain.block(pos + IVec3::Y) == block::AIR
                    && s.terrain.block(pos + IVec3::Y * 2) == block::AIR
                    && eye.distance(pos.as_dvec3() + DVec3::new(0.5, 1., 0.5)) < 4.
                    && crate::shapes::player_clear(pos + IVec3::Y, block::STONE, 0, feet)
                {
                    let bounds = crate::shapes::selection(pos, state.0, state.1).unwrap();
                    floors.push(BlockHit {
                        pos,
                        face: 1,
                        state,
                        bounds,
                        distance: 1.,
                    });
                }
            }
        }
    }
    let base = *floors
        .first()
        .context("No clear floor within reach at spawn")?;
    let placed = base.pos + IVec3::Y;
    select(&mut s, 1)?;
    let count = s.inventory.held().unwrap().count;
    s.interact(Command::Use(Some(base)))?;
    wait(&mut s, |s| s.terrain.block(placed) == block::STONE)?;
    wait(&mut s, |s| {
        s.inventory
            .held()
            .is_some_and(|v| v.id == 1 && v.count == count - 1)
    })?;
    let bounds = crate::shapes::selection(placed, block::STONE, 0).unwrap();
    let hit = BlockHit {
        pos: placed,
        face: 1,
        state: (block::STONE, 0),
        bounds,
        distance: 2.,
    };
    // Impossible instant bare-hand completion is rejected and the server restores its block.
    s.interact(Command::Dig { status: 0, hit })?;
    s.interact(Command::Dig { status: 2, hit })?;
    let started = Instant::now();
    while started.elapsed() < Duration::from_millis(250) {
        s.poll()?;
        thread::sleep(Duration::from_millis(10));
    }
    ensure!(
        s.terrain.block(placed) == block::STONE,
        "Premature break was accepted"
    );
    s.interact(Command::Dig { status: 1, hit })?;
    thread::sleep(Duration::from_millis(100));
    println!("LIVE stone placed and premature completion rejected; starting timed pickaxe mining");
    select(&mut s, 278)?;
    let wear = s.inventory.held().unwrap().damage;
    println!(
        "LIVE before mining: wear={wear}; state={:?}",
        s.terrain.block_state(placed)
    );
    let mut controller = Controller::default();
    let input = InteractionInput {
        attack: true,
        target: Some(crate::targeting::Target::Block(hit)),
        held: s.inventory.held(),
        on_ground: true,
        ..Default::default()
    };
    let mut finished = false;
    for _ in 0..20 {
        for c in controller.advance(0.05, input, &s.terrain) {
            if matches!(c, Command::Dig { status: 2, .. }) {
                finished = true;
            }
            s.interact(c)?;
        }
        s.poll()?;
        s.update_position(s.spawn.unwrap(), true)?;
        thread::sleep(Duration::from_millis(50));
        if finished || s.terrain.block(placed) == block::AIR {
            break;
        }
    }
    ensure!(
        finished || s.terrain.block(placed) == block::AIR,
        "Controller never completed stone mining; held={:?} state={:?}",
        s.inventory.held(),
        s.terrain.block_state(placed)
    );
    wait(&mut s, |s| s.terrain.block(placed) == block::AIR)?;
    wait(&mut s, |s| {
        s.inventory
            .held()
            .is_some_and(|v| v.id == 278 && v.damage == wear + 1)
    })?;
    wait(&mut s, |s| {
        s.entities
            .tracked
            .values()
            .any(|e| matches!(e.kind, crate::entities::Kind::Item { id: 4, .. }))
            || s.inventory
                .slots
                .iter()
                .any(|v| v.is_some_and(|v| v.id == 4))
    })?;
    select(&mut s, 54)?;
    s.interact(Command::Use(Some(base)))?;
    wait(&mut s, |s| s.terrain.block(placed) == block::CHEST)?;
    let chest = BlockHit {
        pos: placed,
        state: s.terrain.block_state(placed),
        bounds: crate::shapes::selection(placed, 54, 0).unwrap(),
        ..base
    };
    s.interact(Command::Use(Some(chest)))?;
    wait(&mut s, |s| s.inventory.window.is_some())?;
    wait(&mut s, |s| {
        s.inventory
            .window
            .as_ref()
            .is_some_and(|w| w.slots.iter().any(|v| v.is_some_and(|v| v.id == 1)))
    })?;
    let w = s.inventory.window.as_ref().unwrap();
    ensure!(w.top_slots == 27, "Wrong chest size");
    let stone = w
        .slots
        .iter()
        .position(|v| v.is_some_and(|v| v.id == 1))
        .unwrap();
    let packet = s.inventory.click(stone as i16, 0, false).unwrap();
    s.send(packet)?;
    wait(&mut s, |s| {
        s.inventory.cursor.is_some_and(|v| v.id == 1)
            && s.inventory.window.as_ref().unwrap().pending.is_none()
    })?;
    let packet = s.inventory.click(0, 0, false).unwrap();
    s.send(packet)?;
    wait(&mut s, |s| {
        s.inventory.cursor.is_none()
            && s.inventory.window.as_ref().unwrap().slots[0].is_some_and(|v| v.id == 1)
    })?;
    s.close_window()?;
    println!(
        "VANILLA VERIFIED: placement count, premature-break rejection, timed stone break, cobblestone drop, tool durability, chest open/cursor/slot transactions; feet={feet:?}"
    );
    Ok(())
}

#[test]
#[ignore = "requires an isolated vanilla Beta server with Oxide_Parity opped"]
fn vanilla_chat_drop_crafting_and_armor() -> Result<()> {
    use crate::entities::Kind;
    use crate::inventory::ItemStack;
    fn wait(s: &mut Session, p: impl Fn(&Session) -> bool) -> Result<()> {
        let end = Instant::now() + Duration::from_secs(15);
        loop {
            s.poll()?;
            if p(s) {
                return Ok(());
            }
            if let Some(e) = &s.disconnected {
                bail!("{e}");
            }
            ensure!(
                Instant::now() < end,
                "Vanilla GUI wait timed out; slots={:?}; cursor={:?}; window={:?}",
                s.inventory.slots,
                s.inventory.cursor,
                s.inventory.window
            );
            if let Some(p) = s.spawn {
                s.update_position(p, true)?;
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
    fn click(s: &mut Session, slot: i16, button: u8) -> Result<()> {
        let b = s
            .inventory
            .click(slot, button, false)
            .context("Click wasn't available")?;
        s.send(b)?;
        wait(s, |s| {
            s.inventory
                .window
                .as_ref()
                .is_some_and(|w| w.pending.is_none())
        })
    }
    let addr = std::env::var("OXIDE_TEST_SERVER").unwrap_or("127.0.0.1:25566".into());
    let mut s = Session::join(&addr, "Oxide_Parity")?;
    s.send(protocol::chat("Oxide native chat parity check")?)?;
    wait(&mut s, |s| {
        s.chat
            .iter()
            .any(|(m, _)| m.contains("Oxide native chat parity check"))
    })?;
    for id in [17, 310] {
        s.send(protocol::chat(&format!("/give Oxide_Parity {id} 2"))?)?;
    }
    // Walk to the server's dropped /give fixtures, using the ordinary player controller.
    let mut player = crate::player::Player::new(s.spawn.unwrap().feet);
    let deadline = Instant::now() + Duration::from_secs(20);
    while ![17, 310].iter().all(|id| {
        s.inventory
            .slots
            .iter()
            .any(|v| v.is_some_and(|v| v.id == *id))
    }) {
        s.poll()?;
        if let Some(p) = s.correction.take() {
            player.teleport(p.feet);
        }
        let target = s
            .entities
            .tracked
            .values()
            .filter(|e| matches!(e.kind, Kind::Item { id: 17 | 310, .. }))
            .map(|e| e.transform(Instant::now()).0)
            .min_by(|a, b| {
                a.distance_squared(player.feet)
                    .total_cmp(&b.distance_squared(player.feet))
            });
        let (forward, yaw) = target.map_or((0., 0.), |p| {
            let d = p - player.feet;
            (
                if d.x * d.x + d.z * d.z > 0.2 { 1. } else { 0. },
                (-d.x).atan2(d.z).to_degrees() as f32,
            )
        });
        player.advance(
            0.05,
            &s.terrain,
            crate::player::Input {
                forward,
                jump: forward > 0.
                    && player.on_ground
                    && player.velocity.x.abs() + player.velocity.z.abs() < 0.02,
                ..Default::default()
            },
            yaw,
        );
        let pose = Pose {
            feet: player.feet,
            yaw,
            pitch: 0.,
        };
        s.update_position(pose, player.on_ground)?;
        s.spawn = Some(pose);
        ensure!(
            Instant::now() < deadline,
            "Could not collect vanilla fixtures"
        );
        thread::sleep(Duration::from_millis(50));
    }
    s.inventory.open_player();
    let hotbar = (36..45)
        .find(|&i| s.inventory.window.as_ref().unwrap().slots[i].is_none())
        .unwrap_or(36);
    if s.inventory.window.as_ref().unwrap().slots[hotbar].is_some() {
        let free = (9..36)
            .find(|&i| s.inventory.window.as_ref().unwrap().slots[i].is_none())
            .context("Fixture needs one free storage slot")?;
        click(&mut s, hotbar as i16, 0)?;
        click(&mut s, free as i16, 0)?;
    }

    let log = s
        .inventory
        .window
        .as_ref()
        .unwrap()
        .slots
        .iter()
        .position(|v| v.is_some_and(|v| v.id == 17))
        .unwrap();
    click(&mut s, log as i16, 0)?;
    ensure!(
        s.inventory.cursor.is_some_and(|v| v.id == 17),
        "Log pickup rejected"
    );
    click(&mut s, 1, 1)?;
    click(&mut s, log as i16, 0)?;
    ensure!(
        s.inventory.window.as_ref().unwrap().slots[0]
            == Some(ItemStack {
                id: 5,
                count: 4,
                damage: 0
            }),
        "Wrong log recipe"
    );
    click(&mut s, 0, 0)?;
    ensure!(
        s.inventory.cursor
            == Some(ItemStack {
                id: 5,
                count: 4,
                damage: 0
            }),
        "Craft result rejected"
    );
    let free: Vec<_> = (9..36)
        .filter(|&i| s.inventory.window.as_ref().unwrap().slots[i].is_none())
        .take(2)
        .collect();
    ensure!(free.len() == 2, "Drag fixture needs two free slots");
    s.inventory.pointer_down(free[0] as i16, 1, false);
    s.send_inventory_clicks()?;
    s.inventory.pointer_move(free[1] as i16);
    s.send_inventory_clicks()?;
    s.inventory.pointer_up(1);
    ensure!(
        s.inventory.cursor.is_some_and(|v| v.count == 2),
        "Right-drag prediction waited for the server"
    );
    for &slot in &free {
        ensure!(
            s.inventory.slots[slot].is_some_and(|v| v.id == 5 && v.count == 1),
            "Right-drag prediction missing"
        );
    }
    wait(&mut s, |s| {
        s.inventory.window.as_ref().unwrap().pending.is_none()
    })?;
    ensure!(
        s.inventory.cursor.is_some_and(|v| v.count == 2),
        "Vanilla rejected pipelined right-drag clicks"
    );
    click(&mut s, free[0] as i16, 0)?;
    click(&mut s, free[1] as i16, 0)?;
    click(&mut s, free[0] as i16, 0)?;
    click(&mut s, free[0] as i16, 0)?;
    ensure!(
        s.inventory
            .cursor
            .is_some_and(|v| v.id == 5 && v.count == 4),
        "Drag changed total item count"
    );
    click(&mut s, free[0] as i16, 0)?;
    click(&mut s, free[0] as i16, 1)?;
    click(&mut s, free[1] as i16, 0)?;
    s.inventory.pointer_down(free[0] as i16, 0, false);
    s.send_inventory_clicks()?;
    s.inventory.pointer_down(free[0] as i16, 0, false);
    s.send_inventory_clicks()?;
    ensure!(
        s.inventory
            .cursor
            .is_some_and(|v| v.id == 5 && v.count == 4),
        "Double-click gather was not predicted immediately"
    );
    wait(&mut s, |s| {
        s.inventory.window.as_ref().unwrap().pending.is_none()
    })?;
    ensure!(
        s.inventory
            .cursor
            .is_some_and(|v| v.id == 5 && v.count == 4),
        "Vanilla rejected gather click sequence"
    );
    click(&mut s, hotbar as i16, 0)?;
    let helmet = s
        .inventory
        .window
        .as_ref()
        .unwrap()
        .slots
        .iter()
        .enumerate()
        .skip(9)
        .find_map(|(i, v)| v.is_some_and(|v| v.id == 310).then_some(i))
        .context("No helmet in storage")?;
    if s.inventory.slots[5].is_some() {
        click(&mut s, 5, 0)?;
        let free = (9..45)
            .find(|&i| s.inventory.window.as_ref().unwrap().slots[i].is_none())
            .unwrap();
        click(&mut s, free as i16, 0)?;
    }
    click(&mut s, helmet as i16, 1)?;
    click(&mut s, 5, 0)?;
    ensure!(
        s.inventory.slots[5].is_some_and(|v| v.id == 310),
        "Armor equip rejected"
    );
    s.close_window()?;
    s.select_slot((hotbar - 36) as u8)?;
    s.send(protocol::drop_item())?;
    wait(&mut s, |s| {
        s.inventory
            .held()
            .is_some_and(|v| v.id == 5 && v.count == 3)
    })?;
    ensure!(
        s.disconnected.is_none(),
        "Disconnected during inventory test"
    );
    println!(
        "VANILLA VERIFIED: chat echo, player window 0 clicks, log crafting and consumption, pipelined right-drag and double-click gather, armor slot equip, Q drop count correction"
    );
    Ok(())
}

#[test]
fn closed_connection_names_packet() -> Result<()> {
    for during_login in [false, true] {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let address = listener.local_addr()?;
        let server = thread::spawn(move || -> Result<()> {
            let (mut peer, _) = listener.accept()?;
            peer.set_read_timeout(Some(Duration::from_secs(3)))?;
            let mut handshake = [0; 11];
            peer.read_exact(&mut handshake)?;
            if during_login {
                peer.write_all(&[2, 0, 1, 0, b'-'])?;
                let mut login = [0; 24];
                peer.read_exact(&mut login)?;
                // Truncate the entity ID in the login response.
                peer.write_all(&[1, 0, 0])?;
            } else {
                // Silence may be an Alpha server, so the client asks again in Alpha.
                drop(peer);
                let (mut peer, _) = listener.accept()?;
                peer.set_read_timeout(Some(Duration::from_secs(3)))?;
                let mut handshake = [0; 7];
                peer.read_exact(&mut handshake)?;
                assert_eq!(handshake, protocol::alpha::handshake("Test")?.as_slice());
            }
            Ok(())
        });
        let result = Session::join(&address.to_string(), "Test");
        let error = match result {
            Ok(_) => panic!("Unexpected successful login"),
            Err(error) => format!("{error:#}"),
        };
        assert!(
            error.contains(if during_login {
                "while logging in"
            } else {
                "waiting for the server handshake"
            }),
            "{error}"
        );
        assert!(
            error.contains(if during_login {
                "packet 0x01"
            } else {
                "packet ID"
            }),
            "{error}"
        );
        server.join().unwrap()?;
    }
    Ok(())
}

#[test]
fn outdated_alpha_tries_beta11() -> Result<()> {
    use crate::interactions::Command;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = listener.local_addr()?.to_string();
    let server = thread::spawn(move || -> Result<TcpStream> {
        let accept = || -> Result<TcpStream> {
            let (socket, _) = listener.accept()?;
            socket.set_read_timeout(Some(Duration::from_secs(3)))?;
            Ok(socket)
        };
        // A Beta 1.1_02 server answers Beta's handshake in Java UTF...
        let mut socket = accept()?;
        socket.read_exact(&mut [0; 11])?;
        socket.write_all(&[2, 0, 1, b'-'])?;
        // ...and turns Alpha's protocol away.
        let mut socket = accept()?;
        socket.read_exact(&mut [0; 7])?;
        socket.write_all(&[2, 0, 1, b'-'])?;
        socket.read_exact(&mut vec![0; protocol::alpha::login("Test")?.len()])?;
        socket.write_all(&[255, 0, 16])?;
        socket.write_all(protocol::alpha::OUTDATED.as_bytes())?;
        let mut socket = accept()?;
        socket.read_exact(&mut [0; 7])?;
        socket.write_all(&[2, 0, 1, b'-'])?;
        let mut login = vec![0; 30];
        socket.read_exact(&mut login)?;
        ensure!(login == protocol::beta11::login("Test")?, "Wrong login");
        let mut reply = vec![1, 0, 0, 0, 5, 0, 0, 0, 0];
        reply.extend(3_i64.to_be_bytes());
        reply.push(0);
        socket.write_all(&reply)?;
        Ok(socket)
    });
    let mut session = Session::begin_join(&address, "Test", None)?;
    let deadline = Instant::now() + Duration::from_secs(5);
    let wait = |session: &mut Session, done: fn(&Session) -> bool| -> Result<()> {
        while !done(session) {
            ensure!(Instant::now() < deadline, "Timed out");
            session.poll()?;
            ensure!(session.disconnected.is_none(), "{:?}", session.disconnected);
            thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    };
    wait(&mut session, |s| s.entities.own_id.is_some())?;
    let mut peer = server.join().unwrap()?;
    assert_eq!(session.version(), protocol::Version::Beta11);
    assert_eq!(session.inventory.version, protocol::Version::Beta11);
    assert!(session.alpha.is_none() && session.terrain.lighting.alpha);

    let pos = IVec3::new(1, 64, 2);
    let hit = crate::targeting::BlockHit {
        pos,
        face: 1,
        state: (1, 0),
        bounds: crate::shapes::selection(pos, 1, 0).unwrap(),
        distance: 2.,
    };
    session.interact(Command::Mining(hit))?;
    session.interact(Command::Dig { status: 2, hit })?;
    session.interact(Command::Use(None))?;
    session.set_sneaking(true)?;
    session.say("hi")?;
    let mut expected = protocol::alpha::digging(1, pos, 1)?;
    expected.extend(protocol::alpha::digging(3, pos, 1)?);
    expected.extend(protocol::beta11::use_item(None, None));
    expected.extend(protocol::alpha::animation(5, 104));
    expected.extend(protocol::alpha::chat("hi")?);
    let mut sent = vec![0; expected.len()];
    peer.read_exact(&mut sent)?;
    assert_eq!(sent, expected);

    peer.write_all(&[8, 0, 0])?;
    wait(&mut session, |s| s.health <= 0)?;
    session.request_respawn()?;
    let mut respawn = [0];
    peer.read_exact(&mut respawn)?;
    assert_eq!(respawn, [9]);
    Ok(())
}

#[test]
fn loopback_login_and_chunk_stream() -> Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = listener.local_addr()?;
    let (unload_sender, unload_receiver) = mpsc::channel();
    let server = thread::spawn(move || -> Result<()> {
        let (mut socket, _) = listener.accept()?;
        socket.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut handshake = [0; 11];
        socket.read_exact(&mut handshake)?;
        ensure!(
            handshake == [2, 0, 4, 0, b'T', 0, b'e', 0, b's', 0, b't'],
            "Wrong handshake"
        );
        socket.write_all(&[2, 0, 1, 0, b'-'])?;
        let mut login = [0; 24];
        socket.read_exact(&mut login)?;
        ensure!(
            login[..7] == [1, 0, 0, 0, 14, 0, 4],
            "Wrong protocol version/login framing"
        );
        let mut response = vec![1];
        response.extend(7_i32.to_be_bytes());
        response.extend([0, 0]);
        response.extend(42_i64.to_be_bytes());
        response.push(0);
        response.push(13);
        for value in [0.0_f64, 65.62, 64.0, 0.0] {
            response.extend(value.to_be_bytes());
        }
        response.extend([0; 9]);
        socket.write_all(&response)?;
        let mut acknowledgement = [0; 42];
        socket.read_exact(&mut acknowledgement)?;
        ensure!(
            acknowledgement[0] == 13 && acknowledgement[9..17] == 64_f64.to_be_bytes(),
            "Position acknowledgement uses wrong Y order"
        );
        let mut status = vec![8, 0, 7, 104, 0, 0, 45];
        for slot in 0..45 {
            if slot == 36 {
                status.extend([1, 1, 1, 0, 42]);
            } else {
                status.extend([255, 255]);
            }
        }
        // A slot update replaces hotbar slot 4; server selects that slot.
        status.extend([103, 0, 0, 40, 0, 1, 32, 0, 0, 16, 0, 4]);
        socket.write_all(&status)?;
        let mut compressed =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        compressed.write_all(&[1, 2, 0x43, 0x65, 0x87])?;
        let compressed = compressed.finish()?;
        let mut chunk = vec![51];
        chunk.extend(0_i32.to_be_bytes());
        chunk.extend(64_i16.to_be_bytes());
        chunk.extend(0_i32.to_be_bytes());
        chunk.extend([0, 1, 0]);
        chunk.extend((compressed.len() as i32).to_be_bytes());
        chunk.extend(compressed);
        chunk.push(0);
        socket.write_all(&chunk)?;
        let mut keepalive = [255];
        socket.read_exact(&mut keepalive)?;
        ensure!(keepalive == [0], "Missing keepalive response");
        unload_receiver.recv_timeout(Duration::from_secs(5))?;
        let mut held = [0; 3];
        socket.read_exact(&mut held)?;
        ensure!(held == [16, 0, 0], "Incorrect outgoing held slot");
        let mut swing = [0; 6];
        socket.read_exact(&mut swing)?;
        ensure!(
            swing == [18, 0, 0, 0, 7, 1],
            "Incorrect outgoing arm animation"
        );
        // Unload chunk (0,0), then request another keepalive response.
        socket.write_all(&[50, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])?;
        socket.read_exact(&mut keepalive)?;
        ensure!(keepalive == [0], "Missing keepalive during unload");
        // Leaving, the client says "Quitting" and then closes.
        let mut quit = [0; 19];
        socket.read_exact(&mut quit)?;
        ensure!(quit[..] == protocol::quit()[..], "Missing quit packet");
        let mut end = [0];
        ensure!(
            socket.read(&mut end)? == 0,
            "Expected clean client shutdown"
        );
        Ok(())
    });
    let mut session = Session::join(&address.to_string(), "Test")?;
    assert_eq!(session.seed, Some(42));
    assert_eq!(session.health, 7);
    assert_eq!(session.inventory.selected, 4);
    assert_eq!(
        session.inventory.held(),
        Some(crate::inventory::ItemStack {
            id: 1,
            count: 32,
            damage: 0
        })
    );
    session.select_slot(0)?;
    assert_eq!(
        session.inventory.held(),
        Some(crate::inventory::ItemStack {
            id: 257,
            count: 1,
            damage: 42
        })
    );
    session.swing_arm()?;
    assert_eq!(session.terrain.block(glam::IVec3::new(0, 64, 0)), 1);
    assert_eq!(session.terrain.block(glam::IVec3::new(0, 65, 0)), 2);
    session.dirty.clear();
    unload_sender.send(())?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while !session.terrain.chunks.is_empty() {
        session.poll()?;
        ensure!(Instant::now() < deadline, "Unload was not applied");
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(
        session.dirty.keys().copied().collect::<BTreeSet<_>>(),
        BTreeSet::from([
            (0, 0),
            (-1, 0),
            (1, 0),
            (0, -1),
            (0, 1),
            (-1, -1),
            (-1, 1),
            (1, -1),
            (1, 1)
        ])
    );
    drop(session);
    server.join().expect("Loopback server panicked")?;
    Ok(())
}

#[test]
fn hmi_cheats_change_world() -> Result<()> {
    use crate::{inventory::ItemStack, local_world::LocalWorld};
    let stack = |id, count| ItemStack {
        id,
        count,
        damage: 0,
    };
    let dir = std::env::temp_dir().join(format!("oxide-hmi-cheats-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let world = LocalWorld::open(&dir, "HMI", "173", 2, &cancel)?;
    let mut s = Session::singleplayer(world);
    // Cheat mode's left click: a whole stack into the first free slot, hotbar first.
    s.inventory.slots = [None; 45];
    s.give_local(stack(4, 64));
    assert_eq!(s.inventory.slots[36], Some(stack(4, 64)));
    // The day button goes to the next morning, the night button to the next nightfall.
    let before = s.world_time;
    s.set_local_time(true);
    assert_eq!(s.world_time % 24000, 13000);
    assert!(s.world_time > before && s.world_time <= before + 24000 + 13000);
    let night = s.world_time;
    s.set_local_time(false);
    assert_eq!(s.world_time % 24000, 0);
    assert!(s.world_time > night);
    // The rain button turns WorldInfo's rain and thunder over.
    let weather = s.with_world(|_, w| (w.weather.raining, w.weather.thundering));
    s.toggle_local_rain();
    let turned = s.with_world(|_, w| (w.weather.raining, w.weather.thundering));
    assert_eq!(turned, weather.map(|(r, t)| (!r, !t)));
    // The heal button: health back to 20, a burning player put out.
    s.with_world(|_, w| {
        w.player.health = 5;
        w.player.fire = 100;
    });
    s.heal_local();
    let healed = s.with_world(|_, w| (w.player.health, w.player.fire));
    assert_eq!(healed, Some((20, -20)));
    // Shift on the trash with an item held: every stack of it emptied from the window (the
    // world's player takes the slots on its next tick).
    s.inventory.open_player();
    s.give_local(stack(5, 3));
    s.edit_local_window(|slot| {
        if slot.is_some_and(|s| s.id == 4) {
            *slot = None;
        }
    });
    assert!(s.inventory.slots.iter().flatten().all(|s| s.id != 4));
    assert_eq!(s.inventory.slots[37], Some(stack(5, 3)));
    // Shift on the trash with nothing held: the window emptied.
    s.edit_local_window(|slot| *slot = None);
    assert!(s.inventory.slots.iter().all(Option::is_none));
    drop(s);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[test]
fn spc_runs_in_singleplayer() -> Result<()> {
    use crate::{
        commands::{Effect, Spc},
        inventory::ItemStack,
        local_world::LocalWorld,
        world_mobs::Species,
    };
    let stack = |id, count, damage| ItemStack { id, count, damage };
    let root = std::env::temp_dir().join(format!("oxide-spc-session-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let world_dir = root.join("world");
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let world = LocalWorld::open(&world_dir, "SPC", "173", 2, &cancel)?;
    let mut s = Session::singleplayer(world);
    assert_eq!(s.local_dir().as_deref(), Some(world_dir.as_path()));
    let mut spc = Spc::new(root.join("mods/sppcommands"));
    spc.open_world(&world_dir);
    spc.lines.clear();
    let run = |s: &mut Session, spc: &mut Spc, line: &str| {
        s.command(spc, line);
        std::mem::take(&mut spc.lines)
    };
    let eyes = |s: &mut Session| s.with_world(|_, w| w.eye_position()).expect("world");

    // Unknown commands, with or without the slash; "@" runs one quietly.
    assert_eq!(
        run(&mut s, &mut spc, "nothing"),
        vec!["§4Command not found - nothing"]
    );
    assert_eq!(
        run(&mut s, &mut spc, "/nothing 2"),
        vec!["§4Command not found - /nothing"]
    );
    assert_eq!(
        run(&mut s, &mut spc, "repeat"),
        vec!["§4Command not found - /nothing"]
    );
    s.inventory.slots = [None; 45];
    assert!(run(&mut s, &mut spc, "@give 1 10").is_empty());
    assert!(spc.settings.output);
    assert_eq!(s.inventory.slots[36], Some(stack(1, 10, 0)));
    run(&mut s, &mut spc, "/i diamond 5");
    assert_eq!(s.inventory.slots[37], Some(stack(264, 5, 0)));
    assert_eq!(
        run(&mut s, &mut spc, "give nothing"),
        vec!["§4Could not find specified item."]
    );
    assert_eq!(
        run(&mut s, &mut spc, "give"),
        vec![format!("§4{}", crate::commands::PARAM)]
    );
    // repeat runs the last command again.
    run(&mut s, &mut spc, "give 1 10");
    run(&mut s, &mut spc, "repeat");
    assert_eq!(s.inventory.slots[36], Some(stack(1, 30, 0)));

    // The held item: refill, dupe, superheat, repair, destroy, and a helmet.
    s.inventory.selected = 2;
    s.inventory.slots[38] = Some(stack(15, 3, 0));
    run(&mut s, &mut spc, "superheat");
    assert_eq!(s.inventory.slots[38], Some(stack(265, 3, 0)));
    run(&mut s, &mut spc, "refill");
    assert_eq!(s.inventory.slots[38], Some(stack(265, 64, 0)));
    run(&mut s, &mut spc, "dupe");
    assert_eq!(s.inventory.slots[38], Some(stack(265, 127, 0)));
    assert_eq!(s.inventory.slots[39], Some(stack(265, 1, 0)));
    s.inventory.slots[38] = Some(stack(278, 1, 500));
    run(&mut s, &mut spc, "repair");
    assert_eq!(s.inventory.slots[38], Some(stack(278, 1, 0)));
    assert_eq!(
        run(&mut s, &mut spc, "itemname"),
        vec!["§fdiamond pickaxe (278)"]
    );
    run(&mut s, &mut spc, "destroy");
    assert_eq!(s.inventory.slots[38], None);
    assert_eq!(
        run(&mut s, &mut spc, "itemname"),
        vec!["§fNo item currently selected."]
    );
    run(&mut s, &mut spc, "helmet 86");
    assert_eq!(s.inventory.slots[5], Some(stack(86, 64, 0)));
    assert_eq!(run(&mut s, &mut spc, "helmet"), vec!["§4Invalid item."]);
    // The world's player has the session's slots from here on.
    let slots = s.inventory.slots;
    s.with_world(|_, w| w.player.slots = slots);

    // tele and return, with posY at the eyes and posZ shown one more.
    let start = eyes(&mut s);
    run(&mut s, &mut spc, "tele 10.5 90 -3.25");
    let at = eyes(&mut s);
    assert!((at - DVec3::new(10.5, 90., -3.25)).length() < 1e-9, "{at}");
    assert!(s.correction.is_some(), "the player is moved");
    assert_eq!(
        run(&mut s, &mut spc, "pos"),
        vec!["§fCurrent Position: (10.5,90,-2.25)"]
    );
    assert_eq!(spc.settings.previous, start);
    run(&mut s, &mut spc, "return");
    assert!((eyes(&mut s) - start).length() < 1e-9);
    assert_eq!(
        run(&mut s, &mut spc, "t 1 2"),
        vec![format!("§4{}", crate::commands::PARAM)]
    );
    assert_eq!(
        run(&mut s, &mut spc, "t a b c"),
        vec![format!("§4{}", crate::commands::PARSE)]
    );
    // Waypoints by name, spaces and all.
    run(&mut s, &mut spc, "s my base");
    assert_eq!(spc.waypoints.get("my base"), Some(&start.to_array()));
    run(&mut s, &mut spc, "tele 0 100 0");
    let lines = run(&mut s, &mut spc, "goto my base");
    assert!(
        lines[0].starts_with("§fMoved from: (0,100,1) to: "),
        "{lines:?}"
    );
    assert!((eyes(&mut s) - start).length() < 1e-9);
    assert_eq!(
        run(&mut s, &mut spc, "goto nowhere"),
        vec!["§4Could not find specified waypoint."]
    );
    // setspawn, here or at a place.
    assert_eq!(
        run(&mut s, &mut spc, "setspawn 4 70 -8"),
        vec!["§fSpawn set at (4,70,-8)"]
    );
    assert_eq!(s.spawn_point, IVec3::new(4, 70, -8));
    assert_eq!(s.with_world(|_, w| w.spawn), Some(IVec3::new(4, 70, -8)));

    // biome: Beta's biome at the eyes' column, from the world's climate.
    let biome = s
        .with_world(|_, w| {
            let at = w.eye_position();
            crate::generation::Biome::of(&w.terrain.lighting.climate, at.x as i32, at.z as i32)
        })
        .expect("world");
    assert_eq!(
        run(&mut s, &mut spc, "biome"),
        vec![format!("§fCurrent Biome: {}", biome.name())]
    );

    // Health.
    run(&mut s, &mut spc, "health min");
    assert_eq!(s.with_world(|_, w| w.player.health), Some(1));
    assert_eq!(run(&mut s, &mut spc, "heal 5"), vec!["§fPlayer healed"]);
    assert_eq!(s.with_world(|_, w| w.player.health), Some(6));
    assert_eq!(
        run(&mut s, &mut spc, "health max"),
        vec!["§fHealth set at max (20)"]
    );
    assert_eq!(
        run(&mut s, &mut spc, "health lots"),
        vec!["§4Invalid health command: lots"]
    );

    // Time: day, night, set and get.
    let before = s.local_time().expect("time");
    run(&mut s, &mut spc, "time day");
    let day = s.local_time().expect("time");
    assert!(day % 24000 == 0 && day > before);
    assert_eq!(s.world_time, day, "the session's clock follows");
    run(&mut s, &mut spc, "time night");
    assert_eq!(s.local_time().map(|t| t - day), Some(13000));
    assert_eq!(
        run(&mut s, &mut spc, "time set day 3"),
        vec!["§fDay: 3 at 13:00"]
    );
    run(&mut s, &mut spc, "time set hour 6");
    assert_eq!(run(&mut s, &mut spc, "time"), vec!["§fDay: 3 at 06:00"]);
    assert_eq!(
        run(&mut s, &mut spc, "time get minute"),
        vec!["§fMINUTE: 0"]
    );
    run(&mut s, &mut spc, "time speed 4");
    assert_eq!(spc.settings.time_speed, 3);
    run(&mut s, &mut spc, "time speed reset");
    assert_eq!(spc.settings.time_speed, 0);
    // Difficulty goes to the game's settings.
    assert_eq!(s.command(&mut spc, "diff 2"), vec![Effect::Difficulty(2)]);
    assert_eq!(
        s.command(&mut spc, "difficulty 9"),
        vec![Effect::Difficulty(3)]
    );
    // Weather.
    let raining = s.with_world(|_, w| w.weather.raining).expect("world");
    let line = run(&mut s, &mut spc, "weather rain");
    assert_eq!(s.with_world(|_, w| w.weather.raining), Some(!raining));
    assert_eq!(
        line,
        vec![format!(
            "§fRain has been turned {}",
            if raining { "off" } else { "on" }
        )]
    );
    run(&mut s, &mut spc, "weather sun");
    let weather = s.with_world(|_, w| (w.weather.raining, w.weather.thundering));
    assert_eq!(weather, Some((false, false)));
    assert_eq!(
        run(&mut s, &mut spc, "weather snow"),
        vec!["§4Unknown weather command: snow"]
    );

    // Mobs: spawn, then kill.
    s.with_world(|_, w| w.entities.clear());
    let pigs = |s: &mut Session| {
        s.with_world(|_, w| {
            w.entities
                .values()
                .filter(|e| {
                    !e.dead
                        && matches!(&e.kind, crate::world_entities::Kind::Mob(l)
                            if l.species == Species::Pig && l.health > 0)
                })
                .count()
        })
        .expect("world")
    };
    run(&mut s, &mut spc, "spawn pig 3");
    assert_eq!(pigs(&mut s), 3);
    run(&mut s, &mut spc, "spawn 90");
    assert_eq!(pigs(&mut s), 4);
    assert_eq!(
        run(&mut s, &mut spc, "spawn dragon"),
        vec![format!("§4{}", crate::commands::NPC_NOT_FOUND)]
    );
    assert!(run(&mut s, &mut spc, "spawn list")[0].contains("Pig (90), "));
    assert_eq!(
        run(&mut s, &mut spc, "killnpc"),
        vec!["§fNearby NPCs are now dead."]
    );
    assert_eq!(pigs(&mut s), 0);
    // killall counts the dying too, as they're still in the world.
    assert_eq!(run(&mut s, &mut spc, "killall pig"), vec!["§fKilled 4 pig"]);
    run(&mut s, &mut spc, "spawn pig 2");
    assert_eq!(run(&mut s, &mut spc, "killall pig"), vec!["§fKilled 2 pig"]);
    assert_eq!(
        run(&mut s, &mut spc, "killall dragon"),
        vec!["§4Invalid mob: dragon"]
    );

    // Macros: arguments by number, the rest dropped, and no endless recursion.
    let macros = spc.macros();
    std::fs::write(macros.join("kit.txt"), "give $_1 $_2\nmsg done $_3\n")?;
    std::fs::write(macros.join("again.txt"), "macro again\n")?;
    s.inventory.slots = [None; 45];
    let lines = run(&mut s, &mut spc, "macro kit 264 7");
    assert_eq!(lines, vec!["§fdone", "§fMacro finished processing."]);
    assert_eq!(s.inventory.slots[36], Some(stack(264, 7, 0)));
    assert_eq!(spc.settings.last_command, "macro kit 264 7");
    let lines = run(&mut s, &mut spc, "macro again");
    assert!(lines.iter().all(|l| l == "§fMacro finished processing."));
    assert_eq!(
        run(&mut s, &mut spc, "macro list"),
        vec!["§fInstalled Macros:", "§fagain, kit, "]
    );
    assert_eq!(
        run(&mut s, &mut spc, "macro delete kit"),
        vec!["§fMacro successfully deleted"]
    );
    assert_eq!(
        run(&mut s, &mut spc, "macro kit"),
        vec!["§4Could not find specified file."]
    );
    assert_eq!(
        run(&mut s, &mut spc, "macro edit kit"),
        vec!["§4Your operating system does not support this function."]
    );

    // Aliases expand before the command runs.
    run(&mut s, &mut spc, "alias gd give 264");
    s.inventory.slots = [None; 45];
    run(&mut s, &mut spc, "gd 2");
    assert_eq!(s.inventory.slots[36], Some(stack(264, 2, 0)));
    // Commands off in a world stay off.
    spc.settings.disable_commands = true;
    assert_eq!(
        run(&mut s, &mut spc, "heal 1"),
        vec!["§fNice try, but you disabled your commands in this world."]
    );
    spc.settings.disable_commands = false;
    drop(s);
    let _ = std::fs::remove_dir_all(root);
    Ok(())
}

#[test]
fn alpha_inventory_syncs() -> Result<()> {
    use crate::inventory::ItemStack;
    let (mut session, packets, sent, _peer) = packet_session()?;
    session.speak(protocol::Version::Alpha126);
    let item = |id, count| {
        Some(ItemStack {
            id,
            count,
            damage: 0,
        })
    };
    let mut main = vec![None; 37];
    (main[0], main[9], main[36]) = (item(1, 10), item(3, 5), item(4, 64));
    let armor = [item(301, 1), None, None, item(298, 1)];
    deliver(
        &mut session,
        &packets,
        Packet::PlayerInventory {
            kind: -1,
            stacks: main.clone(),
        },
    )?;
    deliver(
        &mut session,
        &packets,
        Packet::PlayerInventory {
            kind: -3,
            stacks: armor.to_vec(),
        },
    )?;
    let slots = session.inventory.slots;
    assert_eq!(
        [slots[36], slots[9], slots[8], slots[5]],
        [main[0], main[9], armor[0], armor[3]]
    );
    // Tops up the first stone stack, then takes the first empty slot.
    deliver(
        &mut session,
        &packets,
        Packet::Pickup(ItemStack {
            id: 1,
            count: 60,
            damage: 0,
        }),
    )?;
    (main[0], main[1]) = (item(1, 64), item(1, 6));
    assert_eq!(session.inventory.slots[37], main[1]);
    for _ in 0..21 {
        session.alpha_tick()?;
    }
    assert_eq!(sent.try_recv()?, protocol::alpha::held_item(1));
    assert_eq!(sent.try_recv()?, protocol::alpha::inventory(-1, &main));
    assert_eq!(sent.try_recv()?, protocol::alpha::inventory(-2, &[None; 4]));
    assert_eq!(sent.try_recv()?, protocol::alpha::inventory(-3, &armor));
    for _ in 0..21 {
        session.alpha_tick()?;
    }
    assert!(
        sent.try_recv().is_err(),
        "an unchanged inventory is not resent"
    );
    Ok(())
}

#[test]
#[ignore = "requires a disposable Alpha 1.2.6 or Beta 1.1_02 server with Oxide_Alpha opped; OXIDE_TEST_SERVER selects its address"]
fn alpha_server_roundtrip() -> Result<()> {
    use crate::player::{Input, Player};
    use crate::{
        block,
        interactions::{Command, Controller, InteractionInput},
        targeting::{BlockHit, Target},
    };
    use glam::{DVec3, IVec3};
    #[track_caller]
    fn wait(s: &mut Session, me: &mut Player, p: impl Fn(&Session) -> bool) -> Result<()> {
        let caller = std::panic::Location::caller();
        let end = Instant::now() + Duration::from_secs(20);
        while !p(s) {
            tick(s, me)?;
            ensure!(
                Instant::now() < end,
                "Timed out at {caller}; slots={:?}; feet={:?}; entities={:?}",
                s.inventory.slots,
                s.spawn,
                s.entities
                    .tracked
                    .values()
                    .map(|e| (&e.kind, e.transform(Instant::now()).0))
                    .collect::<Vec<_>>()
            );
        }
        Ok(())
    }
    fn tick(s: &mut Session, me: &mut Player) -> Result<()> {
        s.poll()?;
        if let Some(e) = &s.disconnected {
            bail!("{e}");
        }
        if let Some(pose) = s.correction.take() {
            me.teleport(pose.feet);
        }
        me.alpha = true;
        me.advance(0.05, &s.terrain, Input::default(), 0.);
        // Looking down, so given items drop at the player's feet.
        let pose = Pose {
            feet: me.feet,
            yaw: 0.,
            pitch: 90.,
        };
        s.update_position(pose, me.on_ground)?;
        s.spawn = Some(pose);
        thread::sleep(Duration::from_millis(50));
        Ok(())
    }
    fn count(s: &Session, id: u16) -> u32 {
        s.inventory.slots[9..]
            .iter()
            .flatten()
            .filter(|v| v.id == id)
            .map(|v| u32::from(v.count))
            .sum()
    }
    fn select(s: &mut Session, me: &mut Player, id: u16) -> Result<()> {
        let slot = s
            .inventory
            .hotbar()
            .iter()
            .position(|v| v.is_some_and(|v| v.id == id))
            .context("Required item is not in hotbar")?;
        s.select_slot(slot as u8)?;
        tick(s, me)
    }
    let address = std::env::var("OXIDE_TEST_SERVER")?;
    let mut s = Session::join(&address, "Oxide_Alpha")?;
    let version = s.version().name();
    ensure!(s.version().alpha_rules(), "Detected as {version}");
    let mut me = Player::new(s.spawn.unwrap().feet);
    for _ in 0..40 {
        tick(&mut s, &mut me)?;
    }
    let (cobble, picks, chests) = (count(&s, 4), count(&s, 274), count(&s, 54));
    for give in ["4 8", "274 1", "54 1"] {
        s.say(&format!("/give Oxide_Alpha {give}"))?;
    }
    wait(&mut s, &mut me, |s| {
        count(s, 4) >= cobble + 8 && count(s, 274) > picks && count(s, 54) > chests
    })?;
    println!("{version}: /give arrived");

    let feet = s.spawn.unwrap().feet;
    let center = feet.floor().as_ivec3();
    let base = (-3..=3)
        .flat_map(|dx| (-2..=0).flat_map(move |dy| (-3..=3).map(move |dz| IVec3::new(dx, dy, dz))))
        .map(|d| center + d)
        .find(|&pos| {
            let state = s.terrain.block_state(pos);
            crate::registry::block(state.0).is_some_and(|b| b.opaque)
                && !crate::placement::activates(state)
                && s.terrain.block(pos + IVec3::Y) == block::AIR
                && s.terrain.block(pos + IVec3::Y * 2) == block::AIR
                && (feet + DVec3::Y * 1.62).distance(pos.as_dvec3() + DVec3::new(0.5, 1., 0.5)) < 4.
                && crate::shapes::player_clear(pos + IVec3::Y, block::STONE, 0, feet)
                && [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z]
                    .iter()
                    .all(|&d| s.terrain.block(pos + IVec3::Y + d) != block::CHEST)
        })
        .context("No clear floor within reach")?;
    let state = s.terrain.block_state(base);
    let base = BlockHit {
        pos: base,
        face: 1,
        state,
        bounds: crate::shapes::selection(base, state.0, state.1).unwrap(),
        distance: 1.,
    };
    let placed = base.pos + IVec3::Y;
    select(&mut s, &mut me, 4)?;
    let held = s.inventory.held().unwrap().count;
    s.interact(Command::Use(Some(base)))?;
    wait(&mut s, &mut me, |s| {
        s.terrain.block(placed) == block::COBBLESTONE
            && s.inventory.held().is_none_or(|v| v.count == held - 1)
    })?;
    println!("{version}: placed cobblestone");

    select(&mut s, &mut me, 274)?;
    let wear = s.inventory.held().unwrap().damage;
    let hit = BlockHit {
        pos: placed,
        state: (block::COBBLESTONE, 0),
        bounds: crate::shapes::selection(placed, block::COBBLESTONE, 0).unwrap(),
        ..base
    };
    let mut controller = Controller::default();
    controller.alpha = true;
    controller.press_attack();
    let mut ticks = 0;
    while s.terrain.block(placed) != block::AIR {
        let input = InteractionInput {
            attack: true,
            target: Some(Target::Block(hit)),
            held: s.inventory.held(),
            on_ground: true,
            ..Default::default()
        };
        for c in controller.advance(0.05, input, &s.terrain) {
            s.interact(c)?;
        }
        tick(&mut s, &mut me)?;
        ticks += 1;
        ensure!(ticks < 100, "The server never broke the block");
    }
    for c in controller.reset() {
        s.interact(c)?;
    }
    wait(&mut s, &mut me, |s| {
        s.inventory.held().is_some_and(|v| v.damage == wear + 1)
    })?;
    let had = count(&s, 4);
    wait(&mut s, &mut me, |s| {
        count(s, 4) > had
            || s.entities.tracked.values().any(|e| {
                matches!(e.kind, crate::entities::Kind::Item { id: 4, .. })
                    && e.transform(Instant::now()).0.distance(placed.as_dvec3()) < 3.
            })
    })?;
    println!("{version}: dug it back in {ticks} ticks, with wear and its drop");

    select(&mut s, &mut me, 54)?;
    s.interact(Command::Use(Some(base)))?;
    wait(&mut s, &mut me, |s| s.terrain.block(placed) == block::CHEST)?;
    let chest = BlockHit {
        pos: placed,
        state: (block::CHEST, 0),
        bounds: crate::shapes::selection(placed, block::CHEST, 0).unwrap(),
        ..base
    };
    s.interact(Command::Use(Some(chest)))?;
    wait(&mut s, &mut me, |s| {
        s.inventory.window.as_ref().is_some_and(|w| {
            w.slots[w.top_slots..]
                .iter()
                .any(|v| v.is_some_and(|v| v.id == 4))
        })
    })?;
    let w = s.inventory.window.as_ref().unwrap();
    ensure!(w.top_slots == 27, "Wrong chest size");
    let to = w.slots[..w.top_slots]
        .iter()
        .position(Option::is_none)
        .context("Chest is full")?;
    let from = (w.top_slots..w.slots.len())
        .find(|&i| w.slots[i].is_some_and(|v| v.id == 4))
        .unwrap();
    ensure!(s.inventory.click_now(from as i16, 0, false));
    ensure!(s.inventory.click_now(to as i16, 0, false));
    s.send_inventory_clicks()?;
    s.close_window()?;
    // Let the inventory sync, which comes every 21 ticks, before leaving.
    for _ in 0..30 {
        tick(&mut s, &mut me)?;
    }
    let slots = s.inventory.slots;
    drop(s);
    thread::sleep(Duration::from_millis(500));

    let mut s = Session::join(&address, "Oxide_Alpha")?;
    me.teleport(s.spawn.unwrap().feet);
    wait(&mut s, &mut me, |s| s.inventory.slots[9..] == slots[9..])?;
    s.interact(Command::Use(Some(chest)))?;
    wait(&mut s, &mut me, |s| {
        s.inventory
            .window
            .as_ref()
            .is_some_and(|w| w.slots[to].is_some_and(|v| v.id == 4))
    })?;
    s.close_window()?;
    println!(
        "{version} VERIFIED: detection, /give, placing, digging, wear, chest storage, inventory kept across rejoin"
    );
    Ok(())
}

fn offer(host: &str, port: i32, version: i32, token: &str) -> crate::evolutions::Offer {
    crate::evolutions::Offer {
        host: host.into(),
        port: port.into(),
        version,
        token: token.into(),
    }
}

#[test]
fn hydra_channel_rejects_bad_offers() {
    let channel = crate::hydra::HydraChannel::default();
    // Version 1 was the channel on a TCPModem stream, which this client no longer speaks.
    for version in [0, 1, 3] {
        assert!(
            channel
                .establish(&offer("127.0.0.1", 25570, version, "t"))
                .is_err(),
            "version {version}"
        );
    }
    assert!(
        channel.establish(&offer("127.0.0.1", 0, 2, "t")).is_err(),
        "port 0"
    );
    assert!(
        channel
            .establish(&offer("127.0.0.1", 70_000, 2, "t"))
            .is_err(),
        "port range"
    );
    assert!(
        channel.establish(&offer("", 25570, 2, "t")).is_err(),
        "empty host"
    );
    assert!(
        channel
            .establish(&offer("127.0.0.1", 25570, 2, ""))
            .is_err(),
        "empty token"
    );
    assert!(
        channel
            .establish(&offer("127.0.0.1", 25570, 2, &"t".repeat(65)))
            .is_err(),
        "long token"
    );
    channel.close();
    assert!(
        channel
            .establish(&offer("127.0.0.1", 25570, 2, "t"))
            .is_err(),
        "closed"
    );
    assert!(!channel.is_open());
    assert!(!channel.send(crate::hydra::channel::emote_stop()));
}

fn spawn_player(session: &mut Session, id: i32, name: &str, now: Instant) -> Result<()> {
    session.entities.apply(
        crate::entities::Update::Spawn {
            id,
            kind: crate::entities::Kind::Player(name.into()),
            position: glam::DVec3::ZERO,
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        },
        now,
    )
}

pub(crate) fn built_in_emote(id: &str) -> Arc<crate::emote::Clip> {
    crate::emote::Library::built_in()
        .find(id)
        .expect("built-in emote")
        .clone()
}

/// The HydraProtocol plugin's side of the channel, as `NetServer` runs it: accept the client's
/// connection, check its HELLO, welcome it. No UDP port is offered, so everything is on TCP.
fn accept_hydra_client(listener: &TcpListener, token: &str) -> Result<TcpStream> {
    use crate::hydra::channel;
    let (stream, _) = listener.accept()?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let hello = channel::read_frame(&mut &stream, channel::MAX_FRAME)?.context("no HELLO")?;
    ensure!(channel::server::read_hello(&hello)? == token, "wrong token");
    (&stream).write_all(&channel::server::welcome())?;
    Ok(stream)
}

/// A server that speaks the Evolutions protocol sees the login's connection type and says so before
/// its own Packet1Login. The client answers each handshake, sends the ping straight back, takes
/// the privileges and the player list, and asks for the list.
#[test]
fn an_evolutions_server_is_answered_and_its_list_and_privileges_taken() -> Result<()> {
    use crate::{evolutions, flight, wire::ReadJavaExt};
    const SESSION: &[u8] = include_bytes!("../evolutions/session.bin");
    fn read_event(read: &mut impl std::io::Read) -> Result<serde_json::Value> {
        ensure!(read.read_java_byte()? as u8 == 221, "expected an event");
        let units = (0..read.read_java_int()?)
            .map(|_| Ok(read.read_java_short()? as u16))
            .collect::<Result<Vec<_>>>()?;
        Ok(serde_json::from_str(&String::from_utf16(&units)?)?)
    }
    let game = TcpListener::bind("127.0.0.1:0")?;
    let address = game.local_addr()?;
    let server = thread::spawn(move || -> Result<TcpStream> {
        let (mut peer, _) = game.accept()?;
        peer.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut read = std::io::BufReader::new(peer.try_clone()?);
        ensure!(read.read_java_byte()? == 2, "client handshake");
        read.read_java_string16(16)?;
        let mut bytes = vec![2];
        bytes.write_java_string16("-")?;
        peer.write_all(&bytes)?;
        ensure!(read.read_java_byte()? == 1, "client login");
        read.read_java_int()?;
        read.read_java_string16(16)?;
        read.read_java_long()?;
        ensure!(read.read_java_byte()? == 41, "the connection type");
        // The session, its ping, an event nobody knows and then the login.
        let mut bytes = SESSION.to_vec();
        bytes.extend(protocol::event(r#"{"protocol":1,"type":"x:Y","data":{}}"#)?);
        bytes.push(1);
        bytes.extend(1_i32.to_be_bytes());
        bytes.write_java_string16("")?;
        bytes.extend(173_i64.to_be_bytes());
        bytes.push(0);
        peer.write_all(&bytes)?;
        let response = read_event(&mut read)?;
        ensure!(response["type"] == "HANDSHAKE_RESPONSE", "{response}");
        ensure!(response["data"]["clientType"] == "OXIDE", "{response}");
        ensure!(read.read_java_byte()? as u8 == 222, "the ping's answer");
        ensure!(read.read_java_long()? == 0x0123_4567_89AB_CDEF, "the time");
        let request = read_event(&mut read)?;
        ensure!(request["type"] == "PLAYER_LIST", "{request}");
        // A proxy moves the player to another server, which is answered too.
        peer.write_all(&protocol::event(
            r#"{"protocol":1,"type":"HANDSHAKE_INITIATION","data":{}}"#,
        )?)?;
        let response = read_event(&mut read)?;
        ensure!(response["type"] == "HANDSHAKE_RESPONSE", "{response}");
        Ok(peer)
    });
    let connection = Connection::connect(
        &address.to_string(),
        "Hydra_Test",
        protocol::Version::Beta173,
    )?;
    let mut session = Session::from_connection(connection);
    assert!(!session.flight_refused(), "a plain server says nothing");
    let deadline = Instant::now() + Duration::from_secs(5);
    let take = |session: &mut Session| -> Result<Packet> {
        ensure!(Instant::now() < deadline, "the server's word never came");
        let packet =
            (session.connection.as_ref().unwrap().events).recv_timeout(Duration::from_secs(5))?;
        if let Packet::Evolutions(event) = &packet {
            session.evolutions.apply(event.clone());
        }
        Ok(packet)
    };
    while !matches!(take(&mut session)?, Packet::Login { .. }) {}
    assert!(session.permitted(flight::PERMISSION));
    assert!(!session.permitted("oxide.pets") && !session.flight_refused());
    let list = session.player_list("Hydra_Test");
    assert!(list.complete);
    let names: Vec<_> = list.players.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Hydra_Test", "Notch"]);
    session.advance_remote_emotes(Instant::now());

    while !matches!(
        take(&mut session)?,
        Packet::Evolutions(evolutions::Event::Handshake { .. })
    ) {}
    assert!(!session.permitted(flight::PERMISSION) && session.flight_refused());
    assert!(!session.player_list("Hydra_Test").complete);
    server.join().unwrap()?;
    Ok(())
}

/// A Hydra server sees the login's dimension marker and offers the channel before its own
/// Packet1Login; the client connects, presents the offer's token and, once welcomed, says how
/// it is set up, is told its permissions and the other players' status, and emotes travel both
/// ways. A second offer is ignored.
#[test]
fn hydra_server_offer_opens_channel_and_carries_emotes() -> Result<()> {
    use crate::{hydra::channel, wire::ReadJavaExt};
    let game = TcpListener::bind("127.0.0.1:0")?;
    let channel_listener = TcpListener::bind("127.0.0.1:0")?;
    let game_address = game.local_addr()?;
    let channel_port = i32::from(channel_listener.local_addr()?.port());
    let wave = built_in_emote("wave");
    let server_wave = wave.source.to_string();
    type Seen = (
        (String, String),
        Vec<(String, String, u32, String)>,
        crate::pet::sync::Told,
    );
    // Where the other player's mini player is: half a block behind them, running.
    let mini_told = crate::pet::sync::Told {
        offset: [0, 0, -16],
        yaw: 0,
        pitch: 0,
        bits: crate::pet::sync::SPRINTING,
    };
    let server = thread::spawn(move || -> Result<Seen> {
        let (mut peer, _) = game.accept()?;
        peer.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut read = std::io::BufReader::new(peer.try_clone()?);
        ensure!(read.read_java_byte()? == 2, "client handshake");
        read.read_java_string16(16)?;
        let mut bytes = vec![2];
        bytes.write_java_string16("-")?;
        peer.write_all(&bytes)?;
        ensure!(read.read_java_byte()? == 1, "client login");
        ensure!(read.read_java_int()? == 14, "protocol 14");
        read.read_java_string16(16)?;
        read.read_java_long()?;
        let dimension = read.read_java_byte()?;
        ensure!(
            dimension == protocol::EVOLUTIONS_LOGIN_DIMENSION,
            "marker {dimension}"
        );
        // The second offer is passed over.
        let mut bytes = Vec::new();
        for token in ["tok-1", "tok-2"] {
            let offer = serde_json::json!({
                "protocol": 1,
                "type": "oxide:CHANNEL_OFFER",
                "data": { "host": "127.0.0.1", "port": channel_port, "version": 2, "token": token },
            });
            bytes.extend(protocol::event(&offer.to_string())?);
        }
        bytes.push(1); // login: entity id, unused string, seed, dimension
        bytes.extend(1_i32.to_be_bytes());
        bytes.write_java_string16("")?;
        bytes.extend(173_i64.to_be_bytes());
        bytes.push(0);
        peer.write_all(&bytes)?;

        let stream = accept_hydra_client(&channel_listener, "tok-1")?;
        // The client says what it is, that its player walks classic and which pet they have.
        let frame =
            channel::read_frame(&mut &stream, channel::MAX_FRAME)?.context("no CLIENT_STATUS")?;
        let mut statuses = vec![channel::server::read_client_status(&frame)?];
        // And where that pet is: once, though the game says it every frame.
        let frame =
            channel::read_frame(&mut &stream, channel::MAX_FRAME)?.context("no PET_STATE")?;
        let pet_told = channel::server::read_pet_state(&frame)?;
        // It is staff, bar one node; another player (entity 8) walks classic too, and has a
        // mini player with them.
        (&stream).write_all(&channel::server::permissions(&[
            "-oxide.staff.vanish",
            "oxide.staff.*",
        ])?)?;
        (&stream).write_all(&channel::server::player_status_named(
            8,
            channel::FLAG_CLASSIC_WALK
                | u32::from(crate::pet::Pet::MiniPlayer.number()) << channel::PET_SHIFT,
            "&bMini",
        )?)?;
        (&stream).write_all(&channel::server::pet_state_of(8, mini_told))?;
        // Another player (entity 8) is already waving; then stops.
        (&stream).write_all(&channel::server::emote_played(
            8,
            100,
            "wave",
            &server_wave,
        )?)?;
        (&stream).flush()?;
        // The player turns the classic walk off and the pet away: one more status, not one
        // per frame.
        let frame =
            channel::read_frame(&mut &stream, channel::MAX_FRAME)?.context("no CLIENT_STATUS")?;
        statuses.push(channel::server::read_client_status(&frame)?);
        // The client's own emote arrives with its clip.
        let frame =
            channel::read_frame(&mut &stream, channel::MAX_FRAME)?.context("no EMOTE_PLAY")?;
        let played = channel::server::read_emote_play(&frame)?;
        let frame =
            channel::read_frame(&mut &stream, channel::MAX_FRAME)?.context("no EMOTE_STOP")?;
        ensure!(frame.kind == channel::EMOTE_STOP, "expected EMOTE_STOP");
        (&stream).write_all(&channel::server::emote_stopped(8))?;
        // The permissions are taken back and the other player's walk is the usual one again.
        (&stream).write_all(&channel::server::permissions(&[])?)?;
        (&stream).write_all(&channel::server::player_status(8, 0))?;
        (&stream).flush()?;
        // Only one channel: a second connection attempt would show up here.
        channel_listener.set_nonblocking(true)?;
        ensure!(channel_listener.accept().is_err(), "second offer was used");
        // The client closes the channel when the game connection goes away.
        match (&stream).read(&mut [0; 16]) {
            Ok(0) => {}
            Ok(_) => bail!("the client said more than was expected"),
            // Five seconds without an end; any other error is the connection's end.
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                bail!("channel outlived the game connection")
            }
            Err(_) => {}
        }
        Ok((played, statuses, pet_told))
    });
    let connection = Connection::connect(
        &game_address.to_string(),
        "Hydra_Test",
        protocol::Version::Beta173,
    )?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while !connection.hydra().is_open() {
        ensure!(Instant::now() < deadline, "Hydra channel never opened");
        thread::sleep(Duration::from_millis(10));
    }
    assert!(
        matches!(
            connection.events.recv_timeout(Duration::from_secs(5))?,
            Packet::Login { .. }
        ),
        "the game login still arrives after the offer"
    );
    let mut session = Session::from_connection(connection);
    session.entities.own_id = Some(1);
    spawn_player(&mut session, 8, "Waver", Instant::now())?;
    assert!(session.hydra_open());
    assert!(
        !session.permitted("oxide.staff.flight"),
        "nothing is permitted before the server's list arrives"
    );
    // The game says this every frame; the server hears it once.
    let kitten = (crate::pet::Pet::Cat(crate::pet::Coat::Tabby), true);
    session.share_status(true, kitten, "&6Tibbles");
    session.share_status(true, kitten, "&6Tibbles");
    // The kitten sits a block east of the player and two north.
    let feet = glam::DVec3::new(8.5, 64., 8.5);
    let pose = crate::pet::sync::Pose {
        position: feet + glam::DVec3::new(1., 0., -2.),
        yaw: 0.,
        pitch: 0.,
        sitting: true,
        sneaking: false,
        sprinting: false,
        dancing: false,
        still: true,
    };
    let frame_time = Instant::now();
    session.share_pet(kitten, Some((pose, frame_time)), feet, frame_time);
    session.share_pet(kitten, Some((pose, frame_time)), feet, frame_time);

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        session.advance_remote_emotes(Instant::now());
        if session.entities.tracked[&8].emote.is_some() {
            break;
        }
        ensure!(
            Instant::now() < deadline,
            "the other player's emote never showed"
        );
        thread::sleep(Duration::from_millis(10));
    }
    let playing = session.entities.tracked[&8].emote.clone().unwrap();
    assert_eq!(playing.clip.id, "wave");
    assert_eq!(playing.clip.length, wave.length);
    // The permissions and the other player's status came before the emote.
    assert!(session.permitted("oxide.staff.flight"));
    assert!(!session.permitted("oxide.staff.vanish"));
    assert!(!session.permitted("oxide.cosmetic.cape"));
    assert!(session.entities.tracked[&8].classic_walk);
    let pets: Vec<_> = session.player_pets().collect();
    assert_eq!(pets.len(), 1);
    assert_eq!(
        (pets[0].owner, pets[0].pet, pets[0].young),
        (8, crate::pet::Pet::MiniPlayer, false)
    );
    assert_eq!(pets[0].name, "&bMini");
    assert_eq!(pets[0].told, Some(mini_told), "where the mini player is");

    // No pet: there is nothing to be young or to have the name, and nowhere for it to be.
    session.share_status(false, (crate::pet::Pet::None, true), "&6Tibbles");
    session.share_pet((crate::pet::Pet::None, true), None, feet, Instant::now());

    let clap = built_in_emote("clap");
    assert!(session.share_emote(&clap));
    assert!(session.share_emote_stop());
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        session.advance_remote_emotes(Instant::now());
        if session.remote_emote(8).is_none_or(|p| p.stopping())
            && !session.entities.tracked[&8].classic_walk
            && session.player_pets().next().is_none()
        {
            break;
        }
        ensure!(
            Instant::now() < deadline,
            "the other player's emote never stopped"
        );
        thread::sleep(Duration::from_millis(10));
    }
    assert!(
        !session.permitted("oxide.staff.flight"),
        "an empty list takes the permissions back"
    );
    drop(session);
    let ((id, clip), statuses, pet_told) = server.join().unwrap()?;
    assert_eq!(pet_told.offset, [32, 0, -64]);
    assert_eq!(
        pet_told.bits,
        crate::pet::sync::SITTING | crate::pet::sync::STILL
    );
    assert_eq!(id, "clap");
    assert_eq!(clip, &*clap.source);
    let version = crate::hydra::CLIENT_VERSION.to_owned();
    assert_eq!(
        statuses,
        [
            // A young tabby is pet 3. Every status says the client is Oxide.
            (
                "Oxide".to_owned(),
                version.clone(),
                channel::FLAG_OXIDE
                    | channel::FLAG_CLASSIC_WALK
                    | channel::FLAG_PET_YOUNG
                    | 3 << channel::PET_SHIFT,
                "&6Tibbles".to_owned()
            ),
            (
                "Oxide".to_owned(),
                version,
                channel::FLAG_OXIDE,
                String::new()
            )
        ]
    );
    Ok(())
}

/// A server that does not know the token closes the connection: no channel, and nothing is sent.
#[test]
fn hydra_channel_refused_token_stays_closed() -> Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = i32::from(listener.local_addr()?.port());
    let channel = crate::hydra::HydraChannel::default();
    channel.establish(&offer("127.0.0.1", port, 2, "stale"))?;
    let (stream, _) = listener.accept()?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let hello = crate::hydra::channel::read_frame(&mut &stream, 1024)?.context("no HELLO")?;
    drop(stream);
    thread::sleep(Duration::from_millis(300));
    assert!(!channel.is_open());
    assert!(!channel.send(crate::hydra::channel::emote_stop()));
    assert!(channel.take_events().is_empty());
    assert_eq!(&hello.payload[2..], b"stale");
    channel.close();
    Ok(())
}

/// A feature's own channel shares the connection with the game's messages, and a server's PING
/// is answered on the network thread, whatever the game is doing.
#[test]
fn hydra_channel_carries_a_features_own_channel() -> Result<()> {
    use crate::hydra::{channel, transport::Delivery};
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = i32::from(listener.local_addr()?.port());
    let hydra = crate::hydra::HydraChannel::default();
    assert!(
        hydra
            .channels()
            .register(channel::PING, Delivery::Reliable, 8, |_| Ok(()))
            .is_err(),
        "the game's own messages are registered already"
    );
    let (got, heard) = std::sync::mpsc::channel();
    hydra
        .channels()
        .register(0x71, Delivery::Realtime, 8, move |frame| {
            let _ = got.send(frame.payload.clone());
            Ok(())
        })?;
    assert!(!hydra.send_realtime(vec![0, 0, 0, 2, 0x71, 1]), "not open");
    hydra.establish(&offer("127.0.0.1", port, 2, "tok"))?;
    let stream = accept_hydra_client(&listener, "tok")?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while !hydra.is_open() {
        ensure!(Instant::now() < deadline, "Hydra channel never opened");
        thread::sleep(Duration::from_millis(10));
    }
    (&stream).write_all(&[0, 0, 0, 2, 0x71, 9])?;
    (&stream).write_all(&channel::ping(77))?;
    assert_eq!(heard.recv_timeout(Duration::from_secs(5))?, [9]);
    let pong = channel::read_frame(&mut &stream, channel::MAX_FRAME)?.context("no PING")?;
    assert_eq!(
        (pong.kind, pong.payload),
        (channel::PING, vec![0, 0, 0, 77])
    );
    // With no UDP port offered, the feature's realtime messages travel on the connection.
    assert!(hydra.send_realtime(vec![0, 0, 0, 2, 0x71, 1]));
    let sent = channel::read_frame(&mut &stream, channel::MAX_FRAME)?.context("no message")?;
    assert_eq!((sent.kind, sent.payload), (0x71, vec![1]));
    hydra.close();
    assert!(!hydra.is_open());
    Ok(())
}

#[test]
fn remote_emotes_pose_only_other_players() -> Result<()> {
    let (mut session, _packets, _sent, _peer) = packet_session()?;
    let now = Instant::now();
    session.entities.own_id = Some(7);
    spawn_player(&mut session, 7, "Me", now)?;
    spawn_player(&mut session, 8, "Other", now)?;
    session.entities.apply(
        crate::entities::Update::Spawn {
            id: 12,
            kind: crate::entities::Kind::Object { kind: 1 },
            position: glam::DVec3::ZERO,
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        },
        now,
    )?;
    let wave = built_in_emote("wave");
    for entity in [7, 8, 12] {
        session.remote_emote_started(entity, Duration::ZERO, "wave", &wave.source, now);
    }
    session.remote_emote_started(9, Duration::ZERO, "broken", "{not json", now);
    session.advance_remote_emotes(now);
    assert!(
        session.remote_emote(7).is_none(),
        "our own emote is ours to play"
    );
    assert!(
        session.remote_emote(9).is_none(),
        "an unreadable clip is skipped"
    );
    assert_eq!(
        session.entities.tracked[&8]
            .emote
            .as_ref()
            .map(|p| p.clip.id.as_str()),
        Some("wave")
    );
    assert!(
        session
            .entities
            .tracked
            .get(&7)
            .is_none_or(|own| own.emote.is_none())
    );
    assert!(
        session.entities.tracked[&12].emote.is_none(),
        "only players emote"
    );
    Ok(())
}

/// The classic walk a Hydra server reports is drawn on that player alone, whenever its entity
/// arrives, until the server says otherwise.
#[test]
fn player_status_marks_only_other_players() -> Result<()> {
    use crate::hydra::channel::FLAG_CLASSIC_WALK;
    let (mut session, _packets, _sent, _peer) = packet_session()?;
    let now = Instant::now();
    session.entities.own_id = Some(7);
    spawn_player(&mut session, 7, "Me", now)?;
    spawn_player(&mut session, 8, "Other", now)?;
    session.entities.apply(
        crate::entities::Update::Spawn {
            id: 12,
            kind: crate::entities::Kind::Mob(90),
            position: glam::DVec3::ZERO,
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        },
        now,
    )?;
    // Entity 9 is not in view yet; 0x40 is a flag this client does not know.
    for entity in [7, 8, 9, 12] {
        session.hydra_player_status(entity, FLAG_CLASSIC_WALK | 0x40, "");
    }
    session.hydra_player_status(10, 0x40, "");
    session.advance_remote_emotes(now);
    // The session does not track its own player's entity.
    let classic = |session: &Session, id: i32| {
        session
            .entities
            .tracked
            .get(&id)
            .is_some_and(|entity| entity.classic_walk)
    };
    assert!(classic(&session, 8));
    assert!(
        !classic(&session, 7),
        "our own walk is this client's setting"
    );
    assert!(!classic(&session, 12), "only players walk classic");
    spawn_player(&mut session, 9, "Late", now)?;
    spawn_player(&mut session, 10, "Usual", now)?;
    session.advance_remote_emotes(now);
    assert!(classic(&session, 9), "the status waited for its player");
    assert!(!classic(&session, 10));

    session.hydra_player_status(8, 0, "");
    session.advance_remote_emotes(now);
    assert!(!classic(&session, 8) && classic(&session, 9));

    // The server's word that a player plays on Oxide, on that player alone and never our own.
    use crate::hydra::channel::FLAG_OXIDE;
    for entity in [7, 9, 10, 12] {
        session.hydra_player_status(entity, FLAG_OXIDE, "");
    }
    session.advance_remote_emotes(now);
    let oxide = |session: &Session, id: i32| {
        session
            .entities
            .tracked
            .get(&id)
            .is_some_and(|entity| entity.oxide_client)
    };
    assert!(oxide(&session, 9) && oxide(&session, 10));
    assert!(!oxide(&session, 7), "our own nameplate is not drawn");
    assert!(!oxide(&session, 12), "only players are marked");
    assert!(!oxide(&session, 8));
    assert!(!classic(&session, 9), "the walk went with its flag");
    session.hydra_player_status(10, 0, "");
    session.advance_remote_emotes(now);
    assert!(
        !oxide(&session, 10),
        "a channel that ended unmarks its player"
    );

    // Permissions count only while the server's channel is there to take them back.
    session.hydra_permissions(vec!["oxide.*".into()]);
    assert!(!session.hydra_open());
    assert!(!session.permitted("oxide.staff.flight"));
    Ok(())
}

/// Without a Hydra server's player list, the tab list and chat know this player and the players
/// in view, marked where an older Hydra server's status says they play on Oxide; this player is
/// marked on any server. A list sent on a channel that is not open counts for nothing. An Oxide
/// player's chat line has the mark before their name, this player's own too, and a line that
/// names them in its message does not.
#[test]
fn the_player_list_falls_back_to_the_players_in_view() -> Result<()> {
    use crate::hydra::channel::{FLAG_OXIDE, ListedPlayer};
    let (mut session, packets, _sent, _peer) = packet_session()?;
    session.connection.as_mut().expect("a connection").username = "Me".into();
    let now = Instant::now();
    session.entities.own_id = Some(7);
    for (id, name) in [(7, "Me"), (8, "Alice"), (9, "Bob")] {
        spawn_player(&mut session, id, name, now)?;
    }
    session.hydra_player_status(8, FLAG_OXIDE, "");
    session.advance_remote_emotes(now);
    let listed = |session: &Session| {
        let list = session.player_list("Me");
        let players: Vec<(String, bool)> = list
            .players
            .iter()
            .map(|player| (player.name.clone(), player.oxide()))
            .collect();
        (players, list.complete)
    };
    let in_view = vec![
        ("Me".to_owned(), true),
        ("Alice".to_owned(), true),
        ("Bob".to_owned(), false),
    ];
    assert_eq!(listed(&session), (in_view.clone(), false));
    session.hydra_player_list(vec![ListedPlayer {
        name: "Zed".into(),
        display_name: String::new(),
        flags: FLAG_OXIDE,
        ping: Some(80),
    }]);
    assert_eq!(listed(&session), (in_view, false), "no channel, no list");

    for (line, shown) in [
        ("<Alice> hi", "\u{e000} <Alice> hi"),
        ("<Me> my own", "\u{e000} <Me> my own"),
        ("<Bob> Alice: hi", "<Bob> Alice: hi"),
        ("\u{e000}<Bob> hi", "<Bob> hi"),
    ] {
        deliver(&mut session, &packets, Packet::Chat(line.into()))?;
        assert_eq!(
            session.chat.front().map(|(text, _)| text.as_str()),
            Some(shown)
        );
        assert!(
            session.mod_chat.iter().any(|text| text == line),
            "mods read the line as it came"
        );
    }
    Ok(())
}

/// A player whose status from the server has the Oxide flag is on the Oxide client, and
/// their name is marked. A status without it, for the walk or a pet, is another client's
/// and marks nobody. Never this client's own player, and never a mob.
#[test]
fn a_player_the_server_flags_is_on_the_oxide_client() -> Result<()> {
    use crate::hydra::channel::{FLAG_CLASSIC_WALK, FLAG_OXIDE};
    let (mut session, _packets, _sent, _peer) = packet_session()?;
    let now = Instant::now();
    session.entities.own_id = Some(7);
    for (id, name) in [(7, "Me"), (8, "Oxide"), (9, "Other"), (10, "Vanilla")] {
        spawn_player(&mut session, id, name, now)?;
    }
    session.entities.apply(
        crate::entities::Update::Spawn {
            id: 12,
            kind: crate::entities::Kind::Mob(90),
            position: glam::DVec3::ZERO,
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        },
        now,
    )?;
    for (entity, flags) in [
        (7, FLAG_OXIDE),
        (8, FLAG_OXIDE),
        (9, FLAG_CLASSIC_WALK),
        (11, FLAG_OXIDE),
        (12, FLAG_OXIDE),
    ] {
        session.hydra_player_status(entity, flags, "");
    }
    session.advance_remote_emotes(now);
    let marked = |session: &Session, id: i32| {
        session
            .entities
            .tracked
            .get(&id)
            .is_some_and(|entity| entity.oxide_client)
    };
    assert!(marked(&session, 8));
    assert!(
        !marked(&session, 9),
        "a status without the flag is another client's"
    );
    assert!(!marked(&session, 10), "the server said nothing of them");
    assert!(!marked(&session, 7) && !marked(&session, 12));
    // The status waits for a player not yet in view, and outlasts one sent again.
    spawn_player(&mut session, 11, "Late", now)?;
    spawn_player(&mut session, 8, "Oxide", now)?;
    session.advance_remote_emotes(now);
    assert!(marked(&session, 11) && marked(&session, 8));
    // Their channel ended: the server takes the status back.
    session.hydra_player_status(8, 0, "");
    session.advance_remote_emotes(now);
    assert!(!marked(&session, 8) && marked(&session, 11));
    Ok(())
}

/// The pet a Hydra server reports is its player's, by entity: which pet and whether it is a
/// young one, out of the status flags. This client's own is not among them, nor is a pet it
/// does not know.
#[test]
fn player_status_names_the_other_players_pets() -> Result<()> {
    use crate::hydra::channel::{FLAG_CLASSIC_WALK, FLAG_PET_YOUNG, PET_MASK, PET_SHIFT};
    use crate::pet::{Coat, Pet};
    let (mut session, _packets, _sent, _peer) = packet_session()?;
    session.entities.own_id = Some(7);
    let flags = |pet: Pet| u32::from(pet.number()) << PET_SHIFT;
    let pets = |session: &Session| -> Vec<(i32, Pet, bool)> {
        session
            .player_pets()
            .map(|pet| (pet.owner, pet.pet, pet.young))
            .collect()
    };
    let names =
        |session: &Session| -> Vec<String> { session.player_pets().map(|pet| pet.name).collect() };
    assert!(pets(&session).is_empty());
    session.hydra_player_status(7, flags(Pet::Pig), "");
    session.hydra_player_status(8, flags(Pet::Cat(Coat::Chonks)) | FLAG_PET_YOUNG, "");
    session.hydra_player_status(9, flags(Pet::MiniPlayer) | FLAG_CLASSIC_WALK | 0x40, "");
    // No pet: the classic walk alone, a young nothing, and a number no pet has yet.
    session.hydra_player_status(10, FLAG_CLASSIC_WALK, "");
    session.hydra_player_status(11, FLAG_PET_YOUNG, "");
    session.hydra_player_status(12, PET_MASK, "");
    assert_eq!(
        pets(&session),
        [
            (8, Pet::Cat(Coat::Chonks), true),
            (9, Pet::MiniPlayer, false)
        ]
    );
    assert_eq!(names(&session), ["", ""]);
    // The pet is changed and named, and the other put away.
    session.hydra_player_status(8, flags(Pet::RedDragon), "&cEmber");
    session.hydra_player_status(9, FLAG_CLASSIC_WALK, "");
    assert_eq!(pets(&session), [(8, Pet::RedDragon, false)]);
    assert_eq!(names(&session), ["&cEmber"]);
    // The name is taken back: the pet stays.
    session.hydra_player_status(8, flags(Pet::RedDragon), "");
    assert_eq!(pets(&session), [(8, Pet::RedDragon, false)]);
    assert_eq!(names(&session), [""]);
    session.hydra_player_status(8, 0, "");
    assert!(pets(&session).is_empty());
    Ok(())
}

/// Where another player's pet is comes after the pet, and stays known while it is the same
/// pet: a new name or the classic walk does not lose it, another pet does.
#[test]
fn pet_states_are_kept_with_the_pet_they_are_of() -> Result<()> {
    use crate::hydra::channel::{FLAG_CLASSIC_WALK, FLAG_PET_YOUNG, PET_SHIFT};
    use crate::pet::{Pet, sync::Told};
    let (mut session, _packets, _sent, _peer) = packet_session()?;
    session.entities.own_id = Some(7);
    let flags = |pet: Pet| u32::from(pet.number()) << PET_SHIFT;
    let told = |x: i16| Told {
        offset: [x, 0, 0],
        yaw: 0,
        pitch: 0,
        bits: 0,
    };
    let where_is = |session: &Session| -> Vec<(i32, Option<Told>)> {
        session
            .player_pets()
            .map(|pet| (pet.owner, pet.told))
            .collect()
    };
    // A place for a pet nobody told of, for a player without one, and for this player's own.
    session.hydra_player_status(9, FLAG_CLASSIC_WALK, "");
    session.hydra_pet_state(8, told(1));
    session.hydra_pet_state(9, told(1));
    session.hydra_pet_state(7, told(1));
    assert!(where_is(&session).is_empty());
    session.hydra_player_status(8, flags(Pet::Pig), "");
    assert_eq!(where_is(&session), [(8, None)], "nowhere until it is said");
    session.hydra_pet_state(8, told(2));
    session.hydra_pet_state(8, told(3));
    assert_eq!(where_is(&session), [(8, Some(told(3)))]);
    // Named, and its owner walks classic: the same pig, in the same place.
    session.hydra_player_status(8, flags(Pet::Pig) | FLAG_CLASSIC_WALK, "Hamlet");
    assert_eq!(where_is(&session), [(8, Some(told(3)))]);
    // Another pet is nowhere until its owner's client says, and so is one that was put away
    // and taken out again.
    session.hydra_player_status(8, flags(Pet::Cow) | FLAG_PET_YOUNG, "");
    assert_eq!(where_is(&session), [(8, None)]);
    session.hydra_pet_state(8, told(4));
    session.hydra_player_status(8, 0, "");
    session.hydra_player_status(8, flags(Pet::Cow) | FLAG_PET_YOUNG, "");
    assert_eq!(where_is(&session), [(8, None)]);
    Ok(())
}

#[test]
fn remote_emotes_bring_their_models() -> Result<()> {
    let (mut session, _packets, _sent, _peer) = packet_session()?;
    let now = Instant::now();
    session.entities.own_id = Some(7);
    spawn_player(&mut session, 8, "Other", now)?;
    // What the other client sends is the clip with its model inside it, well within what the
    // channel carries.
    let tip_hat = built_in_emote("tip_hat");
    assert!(tip_hat.source.len() <= crate::hydra::channel::MAX_CLIP);
    let frame = crate::hydra::channel::emote_play(&tip_hat.id, &tip_hat.source)?;
    assert!(frame.len() <= crate::hydra::channel::MAX_FRAME + 4);
    session.remote_emote_started(
        8,
        Duration::from_millis(900),
        "tip_hat",
        &tip_hat.source,
        now,
    );
    session.advance_remote_emotes(now);
    let playing = session.entities.tracked[&8].emote.as_ref().expect("posed");
    let [hat] = &playing.clip.models[..] else {
        panic!("{:?}", playing.clip.models);
    };
    assert_eq!(hat.socket, crate::emote::Socket::Head);
    assert_eq!(
        hat.model.geometry_json(),
        tip_hat.models[0].model.geometry_json()
    );
    // The other player is drawn with the hat on, from the model's own texture layer.
    let mesh = crate::entity_mesh::build(&session.entities, now, 0.);
    let model_layer =
        |v: &&crate::mesh::Vertex| v.mode == 15. && v.tile >= crate::emote::model::layers::FIRST;
    assert_eq!(mesh.vertices.iter().filter(model_layer).count(), 3 * 6 * 4);
    // A clip that names a file on this computer instead of bringing its model is refused:
    // another player has no say over what this client reads.
    let reaching = r#"{"format": 1, "length": 5,
        "models": {"hat": {"file": "tophat"}},
        "bones": {"head": {"rot": [{"t": 0, "v": [1, 0, 0]}]}}}"#;
    spawn_player(&mut session, 9, "Third", now)?;
    session.remote_emote_started(9, Duration::ZERO, "reach", reaching, now);
    assert!(session.remote_emote(9).is_none());
    Ok(())
}

#[test]
fn remote_emotes_outlast_their_entity_and_end() -> Result<()> {
    let (mut session, _packets, _sent, _peer) = packet_session()?;
    let now = Instant::now();
    session.entities.own_id = Some(7);
    let sit = built_in_emote("sit");
    assert!(sit.looping);
    // Arrives before the player is in view, a second into the emote.
    session.remote_emote_started(8, Duration::from_secs(1), "sit", &sit.source, now);
    session.advance_remote_emotes(now);
    assert!(session.remote_emote(8).is_some());
    spawn_player(&mut session, 8, "Sitter", now)?;
    session.advance_remote_emotes(now);
    assert!(session.entities.tracked[&8].emote.is_some());
    // The entity is sent again (a respawn): the emote carries on.
    spawn_player(&mut session, 8, "Sitter", now)?;
    session.advance_remote_emotes(now);
    assert!(session.entities.tracked[&8].emote.is_some());

    session.remote_emote_stopped(8, now);
    assert!(session.remote_emote(8).unwrap().stopping());
    let faded = now + Duration::from_secs_f32(sit.fade_out / 20. + 0.05);
    session.advance_remote_emotes(faded);
    assert!(session.remote_emote(8).is_none());
    assert!(session.entities.tracked[&8].emote.is_none());

    // A one-shot clip that ended before it reached us never shows.
    let wave = built_in_emote("wave");
    session.remote_emote_started(8, Duration::from_secs(10), "wave", &wave.source, now);
    session.advance_remote_emotes(now);
    assert!(session.entities.tracked[&8].emote.is_none());
    // A stop for someone not emoting is harmless.
    session.remote_emote_stopped(99, now);
    Ok(())
}

/// The whole pipeline against a real server: Poseidon with the HydraProtocol plugin. Each Oxide
/// session says in its login that it speaks the Evolutions protocol, opens the channel the server
/// offers, and sees the others' emotes on their player entities, including one already playing
/// when it joined. All three must spawn within sight of each other.
#[test]
#[ignore = "requires a Poseidon server running HydraProtocol in offline mode; OXIDE_HYDRA_SERVER selects its address"]
fn live_hydra_server_relays_emotes_between_clients() -> Result<()> {
    let address = std::env::var("OXIDE_HYDRA_SERVER").unwrap_or_else(|_| "127.0.0.1:25591".into());
    let deadline = || Instant::now() + Duration::from_secs(20);
    // The entity the session tracks for another player, by name.
    fn player_id(session: &Session, name: &str) -> Option<i32> {
        session.entities.tracked.iter().find_map(|(id, entity)| {
            matches!(&entity.kind, crate::entities::Kind::Player(n) if n == name).then_some(*id)
        })
    }
    fn pump(sessions: &mut [&mut Session]) -> Result<()> {
        for session in sessions.iter_mut() {
            session.poll()?;
            session.advance_remote_emotes(Instant::now());
            if let Some(reason) = &session.disconnected {
                bail!("disconnected: {reason}");
            }
        }
        thread::sleep(Duration::from_millis(20));
        Ok(())
    }
    fn emote_on(session: &Session, name: &str) -> Option<crate::emote::Playing> {
        session.entities.tracked[&player_id(session, name)?]
            .emote
            .clone()
    }

    let mut alice = Session::join(&address, "Hydra_Alice")?;
    let mut bob = Session::join(&address, "Hydra_Bob")?;
    let until = deadline();
    while !(alice.hydra_open()
        && bob.hydra_open()
        && player_id(&alice, "Hydra_Bob").is_some()
        && player_id(&bob, "Hydra_Alice").is_some())
    {
        ensure!(
            Instant::now() < until,
            "channels open: {} {}; see each other: {} {}",
            alice.hydra_open(),
            bob.hydra_open(),
            player_id(&alice, "Hydra_Bob").is_some(),
            player_id(&bob, "Hydra_Alice").is_some()
        );
        pump(&mut [&mut alice, &mut bob])?;
    }

    // Alice waves; Bob sees it on Alice's entity, then sees it fade when she stops.
    let wave = built_in_emote("wave");
    ensure!(alice.share_emote(&wave), "Alice's emote was not sent");
    let until = deadline();
    while emote_on(&bob, "Hydra_Alice").is_none() {
        ensure!(Instant::now() < until, "Bob never saw Alice wave");
        pump(&mut [&mut alice, &mut bob])?;
    }
    assert_eq!(emote_on(&bob, "Hydra_Alice").unwrap().clip.id, "wave");
    assert!(
        emote_on(&alice, "Hydra_Bob").is_none(),
        "Bob did not emote; Alice's own emote is not echoed onto anyone"
    );
    alice.share_emote_stop();
    let until = deadline();
    while emote_on(&bob, "Hydra_Alice").is_some_and(|p| !p.stopping()) {
        ensure!(Instant::now() < until, "Alice's stop never reached Bob");
        pump(&mut [&mut alice, &mut bob])?;
    }

    // Bob sits (a looping clip); Carol joins later and still sees him sitting.
    let sit = built_in_emote("sit");
    thread::sleep(Duration::from_millis(300)); // the server's per-player rate limit
    ensure!(bob.share_emote(&sit), "Bob's emote was not sent");
    let until = deadline();
    while emote_on(&alice, "Hydra_Bob").is_none() {
        ensure!(Instant::now() < until, "Alice never saw Bob sit");
        pump(&mut [&mut alice, &mut bob])?;
    }
    let mut carol = Session::join(&address, "Hydra_Carol")?;
    let until = deadline();
    while emote_on(&carol, "Hydra_Bob").is_none() {
        ensure!(
            Instant::now() < until,
            "Carol never saw Bob's emote (channel open: {}, sees him: {}, told of: {:?})",
            carol.hydra_open(),
            player_id(&carol, "Hydra_Bob").is_some(),
            bob.entities
                .own_id
                .map(|id| carol.remote_emote(id).is_some())
        );
        pump(&mut [&mut alice, &mut bob, &mut carol])?;
    }
    assert_eq!(emote_on(&carol, "Hydra_Bob").unwrap().clip.id, "sit");

    // Bob leaving ends his emote for everyone (entity ids are the same on every client).
    let bob_id = player_id(&carol, "Hydra_Bob").context("Carol cannot see Bob")?;
    drop(bob);
    let until = deadline();
    while carol.remote_emote(bob_id).is_some_and(|p| !p.stopping()) {
        ensure!(
            Instant::now() < until,
            "Bob's emote outlived his connection"
        );
        pump(&mut [&mut alice, &mut carol])?;
    }
    Ok(())
}

#[test]
fn unchanged_local_world_is_not_shown_again() -> Result<()> {
    use super::*;
    use crate::world_entities::Entity;
    use std::sync::atomic::AtomicBool;
    let dir = std::env::temp_dir().join(format!("oxide-shown-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut world = LocalWorld::open(&dir, "Shown", "173", 2, &AtomicBool::new(false))?;
    world.entities.clear();
    let at = world.player.feet + DVec3::new(2., 0.5, 0.);
    world.entities.insert(900, Entity::loose_arrow(at, 1));
    // One that joins already burning.
    let mut burning = Entity::loose_arrow(at + DVec3::X, 2);
    burning.fire = 40;
    world.entities.insert(901, burning);
    let mut session = Session::singleplayer(world);
    session.show_entities();
    assert_eq!(session.entities.tracked.len(), 2);
    // It shows its fire from the first frame it is drawn.
    assert_eq!(session.entities.tracked[&901].byte(0) & 1, 1);
    assert_eq!(session.entities.tracked[&900].byte(0) & 1, 0);
    // A frame in which the world's entities weren't touched copies nothing over: a mark left
    // on the store's arrow is still there after.
    let mark = |session: &mut Session| session.entities.tracked.get_mut(&900).unwrap().pitch = 9.;
    let marked = |session: &Session| session.entities.tracked[&900].pitch == 9.;
    mark(&mut session);
    for _ in 0..3 {
        session.show_entities();
    }
    assert!(marked(&session));
    // Reading the world's entities is not touching them.
    let world = session.local.as_mut().unwrap();
    assert!(!world.entities[&900].dead && world.entities.len() == 2);
    session.show_entities();
    assert!(marked(&session));
    // An entity handed out to be changed, as each is when the world ticks, and they are all
    // shown anew.
    let world = session.local.as_mut().unwrap();
    world.entities.get_mut(&900).unwrap().fire = 20;
    session.show_entities();
    assert!(!marked(&session));
    assert_eq!(session.entities.tracked[&900].byte(0) & 1, 1);
    // So are they when the tick they are drawn from moves on, as it does while paused...
    mark(&mut session);
    session.next_tick += Duration::from_millis(50);
    session.show_entities();
    assert!(!marked(&session));
    // ...when one of them is missing from the store...
    mark(&mut session);
    session.entities.tracked.remove(&901);
    session.show_entities();
    assert!(!marked(&session));
    assert!(session.entities.tracked.contains_key(&901));
    // ...and when one joins or leaves the world.
    mark(&mut session);
    let world = session.local.as_mut().unwrap();
    world.entities.insert(902, Entity::loose_arrow(at, 3));
    session.show_entities();
    assert!(!marked(&session) && session.entities.tracked.len() == 3);
    mark(&mut session);
    let world = session.local.as_mut().unwrap();
    world.entities.remove(&902);
    world.gone.push((902, None));
    session.show_entities();
    assert!(!marked(&session) && session.entities.tracked.len() == 2);
    // What a guest picks up flies to them, with nothing for the player here to be proud of,
    // and what the player here does to them.
    for (id, picker) in [(903, 77), (904, crate::local_world::HOST)] {
        let world = session.local.as_mut().unwrap();
        let stack = crate::inventory::ItemStack {
            id: 334,
            count: 1,
            damage: 0,
        };
        let mut math = crate::biome::JavaRandom::new(4);
        let leather = Entity::item(at, stack, None, 10, &mut math, 4);
        world.entities.insert(id, leather);
        session.show_entities();
        let world = session.local.as_mut().unwrap();
        world.entities.remove(&id);
        world.gone.push((id, Some(picker)));
        session.show_entities();
        let flying = session.entities.pickups.last().unwrap();
        assert_eq!(flying.collector, picker);
        assert_eq!(
            session.collected_leather,
            picker == crate::local_world::HOST
        );
    }
    // A real frame with no tick due leaves them be as well.
    session.next_tick = Instant::now() + Duration::from_secs(60);
    session.poll()?;
    mark(&mut session);
    session.poll()?;
    assert!(marked(&session));
    drop(session);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn a_liquid_the_server_settles_is_not_meshed_again() -> Result<()> {
    use super::*;
    use crate::block;
    let (mut s, packets, _, _peer) = packet_session()?;
    for x in -1..=1 {
        for z in -1..=1 {
            s.terrain.chunks.insert((x, z), crate::chunk::Chunk::new());
        }
    }
    let pos = IVec3::new(8, 64, 8);
    s.terrain.set_remote_block(pos - IVec3::Y, block::STONE, 0);
    let flowing = (block::WATER_MOVING, 0);
    deliver(
        &mut s,
        &packets,
        Packet::Blocks(vec![(pos, flowing.0, flowing.1)]),
    )?;
    assert!(s.dirty.contains(&(0, 0)));
    s.dirty.clear();
    // BlockFlowing.func_30003_j, as the server tells of it, and the way back.
    for id in [block::WATER_STILL, block::WATER_MOVING] {
        deliver(&mut s, &packets, Packet::Blocks(vec![(pos, id, 0)]))?;
        assert_eq!(s.terrain.block_state(pos), (id, 0));
        assert!(s.dirty.is_empty(), "nothing shows of it");
    }
    // Its level does show.
    deliver(
        &mut s,
        &packets,
        Packet::Blocks(vec![(pos, block::WATER_MOVING, 1)]),
    )?;
    assert_ne!(s.dirty.sections(&(0, 0)), 0);
    Ok(())
}

/// What a guest does to the player here, or to a chest both look into, between two frames
/// reaches the session's own copy of the slots, and is not undone by it.
#[test]
fn a_guests_doings_reach_the_hosts_inventory() -> Result<()> {
    use super::*;
    use crate::inventory::{Inventory, ItemStack};
    use crate::local_world::HOST;
    use std::sync::atomic::AtomicBool;
    let dir = std::env::temp_dir().join(format!("oxide-host-slots-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut world = LocalWorld::open(&dir, "Slots", "173", 2, &AtomicBool::new(false))?;
    world.entities.clear();
    let ann = world.add_player("Ann", None);
    let mut session = Session::singleplayer(world);
    session.next_tick = Instant::now() + Duration::from_secs(60);
    let stack = |id, count| ItemStack {
        id,
        count,
        damage: 0,
    };
    let chest = session
        .with_world(|session, world| {
            // Ann is in the world, and there is a chest by the host.
            for _ in 0..200 {
                if !world.someone(ann).unwrap().waiting {
                    break;
                }
                world.stream(Duration::from_millis(50)).unwrap();
                world.tick().unwrap();
            }
            assert!(!world.someone(ann).unwrap().waiting);
            let p = world.player.feet.floor().as_ivec3() + IVec3::new(1, 0, 1);
            for (at, id) in [(p, crate::block::CHEST), (p + IVec3::Y, crate::block::AIR)] {
                let order = crate::content::WorldOrder::SetBlock {
                    at: at.to_array(),
                    block: (id, 0),
                };
                world.order(order, &mut session.inventory);
            }
            p
        })
        .unwrap();
    let hit = crate::targeting::BlockHit {
        pos: chest,
        face: 1,
        state: (crate::block::CHEST, 0),
        bounds: crate::geometry::BoundingBox::CUBE.offset(chest.as_dvec3()),
        distance: 1.,
    };
    // Both have the chest open; the host puts diamonds in it, and Ann takes them.
    session.inventory.slots[9] = Some(stack(264, 10));
    session.with_local(|world, inventory| world.place(hit, inventory));
    for slot in [27, 0] {
        assert!(session.inventory.click_now(slot, 0, false));
        session.send_inventory_clicks()?;
    }
    let mut hers = Inventory::default();
    session.with_local(|world, _| {
        world.as_player(ann, |w| {
            w.place(hit, &mut hers);
            w.click_window(&mut hers, |i| {
                i.click(0, 0, false);
                let w = i.window.as_ref().unwrap();
                i.transaction(w.id, w.pending.unwrap(), true);
            });
        })
    });
    assert_eq!(hers.cursor, Some(stack(264, 10)));
    // Before the next frame the host clicks where they were.
    assert!(session.inventory.click_now(0, 0, false));
    session.send_inventory_clicks()?;
    assert_eq!(session.inventory.cursor, None);
    session.close_window()?;
    // Ann kills the host: all that was carried is on the ground, and only there.
    session.inventory.slots[36] = Some(stack(264, 3));
    session.with_local(|world, _| {
        world.player.health = 1;
        world.as_player(ann, |w| w.attack_entity(HOST, &mut Inventory::default()))
    });
    let dropped = session.with_local(|world, _| {
        assert!(world.player.health <= 0);
        let diamonds = |e: &&crate::world_entities::Entity| matches!(&e.kind, crate::world_entities::Kind::Item { stack, .. } if stack.id == 264);
        world.entities.values().filter(diamonds).count()
    });
    assert_eq!(dropped, Some(1));
    session.poll()?;
    assert!(session.inventory.slots.iter().all(Option::is_none));
    drop(session);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

/// Alone in a world there is no screen to get up from: Escape opens the menu and the sleeper
/// sleeps on.
#[test]
fn nobody_is_woken_in_a_world_of_their_own() {
    let (world, _, dir) = crate::local_world::tests::sky_floor("own-bed", 4, 173).unwrap();
    let mut session = Session::singleplayer(world);
    session.with_world(|_, world| world.player.sleeping = true);
    session.wake().unwrap();
    let asleep = session.with_world(|_, world| world.player.sleeping);
    assert_eq!(asleep, Some(true));
    drop(session);
    let _ = std::fs::remove_dir_all(dir);
}

/// What loading a new world costs the game thread, frame by frame, as the client goes about
/// it but with nothing drawn: chunks joining the world, light, ticks, and handing out meshes.
/// `OXIDE_PROFILE_RADIUS` is the view, `OXIDE_PROFILE_RUNS` how many worlds are loaded, and
/// `OXIDE_PROFILE_REST_US` how long a frame leaves to drawing.
/// cargo test --release -p oxide-client profile_loading -- --ignored --nocapture
#[test]
#[ignore]
fn profile_loading() -> Result<()> {
    let number = |name, or| std::env::var(name).map_or(or, |v| v.parse().unwrap());
    let radius = number("OXIDE_PROFILE_RADIUS", 32);
    let rest = Duration::from_micros(number("OXIDE_PROFILE_REST_US", 700) as u64);
    for run in 0..number("OXIDE_PROFILE_RUNS", 1) {
        let dir = std::env::temp_dir().join(format!("oxide-loading-{}-{run}", std::process::id()));
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let world = LocalWorld::open_seeded(&dir, "Loading", "173", 0, &cancel, 173)?;
        let mut session = Session::singleplayer(world);
        session.set_view(radius, radius + 2);
        let mut stream = crate::chunk_stream::ChunkStream::configured(0)?;
        let center = session.terrain.chunks.keys().next().copied().unwrap();
        let mut parts: [Vec<f64>; 5] = Default::default();
        let (mut meshed, start) = (0, Instant::now());
        loop {
            let frame = Instant::now();
            session.run_local()?;
            let meshing = Instant::now();
            crate::chunk_stream::note_changes(&mut stream, &mut session, |_, _| {});
            meshed += stream.upload_ready_within(Duration::from_micros(120), 192, |_, mesh| {
                drop(mesh);
            })?;
            stream.dispatch(&session.terrain, center)?;
            let ms = |t: Duration| t.as_secs_f64() * 1000.;
            let timing = session.local_timing;
            for (part, took) in parts.iter_mut().zip([
                ms(frame.elapsed()),
                timing.stream_ms,
                timing.light_ms,
                timing.tick_ms,
                ms(meshing.elapsed()),
            ]) {
                part.push(took);
            }
            if session.loaded() && stream.stats().pending <= 8 {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(120));
            std::thread::sleep(rest);
        }
        println!(
            "run {run}: view {radius}, {} chunks, {meshed} meshes, {:.2} s, {} frames",
            session.terrain.chunks.len(),
            start.elapsed().as_secs_f64(),
            parts[0].len()
        );
        let names = ["all", "stream", "light", "tick", "meshes"];
        for (name, mut part) in names.into_iter().zip(parts) {
            part.sort_unstable_by(f64::total_cmp);
            let at = |q: usize| part[(part.len() - 1) * q / 1000];
            let over = |ms: f64| part.iter().filter(|&&v| v > ms).count();
            println!(
                "  {name:<7} p50 {:.3} p99 {:.3} p99.9 {:.3} max {:.3} ms, over 1.5: {}, over 4: {}",
                at(500),
                at(990),
                at(999),
                at(1000),
                over(1.5),
                over(4.)
            );
        }
        drop(session);
        std::fs::remove_dir_all(dir)?;
    }
    Ok(())
}
