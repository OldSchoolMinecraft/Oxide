use super::*;

/// The pets' own sounds (`pet::sounds`) are a later Minecraft's recordings: each of those in
/// `OXIDE_TEST_PETS`' `sounds` is read as Beta's are, into sound of some length. And a sound
/// is found by the name the game plays it by.
#[test]
#[ignore = "needs the pets' sounds: OXIDE_TEST_PETS names a pets folder with them in its sounds"]
fn pet_sounds_are_read_as_betas_are() {
    use crate::pet::sounds;
    let root = std::path::PathBuf::from(std::env::var("OXIDE_TEST_PETS").expect("OXIDE_TEST_PETS"))
        .join(sounds::FOLDER);
    let mut read = 0;
    for name in [
        sounds::CAT_PURR,
        sounds::ENDERMAN_IDLE,
        sounds::HAPPY_GHAST,
        sounds::GHASTLING,
    ] {
        let place = name.strip_prefix(sounds::PREFIX).unwrap();
        let clips = crate::audio_assets::clips(std::slice::from_ref(&root), place);
        assert!(
            !clips.is_empty(),
            "{name} has no files under {}",
            root.display()
        );
        for (index, bytes) in clips.into_iter().enumerate() {
            let source = decode_clip(bytes).unwrap_or_else(|| panic!("{name} {index} is not read"));
            let (channels, rate) = (source.channels(), source.sample_rate());
            let samples: Vec<f32> = source.collect();
            let seconds = samples.len() as f32 / f32::from(channels) / rate as f32;
            assert!(
                (0.1..30.).contains(&seconds) && samples.iter().any(|sample| sample.abs() > 0.01),
                "{name} {index}: {seconds} s"
            );
            read += 1;
        }
    }
    println!("{read} sounds read");
    assert_eq!(read, sounds::files().count());
}

#[test]
#[ignore = "requires local Java PCM oracle and user-owned Ogg resources"]
fn compare_java_ogg_pcm() {
    let root = std::path::PathBuf::from(std::env::var("OXIDE_OGG_ROOT").expect("OXIDE_OGG_ROOT"));
    let oracle = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.local/audio-investigation");
    let mut differences = 0;
    let mut clips = 0;
    let mut sample_count = 0;
    for line in std::fs::read_to_string(oracle.join("java-clips.tsv"))
        .unwrap()
        .lines()
    {
        let fields: Vec<_> = line.split('\t').collect();
        if fields.len() != 4 {
            continue;
        }
        let source = decode_clip(std::fs::read(root.join(fields[0])).unwrap()).unwrap();
        let samples: Vec<_> = source.collect();
        let expected: usize = fields[3].parse().unwrap();
        if samples.len() != expected {
            differences += 1;
            println!("{} Java={} Rust={}", fields[0], expected, samples.len());
        }
        let pcm =
            std::fs::read(oracle.join("java-pcm").join(format!("{}.pcm", fields[0]))).unwrap();
        let expected_pcm = pcm
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&b| i16::from_le_bytes(b));
        for (i, (sample, expected)) in samples.iter().zip(expected_pcm).enumerate() {
            let actual = (sample * 32768.) as i32;
            assert!(
                (actual - i32::from(expected)).abs() <= 1,
                "{} PCM sample {i}: {actual} vs {expected}",
                fields[0]
            );
        }
        clips += 1;
        sample_count += samples.len();
    }
    assert!(clips > 0, "Java oracle exported no clips");
    assert_eq!(differences, 0, "decoded lengths must match JOrbis");
    println!(
        "Verified {clips} clips, {sample_count} PCM samples against JOrbis (maximum error: one 16-bit unit)"
    );
}

#[test]
fn fishing_line_reaches_hand() {
    let mut m = Mesh::default();
    let eyes = DVec3::new(0., 65.62, 0.);
    fishing_line(&mut m, eyes, 0., 0., 0., 0., false, DVec3::new(0., 63., 5.));
    assert_eq!(m.vertices.len(), 16 * 4);
    let first = Vec3::from_array(m.vertices[0].position);
    let last = Vec3::from_array(m.vertices[63].position);
    assert!(first.distance(Vec3::new(0., 63.25, 5.)) < 1e-5);
    let hand = Vec3::new(-0.5, 65.65, 0.8);
    assert!(last.distance(hand) < 1e-4, "{last}");
    assert!(m.vertices.iter().all(|v| v.mode == 10. && v.uv[1] == 1.));
}

#[test]
fn outline_edges_follow_box() {
    let mut m = Mesh::default();
    let b = BoundingBox {
        min: DVec3::new(1., 2., 3.),
        max: DVec3::new(2., 2.5, 4.),
    };
    outline(&mut m, b);
    assert_eq!((m.vertices.len(), m.indices.len()), (48, 144));
    let corner = |p: Vec3| (0..3).all(|i| p[i] == b.min[i] as f32 || p[i] == b.max[i] as f32);
    for edge in m.vertices.chunks(4) {
        let [s0, s1, e0, e1] = [0, 1, 2, 3].map(|i| Vec3::from_array(edge[i].position));
        assert!(s0 == s1 && e0 == e1 && corner(s0) && corner(e0));
        assert_eq!(s0 + Vec3::from_array(edge[0].tint), e0);
        assert_eq!(e0 + Vec3::from_array(edge[2].tint), s0);
        assert_eq!(
            edge.iter().map(|v| v.uv[0]).collect::<Vec<_>>(),
            [-1., 1., -1., 1.]
        );
    }
}

#[test]
fn cracks_follow_connected_models() {
    use glam::IVec3;
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    let pos = IVec3::new(8, 1, 8);
    for (id, meta) in [(54, 0), (85, 0), (69, 1), (69, 9), (44, 0)] {
        terrain.set_remote_block(pos, id, meta);
        terrain.set_remote_block(pos + IVec3::X, 85, 0);
        let hit = BlockHit {
            pos,
            face: 1,
            state: (id, meta),
            bounds: crate::shapes::selection(pos, id, meta).unwrap(),
            distance: 2.,
        };
        let first = breaking_mesh(&terrain, hit, 0);
        assert!(!first.indices.is_empty(), "block {id}:{meta}");
        for stage in 0..10 {
            let mesh = breaking_mesh(&terrain, hit, stage);
            assert_eq!(mesh.indices, first.indices);
            for (v, initial) in mesh.vertices.iter().zip(&first.vertices) {
                assert_eq!(v.position, initial.position);
                assert_eq!(v.uv, initial.uv);
                assert_eq!(v.tile, 240 + u32::from(stage));
                assert_eq!(v.mode, 9.);
                assert!(v.uv.iter().all(|u| u.is_finite() && (0. ..=1.).contains(u)));
            }
        }
        if matches!(id, 85 | 69) {
            assert!(first.vertices.len() > 24, "block {id} must use its model");
        }
    }
}

/// BlockSign.getRenderType is -1, so RenderGlobal.drawBlockBreaking draws nothing on one.
#[test]
fn signs_show_no_cracks() {
    use glam::IVec3;
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    let pos = IVec3::new(8, 1, 8);
    for (id, meta) in [(63, 3), (68, 4)] {
        terrain.set_remote_block(pos, id, meta);
        let hit = BlockHit {
            pos,
            face: 1,
            state: (id, meta),
            bounds: crate::shapes::selection(pos, id, meta).unwrap(),
            distance: 2.,
        };
        for stage in 0..10 {
            assert!(breaking_mesh(&terrain, hit, stage).indices.is_empty());
        }
    }
}

#[test]
fn pickup_pitch_matches_resampling() {
    use rodio::{buffer::SamplesBuffer, source::UniformSourceIterator};
    // At 44.1 kHz a short pop can end before a lazily applied pitch is
    // reflected in the mixer's cached format. Compare actual sink output.
    for pitch in [0.6_f32, 1.35, 2., 3.4] {
        let samples: Vec<_> = (0..4410).map(|i| (i as f32 * 0.13).sin() * 0.5).collect();
        let source = || {
            crate::spatial_audio::Stereo::new(
                SamplesBuffer::new(1, 44100, samples.clone()).speed(pitch.clamp(0.5, 2.)),
                crate::spatial_audio::gains(),
            )
        };
        let expected: Vec<_> = UniformSourceIterator::new(source(), 2, 48000)
            .take(2000)
            .collect();
        let (mixer, output) = rodio::mixer::mixer(2, 48000);
        let _sink = start_sound(&mixer, source(), 1., (2, 48000));
        let actual: Vec<_> = output.take(expected.len()).collect();
        assert_eq!(actual.len(), expected.len());
        for (i, (a, b)) in actual.iter().zip(&expected).enumerate() {
            assert!(
                (a - b).abs() < 1e-6,
                "pitch {pitch}, sample {i}: {a} != {b}"
            );
        }
    }
}

#[test]
#[ignore = "requires user-owned legacy audio and a working output device"]
fn local_audio_decodes_and_plays() {
    let installation = crate::assets::configured_path(None);
    let mut effects = Effects::new(None, installation.as_deref(), true);
    assert!(effects.audio.is_some(), "No working audio output device");
    let clips = crate::audio_assets::clips(&effects.roots, "step.stone");
    assert!(!clips.is_empty(), "Install legacy step/stone audio first");
    for clip in clips {
        let source = decode_clip(clip).unwrap();
        assert!(source.take(128).any(|sample| sample != 0.));
    }
    assert!(!effects.music.is_empty(), "Install legacy music first");
    let file = std::fs::File::open(&effects.music[0]).unwrap();
    let source = crate::legacy_vorbis::Vorbis::new(file).unwrap();
    assert!(source.take(44100).any(|sample| sample != 0.));
    effects.ui_click();
    assert_eq!(effects.sinks.len(), 1);
    assert_eq!(effects.sinks[0].sink.volume(), 0.25);
    effects.sound("step.stone", 1., 1., DVec3::ZERO, DVec3::ZERO);
    effects.next_music = std::time::Instant::now();
    effects.update_music(false);
    let sink = effects.music_sink.as_ref().expect("Music did not start");
    for _ in 0..50 {
        if !sink.get_pos().is_zero() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(!sink.empty());
    assert!(
        !sink.get_pos().is_zero(),
        "Output device did not consume music samples"
    );
    effects.update_music(true);
    assert!(effects.music_sink.as_ref().unwrap().is_paused());
    effects.set_volumes([0; 9]);
    assert_eq!(effects.music_sink.as_ref().unwrap().volume(), 0.);
}

#[test]
#[ignore = "requires a user-owned complete Beta legacy resource installation"]
fn sound_catalog_decodes() {
    let installation = crate::assets::configured_path(None);
    let roots = crate::audio_assets::discover(None, installation.as_deref());
    let data: serde_json::Value =
        serde_json::from_str(include_str!("../../../../../data/beta-sounds.json")).unwrap();
    let mut names = std::collections::BTreeSet::new();
    for b in data["blocks"].as_array().unwrap() {
        names.insert(b["step"].as_str().unwrap());
        names.insert(b["break"].as_str().unwrap());
    }
    for e in data["entities"].as_array().unwrap() {
        for key in ["living", "hurt", "death"] {
            if let Some(name) = e[key].as_str() {
                names.insert(name);
            }
        }
    }
    names.extend([
        "random.click",
        "random.bow",
        "random.door_open",
        "random.door_close",
        "random.fizz",
        "random.explode",
        "random.pop",
        "random.splash",
        "random.fuse",
        "fire.fire",
        "fire.ignite",
        "liquid.water",
        "portal.portal",
        "note.harp",
        "note.bd",
        "note.snare",
        "note.hat",
        "note.bassattack",
        "tile.piston.in",
        "tile.piston.out",
        "mob.wolf.bark",
        "mob.wolf.growl",
        "mob.wolf.whine",
    ]);
    let mut count = 0;
    for name in &names {
        let clips = crate::audio_assets::clips(&roots, name);
        assert!(!clips.is_empty(), "Missing Java sound {name}");
        for clip in clips {
            let source = decode_clip(clip).unwrap_or_else(|| panic!("{name}: decode failed"));
            assert!(
                source.take(44100).any(|sample| sample != 0.),
                "Silent clip: {name}"
            );
            count += 1;
        }
    }
    println!(
        "Decoded {count} local clips for {} Java sound names",
        names.len()
    );
}

/// Raytraced audio off is the game's own path; on, a sound with nothing in its way comes
/// out of the mixer as it does off, sample for sample.
#[test]
fn raytraced_audio_leaves_an_open_sound_as_it_is() {
    use rodio::buffer::SamplesBuffer;
    for pitch in [0.6_f32, 1., 1.35] {
        let samples: Vec<_> = (0..4410).map(|i| (i as f32 * 0.13).sin() * 0.5).collect();
        let source = || {
            let gains = crate::spatial_audio::gains();
            crate::spatial_audio::update(&gains, DVec3::new(3., 0., 1.), DVec3::ZERO, 20.);
            crate::spatial_audio::Stereo::new(
                SamplesBuffer::new(1, 44100, samples.clone()).speed(pitch),
                gains,
            )
        };
        let (mixer, output) = rodio::mixer::mixer(2, 48000);
        let _sink = start_sound(&mixer, source(), 1., (2, 48000));
        let plain: Vec<_> = output.take(8000).collect();
        let controls = crate::acoustic_filter::controls();
        controls.clear();
        let (mixer, output) = rodio::mixer::mixer(2, 48000);
        let _sink = start_sound(
            &mixer,
            crate::acoustic_filter::Filtered::new(source(), controls, 1.),
            1.,
            (2, 48000),
        );
        let traced: Vec<_> = output.take(8000).collect();
        assert_eq!(traced.len(), plain.len());
        assert!(plain.iter().any(|sample| *sample != 0.));
        for (i, (a, b)) in traced.iter().zip(&plain).enumerate() {
            assert!(
                (a - b).abs() < 1e-5,
                "pitch {pitch}, sample {i}: {a} != {b}"
            );
        }
    }
}

/// A sound that is playing, as `play_at` has it, without a device to play it on.
#[cfg(test)]
fn playing(position: DVec3, traced: bool) -> ActiveSound {
    ActiveSound {
        sink: Sink::new().0,
        category: Category::Blocks,
        volume: 1.,
        spatial: Some((position, 1., crate::spatial_audio::gains())),
        traced: traced.then(Traced::new),
    }
}

#[test]
fn raytraced_audio_traces_the_sounds_that_play() {
    use glam::IVec3;
    let mut terrain = Terrain::empty();
    for x in -2..2 {
        for z in -2..2 {
            terrain.chunks.insert((x, z), crate::chunk::Chunk::new());
        }
    }
    // The listener and one sound on this side of a stone wall, another sound behind it.
    for y in 60..80 {
        for z in -30..30 {
            terrain.set_remote_block(IVec3::new(5, y, z), 1, 0);
        }
    }
    let entities = crate::entities::Entities::default();
    let listener = DVec3::new(0.5, 65.5, 0.5);
    let (near, behind) = (DVec3::new(3.5, 65.5, 0.5), DVec3::new(10.5, 65.5, 0.5));
    // What a steady half comes out as: half if untouched, nothing while it waits.
    let read = |traced: &Traced| {
        let mut filtered = crate::acoustic_filter::Filtered::new(
            rodio::buffer::SamplesBuffer::new(2, 44100, vec![0.5; 4000]),
            traced.controls.clone(),
            1.,
        );
        // Once its low-pass has settled on the steady level.
        filtered.nth(3999).unwrap()
    };
    let mut effects = Effects::new(None, None, false);
    effects.sinks.push(playing(near, true));
    effects.sinks.push(playing(behind, true));
    effects.sinks.push(playing(behind, false));
    // Off, nothing is traced, and a sound that waits for it waits (the filter's patience).
    effects.listener(listener, 0.);
    effects.world(Some((&terrain, &entities)), listener, false, (0., true));
    assert!(
        effects
            .sinks
            .iter()
            .all(|a| a.traced.as_ref().is_none_or(|t| t.from.is_none()))
    );
    assert_eq!(read(effects.sinks[0].traced.as_ref().unwrap()), 0.);
    // On, the first call traces every sound: the one in view is as it was, the one behind
    // the wall is quieter; the one that was started untraced stays so.
    effects.set_raytraced(true);
    effects.world(Some((&terrain, &entities)), listener, false, (0., true));
    let [clear, muffled, plain] = &effects.sinks[..] else {
        panic!()
    };
    assert_eq!(clear.traced.as_ref().unwrap().from, Some(near));
    // But for what little the wall throws back at the listener.
    assert!((read(clear.traced.as_ref().unwrap()) - 0.5).abs() < 0.01);
    assert!(muffled.traced.as_ref().unwrap().from.is_some());
    let heard = read(muffled.traced.as_ref().unwrap());
    assert!(heard > 0.1 && heard < 0.4, "{heard}");
    assert!(plain.traced.is_none());
    // With the wall gone the sound behind it clears once the listener has moved.
    for y in 60..80 {
        for z in -30..30 {
            terrain.set_remote_block(IVec3::new(5, y, z), 0, 0);
        }
    }
    effects.world(Some((&terrain, &entities)), listener, false, (0., true));
    assert_eq!(read(effects.sinks[1].traced.as_ref().unwrap()), heard);
    let moved = listener + DVec3::Z;
    effects.listener(moved, 0.);
    effects.world(Some((&terrain, &entities)), moved, false, (0., true));
    assert!((read(effects.sinks[1].traced.as_ref().unwrap()) - 0.5).abs() < 0.01);
    // Turned off, or with no world to trace through, every sound is as it is.
    for y in 60..80 {
        for z in -30..30 {
            terrain.set_remote_block(IVec3::new(5, y, z), 1, 0);
        }
    }
    let back = moved + DVec3::Z;
    effects.world(Some((&terrain, &entities)), back, false, (0., true));
    assert!(read(effects.sinks[1].traced.as_ref().unwrap()) < 0.4);
    effects.set_raytraced(false);
    assert_eq!(read(effects.sinks[1].traced.as_ref().unwrap()), 0.5);
    effects.set_raytraced(true);
    effects.world(Some((&terrain, &entities)), back, false, (0., true));
    assert!(read(effects.sinks[1].traced.as_ref().unwrap()) < 0.4);
    effects.world(None, back, false, (0., true));
    assert_eq!(read(effects.sinks[1].traced.as_ref().unwrap()), 0.5);
}

/// A mod's rain does as the mod says while raytraced audio is off. On, it is not slowed down
/// for a roof, and is as loud as the rain in sight and not as the mod has it.
#[test]
fn a_mods_rain_is_its_own_until_it_is_traced() {
    let mut effects = Effects::new(None, None, false);
    for (id, rain) in [(1, true), (2, false)] {
        effects.loops.insert(
            id,
            ModLoop {
                sink: Sink::new().0,
                volume: 0.,
                pitch: 1.,
                full: 0.5,
                rain: rain.then(crate::acoustic_filter::controls),
            },
        );
    }
    let is = |effects: &Effects, id: u32, volume: f32, speed: f32| {
        let sink = &effects.loops[&id].sink;
        assert_eq!((sink.volume(), sink.speed()), (volume, speed), "{id}");
        assert_eq!(sink.is_paused(), volume == 0.);
    };
    let here = DVec3::new(0.5, 70., 0.5);
    let dry = |_: i32, _: i32| false;
    for id in [1, 2] {
        effects.loop_set(id, 0.4, 0.25);
        is(&effects, id, 0.4, 0.25);
    }
    effects.look_for_rain(here, 40., Some(dry));
    is(&effects, 1, 0.4, 0.25);
    // Traced, only the rain changes.
    effects.set_raytraced(true);
    is(&effects, 1, 0.4, 1.);
    is(&effects, 2, 0.4, 0.25);
    // With none in sight there is none to hear.
    effects.look_for_rain(here, 40., Some(dry));
    is(&effects, 1, 0., 1.);
    // Some way off there is, though the mod, which looks six blocks about, has it silent.
    effects.loop_set(1, 0., 1.);
    effects.last_world_audio = web_time::Instant::now() - std::time::Duration::from_millis(50);
    for _ in 0..60 {
        effects.look_for_rain(here, 40., Some(|x: i32, _: i32| x > 25));
    }
    is(&effects, 1, 0.5, 1.);
    let heard = effects.rain_about.as_ref().unwrap().heard();
    assert!(heard[0] > 0. && heard[0] < 0.3, "{heard:?}");
    // And off again it is the mod's.
    effects.loop_set(1, 0.4, 0.25);
    effects.set_raytraced(false);
    is(&effects, 1, 0.4, 0.25);
}

#[test]
fn each_category_has_its_volume_under_the_master() {
    let mut effects = Effects::new(None, None, false);
    for category in [Category::Blocks, Category::Weather, Category::Master] {
        effects.sinks.push(ActiveSound {
            category,
            ..playing(DVec3::ZERO, false)
        });
    }
    let mut volumes = [100; 9];
    volumes[Category::Master as usize] = 50;
    volumes[Category::Weather as usize] = 20;
    effects.set_volumes(volumes);
    let heard = |effects: &Effects| -> Vec<f32> {
        (effects.sinks.iter())
            .map(|active| (active.sink.volume() * 100.).round())
            .collect()
    };
    assert_eq!(heard(&effects), [50., 10., 50.]);
    effects.listener(DVec3::ZERO, 0.);
    assert_eq!(heard(&effects), [50., 10., 50.]);
    assert_eq!(effects.music_volume(), 0.5);
}

/// The game's music rings in a cave, not in the open, is dull under water, and is left as it
/// is with raytraced audio off, also when that changes while it plays.
#[test]
fn music_sounds_as_the_place_has_it() {
    use glam::IVec3;
    const RATE: u32 = 48_000;
    let place = |fill: u8, hollow: Option<u8>| {
        let mut terrain = Terrain::empty();
        for x in -4..4 {
            for z in -4..4 {
                terrain.chunks.insert((x, z), crate::chunk::Chunk::new());
            }
        }
        for x in -30_i32..30 {
            for z in -30_i32..30 {
                for y in 50..90 {
                    let inside = x.abs() < 10 && z.abs() < 10 && (60..72).contains(&y);
                    let id = match hollow {
                        Some(hollow) if inside => hollow,
                        None if y >= 64 => 0,
                        _ => fill,
                    };
                    terrain.set_remote_block(IVec3::new(x, y, z), id, 0);
                }
            }
        }
        terrain
    };
    let listener = DVec3::new(0.5, 65.6, 0.5);
    // Short bursts of a high and a low note: how loud they are, and the silences after them.
    let samples: Vec<f32> = (0..RATE * 3)
        .flat_map(|i| {
            let t = i as f32 / RATE as f32;
            let on = if t % 0.5 < 0.1 { 0.2 } else { 0. };
            [((t * 4000. * 6.283).sin() + (t * 200. * 6.283).sin()) * on; 2]
        })
        .collect();
    let strong = crate::settings::Settings::default().audio_tuning();
    let heard_at = |tuning, terrain: &Terrain, on: bool, off_again: bool| {
        let mut effects = Effects::new(None, None, false);
        effects.set_tuning(tuning);
        effects.set_raytraced(on);
        let (mixer, output) = rodio::mixer::mixer(2, RATE);
        let hall = hall(&mut effects.hall, &mixer, RATE, &effects.tuning);
        let source = rodio::buffer::SamplesBuffer::new(2, RATE, samples.clone());
        let room = (&effects.music_controls, &effects.music_echoes);
        effects.music_sink = Some(start_music(&mixer, source, 1., RATE, room, hall));
        if on {
            effects.trace(terrain, listener, 0.016);
        }
        if off_again {
            effects.set_raytraced(false);
        }
        // The third second, all settled by then.
        let out: Vec<f32> = output.take(RATE as usize * 5).collect();
        let part = |from: f32, to: f32| {
            let [from, to] = [from, to].map(|at| (at * RATE as f32) as usize * 2);
            (out[from..to].iter().map(|s| s * s).sum::<f32>() / (to - from) as f32).sqrt()
        };
        (part(2.02, 2.1), part(2.15, 2.4))
    };
    let heard = |terrain: &Terrain, on, off| heard_at(Default::default(), terrain, on, off);
    let (cave, field, pool) = (place(1, Some(0)), place(2, None), place(1, Some(9)));
    let (plain, silence) = heard(&cave, false, false);
    assert!(
        (plain - 0.2).abs() < 0.01 && silence < 1e-6,
        "{plain} {silence}"
    );
    let (_, stopped) = heard(&cave, true, true);
    assert!(stopped < 1e-6, "{stopped}");
    let (_, rings) = heard(&cave, true, false);
    let (open, still) = heard(&field, true, false);
    let (under, _) = heard(&pool, true, false);
    let db = |level: f32| 20. * (level / plain).log10();
    println!(
        "cave {:.1} dB, field {:.1} dB, under water {:.1} dB",
        db(rings),
        db(still),
        db(under)
    );
    assert!((-34. ..-12.).contains(&db(rings)), "{}", db(rings));
    assert!(db(still) < -50., "{}", db(still));
    assert!((open / plain - 1.).abs() < 0.1);
    assert!(under < plain * 0.75);
    // As the settings start out: plainly ringing, and under water still to be heard.
    let (_, rings) = heard_at(strong, &cave, true, false);
    let (under, _) = heard_at(strong, &pool, true, false);
    println!(
        "strong: cave {:.1} dB, under water {:.1} dB",
        db(rings),
        db(under)
    );
    assert!((-22. ..-8.).contains(&db(rings)), "{}", db(rings));
    assert!((-14. ..-4.).contains(&db(under)), "{}", db(under));
}

/// With nothing in its way a traced sound comes out of every kind of device as it does
/// untraced: from the same speakers, and without a break in it.
#[test]
fn traced_sounds_keep_to_their_speakers_on_every_device() {
    const RATE: u32 = 48_000;
    let samples: Vec<f32> = (0..9600)
        .flat_map(|i| {
            let t = i as f32 / RATE as f32 * std::f32::consts::TAU;
            [(t * 300.).sin() * 0.5, (t * 170.).sin() * 0.2]
        })
        .collect();
    for channels in [1_u16, 2, 4, 6, 8] {
        let source = || rodio::buffer::SamplesBuffer::new(2, RATE, samples.clone());
        let take = usize::from(channels) * 9000;
        let (mixer, output) = rodio::mixer::mixer(channels, RATE);
        let _sink = start_sound(&mixer, source(), 1., (channels, RATE));
        let plain: Vec<_> = output.take(take).collect();
        let (mixer, output) = rodio::mixer::mixer(channels, RATE);
        let traced = Traced::new();
        traced.controls.clear();
        let hall = hall(&mut None, &mixer, RATE, &Default::default());
        let _sink = start_traced(&mixer, source(), 1., (channels, RATE), &traced, hall);
        let heard: Vec<_> = output.take(take).collect();
        assert_eq!(heard.len(), plain.len());
        for (i, (a, b)) in heard.iter().zip(&plain).enumerate() {
            let (frame, speaker) = (i / usize::from(channels), i % usize::from(channels));
            assert!(
                (a - b).abs() < 1e-5,
                "{channels} channels, frame {frame}, speaker {speaker}: {a}, not {b}"
            );
        }
    }
}

/// How loud the game's own sounds get all together, at full volume in a cave: printed, with
/// and without raytraced audio.
#[test]
#[ignore = "needs the game's sounds; run with --nocapture"]
fn how_loud_the_mix_gets() {
    use glam::IVec3;
    const RATE: u32 = 48_000;
    let mut terrain = Terrain::empty();
    for x in -3..3 {
        for z in -3..3 {
            terrain.chunks.insert((x, z), crate::chunk::Chunk::new());
        }
    }
    for x in -20_i32..20 {
        for z in -20_i32..20 {
            for y in 50..80 {
                if !(x.abs() < 6 && z.abs() < 6 && (60..66).contains(&y)) {
                    terrain.set_remote_block(IVec3::new(x, y, z), 1, 0);
                }
            }
        }
    }
    let listener = DVec3::new(0.5, 61.6, 0.5);
    let scenes: [(&str, &[(&str, f32)], bool); 5] = [
        ("a block broken", &[("step.stone", 1.)], false),
        ("a zombie hurt", &[("mob.zombiehurt", 1.)], false),
        (
            "a fight",
            &[
                ("mob.zombiehurt", 1.),
                ("mob.zombie", 1.),
                ("mob.skeletonhurt", 1.),
                ("random.hurt", 1.),
                ("step.stone", 1.),
                ("random.bow", 1.),
            ],
            false,
        ),
        (
            "an explosion",
            &[("random.explode", 1.), ("random.hurt", 1.)],
            false,
        ),
        (
            "music and a fight",
            &[
                ("mob.zombiehurt", 1.),
                ("random.hurt", 1.),
                ("step.stone", 1.),
            ],
            true,
        ),
    ];
    for (title, names, music) in scenes {
        let mut levels = Vec::new();
        let usual = crate::settings::Settings::default().audio_tuning();
        let most = crate::acoustics::Tuning {
            echoes: 4.,
            reverb: 4.,
            length: 3.,
            ..usual
        };
        for (on, tuning) in [(false, usual), (true, usual), (true, most)] {
            let mut effects = Effects::new(None, None, false);
            effects.set_tuning(tuning);
            effects.set_raytraced(on);
            let (mixer, output) = rodio::mixer::mixer(2, RATE);
            let hall = hall(&mut effects.hall, &mixer, RATE, &effects.tuning);
            if music {
                let file = std::fs::File::open(&effects.music[0]).unwrap();
                let source = crate::legacy_vorbis::Vorbis::new(file).unwrap();
                let source = source.skip_duration(std::time::Duration::from_secs(60));
                let room = (&effects.music_controls, &effects.music_echoes);
                effects.music_sink =
                    Some(start_music(&mixer, source, 1., RATE, room, hall.clone()));
            }
            for (index, (name, volume)) in names.iter().enumerate() {
                assert!(effects.load(name), "{name}");
                let position = listener + DVec3::new(index as f64 * 0.5 - 1., 0., 2.);
                let gains = crate::spatial_audio::gains();
                crate::spatial_audio::update(&gains, position, listener, 0.);
                let source = crate::resample::Resampled::new(
                    effects.sounds[*name][0].clone().speed(1.),
                    RATE,
                );
                let source = crate::spatial_audio::Stereo::new(source, gains.clone());
                let traced = on.then(Traced::new);
                let sink = match &traced {
                    Some(traced) => {
                        start_traced(&mixer, source, *volume, (2, RATE), traced, hall.clone())
                    }
                    None => start_sound(&mixer, source, *volume, (2, RATE)),
                };
                effects.sinks.push(ActiveSound {
                    sink,
                    category: Category::Hostile,
                    volume: *volume,
                    spatial: Some((position, *volume, gains)),
                    traced,
                });
            }
            if on {
                effects.trace(&terrain, listener, 0.016);
            }
            let started = std::time::Instant::now();
            let out: Vec<f32> = output.take(RATE as usize * 4).collect();
            let took = started.elapsed().as_secs_f32() / 2. * 1000.;
            let peak = out.iter().fold(0_f32, |peak, s| peak.max(s.abs()));
            let over = out.iter().filter(|s| s.abs() > 1.).count();
            levels.push(format!(
                "peak {peak:.2}, {over} samples clipped, {took:.1} ms of work a second"
            ));
        }
        println!(
            "{title}: off {} | on {} | sliders at most {}",
            levels[0], levels[1], levels[2]
        );
    }
}

/// A voice goes on for as long as its speaker talks, so whether it is traced cannot be settled
/// as it starts: it is as soon as raytraced audio is on and the speaker in view, and follows
/// them as they walk, without being started again.
#[test]
fn a_voice_is_traced_whenever_it_can_be() {
    use glam::IVec3;
    let mut terrain = Terrain::empty();
    for x in -2..2 {
        for z in -2..2 {
            terrain.chunks.insert((x, z), crate::chunk::Chunk::new());
        }
    }
    for y in 60..80 {
        for z in -30..30 {
            terrain.set_remote_block(IVec3::new(5, y, z), 1, 0);
        }
    }
    let entities = crate::entities::Entities::default();
    let listener = DVec3::new(0.5, 65.5, 0.5);
    let (near, behind) = (DVec3::new(3.5, 65.5, 0.5), DVec3::new(10.5, 65.5, 0.5));
    let (device, _output) = rodio::mixer::mixer(2, 48_000);
    let mut effects = Effects::new(None, None, false);
    let heard = |effects: &Effects| {
        let mut filtered = crate::acoustic_filter::Filtered::dry(
            rodio::buffer::SamplesBuffer::new(2, 44100, vec![0.5; 4000]),
            effects.voices[&7].traced.controls.clone(),
        );
        filtered.nth(3999).unwrap()
    };
    let step = |effects: &mut Effects, place: Option<DVec3>| {
        effects.voice_set(7, place, 1.);
        effects.world(Some((&terrain, &entities)), listener, false, (0., true));
        effects.listener(listener, 0.);
        effects.voices[&7].traced.from
    };
    // It starts with raytraced audio off and nobody in view: it plays, and at once.
    let silence = || rodio::source::Zero::new(1, 48_000);
    effects.start_voice(7, silence(), None, listener, &device, (2, 48_000), false);
    assert_eq!(heard(&effects), 0.5);
    assert_eq!(step(&mut effects, Some(behind)), None);
    assert_eq!(heard(&effects), 0.5, "off, nothing is in its way");
    // Turned on while they talk, the wall is heard.
    effects.set_raytraced(true);
    assert!(step(&mut effects, Some(behind)).is_some());
    let muffled = heard(&effects);
    assert!(muffled > 0.05 && muffled < 0.4, "{muffled}");
    // The speaker walks out from behind it, in steps no longer than a frame's.
    let mut place = behind;
    while place.x > near.x {
        place.x -= 0.1;
        step(&mut effects, Some(place));
    }
    assert!((heard(&effects) - 0.5).abs() < 0.01, "{}", heard(&effects));
    // Out of view it is heard from the middle as it is, and back in view traced again.
    assert!(step(&mut effects, Some(behind)).is_some());
    assert!(heard(&effects) < 0.4);
    assert_eq!(step(&mut effects, None), None);
    assert_eq!(heard(&effects), 0.5);
    assert!(step(&mut effects, Some(behind)).is_some());
    assert!(heard(&effects) < 0.4);
    // One that starts with raytraced audio on, before its speaker is in view.
    effects.start_voice(7, silence(), None, listener, &device, (2, 48_000), false);
    assert_eq!(step(&mut effects, None), None);
    assert_eq!(heard(&effects), 0.5);
    assert!(step(&mut effects, Some(behind)).is_some());
    assert!(heard(&effects) < 0.4);
    effects.set_raytraced(false);
    assert_eq!(heard(&effects), 0.5);
}
