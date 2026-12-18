use super::*;
use crate::entities::Update;
#[test]
fn labels_obey_visibility_rules() -> anyhow::Result<()> {
    let now = Instant::now();
    let mut entities = Entities::default();
    entities.apply(
        Update::Spawn {
            id: 1,
            kind: Kind::Player("Test".into()),
            position: DVec3::ZERO,
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        },
        now,
    )?;
    let build_at = |entities: &Entities, z| {
        build(
            entities,
            now,
            DVec3::new(0., 0., z),
            -Vec3::Z,
            &[6; 256],
            false,
        )
    };
    let (ghost, visible) = build_at(&entities, 4.);
    assert!(!ghost.indices.is_empty() && !visible.indices.is_empty());
    assert_eq!(ghost.indices.len(), visible.indices.len() + 6);
    assert!(
        visible
            .vertices
            .iter()
            .all(|v| v.position.iter().all(|x| x.is_finite()))
    );
    assert!(build_at(&entities, 64.).0.indices.is_empty());
    entities.tracked.get_mut(&1).unwrap().metadata.insert(0, 2);
    let (ghost, visible) = build_at(&entities, 4.);
    assert!(ghost.indices.is_empty());
    assert!(!visible.indices.is_empty());
    assert!(
        visible
            .vertices
            .iter()
            .filter(|v| v.mode == 13.)
            .all(|v| v.shade == 0.125)
    );
    assert!(build_at(&entities, 32.).1.indices.is_empty());
    entities
        .tracked
        .get_mut(&1)
        .unwrap()
        .metadata
        .insert(0, 0x20);
    assert!(build_at(&entities, 4.).1.indices.is_empty());
    Ok(())
}

/// A player on the Oxide client has an omega before their name, in both passes, and the
/// label is that much wider.
#[test]
fn an_oxide_players_name_has_the_omega_before_it() -> anyhow::Result<()> {
    let now = Instant::now();
    let mut entities = Entities::default();
    entities.apply(
        Update::Spawn {
            id: 1,
            kind: Kind::Player("Test".into()),
            position: DVec3::ZERO,
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        },
        now,
    )?;
    let build_it = |entities: &Entities| {
        build(
            entities,
            now,
            DVec3::new(0., 0., 4.),
            -Vec3::Z,
            &[6; 256],
            false,
        )
    };
    // The background's width in label pixels: its first two corners are its bottom ones.
    let wide = |mesh: &Mesh| {
        let corner = |i: usize| Vec3::from_array(mesh.vertices[i].position);
        ((corner(1) - corner(0)).length() / (1.6 / 60.)).round()
    };
    let marks = |mesh: &Mesh| {
        mesh.vertices
            .iter()
            .filter(|v| v.tile == MARK_TILE)
            .copied()
            .collect::<Vec<_>>()
    };
    let plain = build_it(&entities);
    assert!(marks(&plain.0).is_empty() && marks(&plain.1).is_empty());
    assert_eq!(wide(&plain.0), 4. * 6. + 2.);

    entities.tracked.get_mut(&1).unwrap().oxide_client = true;
    let (ghost, visible) = build_it(&entities);
    assert_eq!(wide(&ghost), 4. * 6. + 2. + MARK_ADVANCE);
    for (mesh, before, alpha) in [(&ghost, &plain.0, 0.125), (&visible, &plain.1, 1.)] {
        let mark = marks(mesh);
        assert_eq!(mark.len(), OMEGA.len() * 4);
        assert_eq!(mesh.vertices.len(), before.vertices.len() + mark.len());
        assert_eq!(mesh.indices.len(), before.indices.len() + OMEGA.len() * 6);
        assert!(
            mark.iter()
                .all(|v| v.mode == 12. && v.tint == [1.; 3] && v.shade == alpha)
        );
        // The letters are still the font's, and none of them is taken for the mark.
        assert_eq!(
            mesh.vertices.iter().filter(|v| v.mode == 13.).count(),
            before.vertices.iter().filter(|v| v.mode == 13.).count()
        );
    }
    // The omega stands left of every letter.
    let right = (-Vec3::Z).cross(Vec3::Y);
    let along = |v: &crate::mesh::Vertex| Vec3::from_array(v.position).dot(right);
    let mark_end = marks(&visible).iter().map(along).fold(f32::MIN, f32::max);
    let name_start = visible
        .vertices
        .iter()
        .filter(|v| v.mode == 13.)
        .map(along)
        .fold(f32::MAX, f32::min);
    assert!(mark_end < name_start);

    // Sneaking, it is as faint as the name.
    entities.tracked.get_mut(&1).unwrap().metadata.insert(0, 2);
    let (ghost, visible) = build_it(&entities);
    assert!(ghost.indices.is_empty());
    let mark = marks(&visible);
    assert_eq!(mark.len(), OMEGA.len() * 4);
    assert!(mark.iter().all(|v| v.shade == 0.125));
    Ok(())
}

/// RenderLiving.passSpecialRender: only with the debug screen up, and only on mobs.
#[test]
fn debug_screen_tags_mobs_with_their_ids() -> anyhow::Result<()> {
    let now = Instant::now();
    let mut entities = Entities::default();
    for (id, kind) in [(1234, Kind::Mob(90)), (7, Kind::Player("Test".into()))] {
        entities.apply(
            Update::Spawn {
                id,
                kind,
                position: DVec3::ZERO,
                yaw: 0.,
                pitch: 0.,
                metadata: Default::default(),
            },
            now,
        )?;
    }
    let build_at = |z, debug| {
        build(
            &entities,
            now,
            DVec3::new(0., 0., z),
            -Vec3::Z,
            &[6; 256],
            debug,
        )
        .1
    };
    let glyphs = |mesh: &Mesh| mesh.vertices.iter().filter(|v| v.mode == 13.).count() / 4;
    // "Test" alone, then "1234" beside it.
    assert_eq!(glyphs(&build_at(4., false)), 4);
    assert_eq!(glyphs(&build_at(4., true)), 8);
    assert_eq!(glyphs(&build_at(65., true)), 0);
    Ok(())
}

#[test]
fn a_pet_wears_its_name_in_colors() -> anyhow::Result<()> {
    let now = Instant::now();
    let mut entities = Entities::default();
    entities.apply(
        Update::Spawn {
            id: crate::pet::ID,
            kind: Kind::Mob(crate::pet::CAT),
            position: DVec3::ZERO,
            yaw: 0.,
            pitch: 0.,
            // Creeping beside its owner: its name stays as plain as ever.
            metadata: [(0, 2)].into(),
        },
        now,
    )?;
    let origin = DVec3::new(0., 0., 4.);
    let build = |text: &str| pet(&entities, text, 1., now, origin, -Vec3::Z, &[6; 256]);
    let (ghost, visible) = build(&crate::pet::name_text("&cRed &9Blue"));
    assert_eq!(ghost.indices.len(), visible.indices.len() + 6);
    let letters: Vec<_> = visible.vertices.iter().filter(|v| v.mode == 13.).collect();
    // Seven letters and the space between them; the codes draw nothing.
    assert_eq!(letters.len(), 8 * 4);
    assert!(!letters.is_empty());
    assert!(letters.iter().all(|v| v.shade == 1.));
    let (red, blue) = (letters[0].tint, letters[31].tint);
    assert!(red[0] > red[2] && blue[2] > blue[0], "{red:?} {blue:?}");
    // It floats a block over the pet's feet.
    let (low, high) = letters.iter().fold((f32::MAX, f32::MIN), |(low, high), v| {
        (low.min(v.position[1]), high.max(v.position[1]))
    });
    assert!(low > 0.7 && high < 1.3, "{low} {high}");
    // Three quarters the size of a player's: eight pixels of 1.6 / 60 of a block.
    assert!(
        (high - low - 8. * 1.6 / 60. * 0.75).abs() < 1e-4,
        "{low} {high}"
    );

    assert!(build("").0.indices.is_empty() && build("").1.indices.is_empty());
    let far = pet(
        &entities,
        "Tom",
        1.,
        now,
        DVec3::new(0., 0., 70.),
        -Vec3::Z,
        &[6; 256],
    );
    assert!(far.0.indices.is_empty());
    assert!(
        pet(
            &Entities::default(),
            "Tom",
            1.,
            now,
            origin,
            -Vec3::Z,
            &[6; 256]
        )
        .1
        .indices
        .is_empty()
    );
    Ok(())
}

/// A voice being heard turns the name green and puts a microphone in the omega's place, also
/// before the server has said that the player is on the Oxide client.
#[test]
fn a_talking_players_omega_is_a_microphone() -> anyhow::Result<()> {
    assert_eq!(plate_text("Notch", false), "Notch");
    assert_eq!(plate_text("Notch", true), "\u{a7}aNotch");
    assert_eq!(Mark::of(false, false), None);
    assert_eq!(Mark::of(true, false), Some(Mark::Oxide));
    let now = Instant::now();
    let mut entities = Entities::default();
    entities.apply(
        Update::Spawn {
            id: 1,
            kind: Kind::Player("Test".into()),
            position: DVec3::ZERO,
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        },
        now,
    )?;
    for oxide in [true, false] {
        let entity = entities.tracked.get_mut(&1).unwrap();
        entity.oxide_client = oxide;
        entity.talking = true;
        let (ghost, visible) = build(
            &entities,
            now,
            DVec3::new(0., 0., 4.),
            -Vec3::Z,
            &[6; 256],
            false,
        );
        let green = [85. / 255., 1., 85. / 255.];
        // Through walls too, faintly.
        for (mesh, alpha) in [(&ghost, 0.125), (&visible, 1.)] {
            let (mark, text): (Vec<&crate::mesh::Vertex>, Vec<_>) =
                mesh.vertices.iter().partition(|v| v.tile == MARK_TILE);
            assert_eq!(
                mark.len(),
                MICROPHONE.len() * 4,
                "the microphone and no omega"
            );
            assert!(
                mark.iter()
                    .all(|v| v.mode == 12. && v.tint == green && v.shade == alpha)
            );
            // The name's four letters are all there is beside it and the black behind them.
            let letters: Vec<_> = text.into_iter().filter(|v| v.mode == 13.).collect();
            assert_eq!(letters.len(), 4 * 4);
            assert!(letters.iter().all(|v| v.tint[1] > v.tint[0]));
        }
    }
    // It takes no more room than the omega, so the name does not move as they start to talk.
    for [x, y, w, h] in MICROPHONE {
        assert!(x >= 0. && x + w <= 7. && y >= 0. && y + h <= 8.);
    }
    Ok(())
}
