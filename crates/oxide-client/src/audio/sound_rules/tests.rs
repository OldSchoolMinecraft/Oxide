#[test]
fn ignition_plays_at_block_center() {
    use super::*;
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    let pos = IVec3::new(8, 64, 8);
    let mut random = JavaRandom::new(173);
    let sound = fire_ignite(&terrain, pos, &mut random).unwrap();
    assert_eq!(sound.name, "fire.ignite");
    assert_eq!(sound.volume, 1.);
    assert!((0.8..1.2).contains(&sound.pitch));
    assert_eq!(sound.position, DVec3::new(8.5, 64.5, 8.5));
    for block in [
        crate::block::STONE,
        crate::block::FIRE,
        crate::block::WATER_STILL,
    ] {
        terrain.set_remote_block(pos, block, 0);
        assert_eq!(fire_ignite(&terrain, pos, &mut random), None);
    }
}

#[test]
fn splash_scales_with_entry_velocity() {
    use super::*;
    let mut random = JavaRandom::new(173);
    for (velocity, volume) in [
        (DVec3::Y * 2., 0.4),
        (DVec3::Y * 100., 1.),
        (DVec3::ZERO, 0.),
    ] {
        let sound = water_entry(
            crate::visual_effects::WaterEntry {
                position: DVec3::ZERO,
                velocity,
                width: 0.6,
            },
            &mut random,
        );
        assert_eq!(sound.name, "random.splash");
        assert!((sound.volume - volume).abs() < 1e-6);
        assert!((0.6..=1.4).contains(&sound.pitch));
    }
}
#[test]
fn door_and_hurt_sounds_match_java() {
    use crate::{entities::Kind, terrain::Terrain};
    let data: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../data/vanilla-lava-furnace.json"
    ))
    .unwrap();
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    let pos = IVec3::new(8, 10, 8);
    let mut random = JavaRandom::new(173);
    for sample in data["activation"].as_array().unwrap() {
        let id = sample["id"].as_u64().unwrap() as u8;
        let meta = sample["meta"].as_u64().unwrap() as u8;
        terrain.set_remote_block(pos, id, meta);
        terrain.set_remote_block(pos - IVec3::Y, id, meta & 7);
        let sound = activate(&terrain, pos, &mut random);
        let events = sample["effects"].as_array().unwrap();
        assert_eq!(sound.is_some(), !events.is_empty(), "{sample}");
        if let Some(sound) = sound {
            assert!(matches!(
                sound.name.as_str(),
                "random.door_open" | "random.door_close"
            ));
            assert_eq!(sound.volume, 1.);
            assert!((0.9..1.).contains(&sound.pitch));
            let event = &events[0];
            assert_eq!(
                sound.position,
                DVec3::new(
                    event[1].as_f64().unwrap() + 0.5,
                    event[2].as_f64().unwrap() + 0.5,
                    event[3].as_f64().unwrap() + 0.5
                )
            );
        }
    }
    for sample in data["hurt"].as_array().unwrap() {
        let sound = entity(
            &Kind::Player("Local".into()),
            sample["status"].as_u64().unwrap() as u8,
            DVec3::ZERO,
            &mut JavaRandom::new(173),
        )
        .unwrap();
        assert_eq!(sound.name, sample["sounds"][0][0].as_str().unwrap());
        assert_eq!(
            sound.volume,
            sample["sounds"][0][1].as_f64().unwrap() as f32
        );
        assert_eq!(sound.pitch, sample["sounds"][0][2].as_f64().unwrap() as f32);
    }
}
use super::*;
#[test]
fn block_mappings_match_java() {
    let reference: serde_json::Value =
        serde_json::from_str(include_str!("../../../../../data/beta-reference.json")).unwrap();
    for b in reference["blocks"].as_array().unwrap() {
        let id = b["id"].as_u64().unwrap() as u8;
        let step = block(id, BlockEvent::Step, DVec3::ZERO).unwrap();
        assert_eq!(step.name, b["sound"].as_str().unwrap(), "block {id}");
        assert_eq!(step.pitch, b["sound_pitch"].as_f64().unwrap() as f32);
        assert_eq!(
            step.volume,
            b["sound_volume"].as_f64().unwrap() as f32 * 0.15
        );
    }
    assert_eq!(
        block(20, BlockEvent::Break, DVec3::ZERO).unwrap().name,
        "random.glass"
    );
    assert_eq!(
        block(12, BlockEvent::Break, DVec3::ZERO).unwrap().name,
        "step.gravel"
    );
    assert_eq!(
        block(1, BlockEvent::Break, DVec3::ZERO).unwrap().name,
        "step.stone"
    );
    assert_eq!(block(42, BlockEvent::Hit, DVec3::ZERO).unwrap().pitch, 0.75);
}
#[test]
fn effect_pitch_and_loud_distance() {
    let mut random = JavaRandom::new(173);
    assert_eq!(effect(1001, IVec3::ZERO, &mut random).unwrap().pitch, 1.2);
    assert_eq!(
        effect(1002, IVec3::ZERO, &mut random).unwrap().name,
        "random.bow"
    );
    assert_eq!(note(4, 0, DVec3::ZERO).unwrap().pitch, 0.5);
    assert_eq!(note(4, 24, DVec3::ZERO).unwrap().pitch, 2.);
    assert!(note(0, 25, DVec3::ZERO).is_none());
    assert_eq!(gain(3., 24.), 0.5);
    assert_eq!(gain(0.3, 0.), 0.3);
    assert!(placement(324, 64, DVec3::ZERO).is_none());
    assert!(placement(323, 63, DVec3::ZERO).is_none());
    assert_eq!(placement(20, 20, DVec3::ZERO).unwrap().name, "step.stone");
    assert!(projectile(261, false, DVec3::ZERO, &mut random).is_none());
    assert_eq!(
        projectile(261, true, DVec3::ZERO, &mut random)
            .unwrap()
            .volume,
        1.
    );
}

/// Against the categories in release 1.8.9's sounds.json, by its names for Beta's sounds.
#[test]
fn categories_are_release_1_8s() {
    use Category::*;
    for (name, category) in [
        ("ambient.cave.cave", Ambient),
        ("ambient.weather.rain", Weather),
        ("ambient.weather.thunder", Weather),
        ("note.harp", Records),
        ("records.cat", Records),
        ("step.stone", Neutral),
        ("dig.stone", Blocks),
        ("fire.ignite", Blocks),
        ("liquid.water", Blocks),
        ("tile.piston.in", Blocks),
        ("portal.portal", Blocks),
        ("portal.trigger", Blocks),
        ("portal.travel", Players),
        ("random.click", Blocks),
        ("random.door_open", Blocks),
        ("random.explode", Blocks),
        ("random.glass", Blocks),
        ("random.pop", Players),
        ("random.splash", Players),
        ("random.hurt", Players),
        ("random.bow", Neutral),
        ("mob.pigdeath", Neutral),
        ("mob.wolf.bark", Neutral),
        ("mob.zombiepig.zpig", Hostile),
        ("mob.ghast.moan", Hostile),
        ("mob.creeper", Hostile),
        ("nothing", Master),
    ] {
        assert_eq!(Category::of(name), category, "{name}");
    }
    let at = DVec3::ZERO;
    let of = |event| block(1, event, at).unwrap().category;
    assert_eq!(of(BlockEvent::Place), Blocks);
    assert_eq!(of(BlockEvent::Break), Blocks);
    assert_eq!(of(BlockEvent::Hit), Neutral);
    assert_eq!(of(BlockEvent::Step), Neutral);
    let mut random = JavaRandom::new(1);
    let mut hurt = |kind| entity(&kind, 2, at, &mut random).unwrap().category;
    assert_eq!(hurt(crate::entities::Kind::Mob(53)), Hostile);
    assert_eq!(hurt(crate::entities::Kind::Mob(90)), Neutral);
    assert_eq!(creeper_fuse(at).category, Hostile);
}
