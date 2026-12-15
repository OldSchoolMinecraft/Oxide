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

/// A player a Hydra server says plays on Oxide wears the Ohm sign; the others do not.
#[test]
fn oxide_players_wear_the_ohm_sign() -> anyhow::Result<()> {
    assert_eq!(shown_name("Notch", false), "Notch");
    assert_eq!(shown_name("Notch", true), "Notch \u{3a9}");
    // A voice being heard turns the plate green behind a note.
    assert_eq!(plate_text("Notch", false, false), "Notch");
    assert_eq!(
        plate_text("Notch", true, true),
        "\u{a7}a\u{266a} Notch \u{3a9}"
    );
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
    let width = |entities: &Entities| {
        let (_, visible) = build(
            entities,
            now,
            DVec3::new(0., 0., 4.),
            -Vec3::Z,
            &[6; 256],
            false,
        );
        let xs = visible.vertices.iter().map(|v| v.position[0]);
        xs.clone().fold(f32::MIN, f32::max) - xs.fold(f32::MAX, f32::min)
    };
    let plain = width(&entities);
    entities.tracked.get_mut(&1).unwrap().oxide = true;
    assert!(width(&entities) > plain, "the sign widens the plate");
    Ok(())
}
