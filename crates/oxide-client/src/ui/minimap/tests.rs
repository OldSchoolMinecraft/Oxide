use super::*;
use glam::{DVec3, IVec3};

#[test]
fn permissions_are_per_category() {
    let access = Access::from_welcome("Welcome §0§0§1§3§5§e§f!").unwrap();
    assert!(access.cave());
    assert!(access.entity_color(&Kind::Mob(90)).is_some());
    assert!(access.entity_color(&Kind::Mob(55)).is_some());
    assert!(access.entity_color(&Kind::Mob(54)).is_none());
    assert!(
        access
            .entity_color(&Kind::Player("Player".into()))
            .is_none()
    );
    assert!(Access::from_welcome("§0§0§1 cave §e§f").is_none());
    assert!(Access::from_welcome("§0§0§💥§e§f").is_none());
    assert!(Access::from_welcome("§0§0§e§f").is_none());
}

#[test]
fn radar_respects_grant_and_filters() -> anyhow::Result<()> {
    let terrain = Terrain::empty();
    let now = Instant::now();
    let mut entities = Entities::default();
    entities.own_id = Some(1);
    for (id, kind) in [
        (1, Kind::Player("Local".into())),
        (2, Kind::Player("Traveler".into())),
        (3, Kind::Mob(90)),
    ] {
        entities.apply(
            crate::entities::Update::Spawn {
                id,
                kind,
                position: DVec3::new(f64::from(id) + 1., 65., 6.),
                yaw: 0.,
                pitch: 0.,
                metadata: Default::default(),
            },
            now,
        )?;
    }
    let feet = DVec3::new(1., 65., 2.);
    let pose = crate::protocol::Pose {
        feet,
        yaw: 0.,
        pitch: 0.,
    };
    let mut map = Minimap::default();
    let options = crate::settings::Settings::default();
    map.configure(&options);
    let render = |map: &mut Minimap, access| {
        let mut ui = Mesh::default();
        map.append_world(
            &mut ui,
            &terrain,
            pose,
            Frame {
                size: (320, 240),
                glyphs: &[6; 256],
                now,
                palette: None,
                local_look: None,
                world: WorldOverlay {
                    access,
                    entities: Some(&entities),
                    ..Default::default()
                },
            },
        );
        let heads = ui
            .vertices
            .iter()
            .filter(|vertex| vertex.mode == 54.)
            .count();
        let markers = ui
            .vertices
            .iter()
            .filter(|vertex| vertex.mode == 12.)
            .count();
        (heads, markers)
    };
    assert_eq!(render(&mut map, Access::multiplayer(None, false)), (0, 3));
    assert_eq!(
        render(
            &mut map,
            Access::multiplayer(None, options.map_radar_unannounced)
        ),
        (8, 3)
    );
    assert_eq!(
        render(
            &mut map,
            Access::multiplayer(Access::from_welcome("§0§0§2§e§f"), false)
        ),
        (8, 3)
    );
    assert_eq!(
        render(
            &mut map,
            Access::multiplayer(Access::from_welcome("§0§0§1§e§f"), true)
        ),
        (0, 3)
    );
    map.view.radar_categories = RADAR_ANIMAL;
    assert_eq!(render(&mut map, Access::LOCAL), (0, 7));
    Ok(())
}

#[test]
fn marker_uses_selected_style() {
    let mut map = Minimap::default();
    let terrain = Terrain::empty();
    let pose = crate::protocol::Pose {
        feet: DVec3::ZERO,
        yaw: 30.,
        pitch: 0.,
    };
    let mut options = crate::settings::Settings::default();
    for (shape, color, vertices) in [(0, 0, 3), (1, 4, 4), (2, 5, 4), (3, 7, 8)] {
        options.map_player_marker_shape = shape;
        options.map_player_marker_color = color;
        map.configure(&options);
        let mut mesh = Mesh::default();
        map.append(
            &mut mesh,
            &terrain,
            pose,
            (320, 240),
            &[6; 256],
            Instant::now(),
        );
        let marker: Vec<_> = mesh
            .vertices
            .iter()
            .filter(|vertex| vertex.mode == 12.)
            .collect();
        assert_eq!(marker.len(), vertices);
        assert!(
            marker
                .iter()
                .all(|vertex| vertex.tint == PLAYER_MARKER_COLORS[usize::from(color)].1)
        );
    }
}

#[test]
fn head_arrow_uses_skin() {
    let mut map = Minimap::default();
    map.configure(&crate::settings::Settings {
        map_player_marker_shape: HEAD_ARROW,
        map_radar: false,
        ..Default::default()
    });
    let terrain = Terrain::empty();
    let pose = crate::protocol::Pose {
        feet: DVec3::ZERO,
        yaw: 73.,
        pitch: 0.,
    };
    let local = Look {
        layer: 7,
        cape: false,
        modern: true,
        slim: false,
    };
    for (local_look, layer) in [
        (Some(local), local.layer),
        (None, (1 << 31) | crate::assets::Skin::Player as u32),
    ] {
        let mut mesh = Mesh::default();
        map.append_world(
            &mut mesh,
            &terrain,
            pose,
            Frame {
                size: (320, 240),
                glyphs: &[6; 256],
                now: Instant::now(),
                world: WorldOverlay::default(),
                palette: None,
                local_look,
            },
        );
        let head: Vec<_> = mesh
            .vertices
            .iter()
            .filter(|vertex| vertex.mode == 54.)
            .collect();
        assert_eq!(head.len(), 8);
        assert!(head.iter().all(|vertex| vertex.tile == layer));
        assert_eq!(head[0].position[0], head[3].position[0]);
        assert_eq!(head[1].position[0] - head[0].position[0], 4.5);
        assert_eq!(head[0].position, head[4].position);
        assert_ne!(head[0].uv, head[4].uv);
        let marker: Vec<_> = mesh
            .vertices
            .iter()
            .filter(|vertex| vertex.mode == 12.)
            .collect();
        assert_eq!(marker.len(), 46);
        let point =
            |vertex: &crate::mesh::Vertex| Vec2::new(vertex.position[0], vertex.position[1]);
        let center = (point(head[0]) + point(head[2])) / 2.;
        let tip = point(marker[3]) - center;
        let heading = (pose.yaw + 180.).to_radians();
        assert!(tip.distance(rotate(Vec2::NEG_Y * 6.9, heading)) < 0.001);
        let ring_center = (point(marker[6]) + point(marker[26])) / 2.;
        assert!(ring_center.distance(center) < 0.001);
    }
}

#[test]
fn cave_layer_needs_permission() {
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), Chunk::new());
    let rock = IVec3::new(8, 90, 8);
    terrain.set_remote_block(rock, block::STONE, 0);
    let open = IVec3::new(8, 50, 8);
    let chunk = std::sync::Arc::make_mut(terrain.chunks.get_mut(&(0, 0)).unwrap());
    for y in 0..CHUNK_HEIGHT as i32 {
        chunk.set_sky_light(open.with_y(y), 0);
    }
    chunk.set_block_light(open, 12);
    let mut pose = crate::protocol::Pose {
        feet: DVec3::new(8., 50., 8.),
        yaw: 0.,
        pitch: 0.,
    };
    let mut map = Minimap::default();
    map.view.cave = true;
    let mut ui = Mesh::default();
    let now = Instant::now();
    let center_color = |map: &Minimap| sample_texel(map, IVec2::ZERO);
    map.append(&mut ui, &terrain, pose, (320, 240), &[6; 256], now);
    assert!(center_color(&map)[0] > 0);
    let permitted = || Frame {
        size: (320, 240),
        glyphs: &[6; 256],
        now,
        world: WorldOverlay {
            access: Access::LOCAL,
            ..WorldOverlay::default()
        },
        palette: None,
        local_look: None,
    };
    map.append_world(&mut ui, &terrain, pose, permitted());
    let cave_color = center_color(&map);
    assert_eq!(cave_color[0], 0);
    assert!(cave_color[1] < 204);
    pose.feet.y = 65.;
    map.append_world(&mut ui, &terrain, pose, permitted());
    assert_eq!(center_color(&map), [0, 204, 0, 255]);
    map.append(&mut ui, &terrain, pose, (320, 240), &[6; 256], now);
    assert!(center_color(&map)[0] > 0);
}

#[test]
fn waypoints_persist_per_world() -> anyhow::Result<()> {
    let path =
        std::env::temp_dir().join(format!("oxide-waypoint-test-{}.json", std::process::id()));
    let mut map = Minimap::default();
    map.set_scope("server:first".into(), &path)?;
    map.add_waypoint(
        Waypoint {
            name: "Home".into(),
            position: [-14, 65, 22],
            dimension: 0,
        },
        &path,
    )?;
    map.set_scope("server:second".into(), &path)?;
    assert!(map.waypoints.is_empty());
    map.add_waypoint(
        Waypoint {
            name: "Portal".into(),
            position: [4, 60, 18],
            dimension: -1,
        },
        &path,
    )?;
    map.set_scope("server:first".into(), &path)?;
    assert_eq!(map.waypoints[0].name, "Home");
    assert_eq!(map.waypoints[0].position, [-14, 65, 22]);
    map.remove_waypoint(0, &path)?;
    map.set_scope("server:second".into(), &path)?;
    assert_eq!(map.waypoints[0].dimension, -1);
    map.set_scope("server:first".into(), &path)?;
    assert!(map.waypoints.is_empty());
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn water_depth_shades_blue() {
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), Chunk::new());
    let surface_y = 64;
    for (x, depth, bed) in [
        (0, 1, block::SAND),
        (1, 6, block::DIRT),
        (2, 12, block::STONE),
    ] {
        terrain.set_remote_block(IVec3::new(x, surface_y - depth, 0), bed, 0);
        for y in surface_y - depth + 1..=surface_y {
            let water = if y == surface_y {
                block::WATER_MOVING
            } else {
                block::WATER_STILL
            };
            terrain.set_remote_block(IVec3::new(x, y, 0), water, 0);
        }
    }
    let mut options = SurfaceOptions {
        relief: false,
        lighting: false,
        ..Default::default()
    };
    let sample = |x, options| {
        surface(&terrain, IVec2::new(x, 0), options, None, |pos| {
            column_top(&terrain, pos, CHUNK_HEIGHT, options.snow)
        })
        .unwrap()
    };
    let [shallow, middle, deep] = std::array::from_fn(|x| sample(x as i32, options));
    assert_eq!(shallow, SHALLOW_WATER);
    assert!(shallow[1] < 0.52 && shallow[2] < 0.94);
    assert!(shallow[2] > middle[2] && middle[2] > deep[2]);
    assert!(deep[2] > deep[1] && deep[1] > deep[0]);
    options.depth = false;
    assert_eq!(sample(2, options), shallow);
}

#[test]
fn ice_stays_blue() {
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), Chunk::new());
    for (x, below) in [block::DIRT, block::WATER_STILL].into_iter().enumerate() {
        let pos = IVec3::new(x as i32, 64, 0);
        terrain.set_remote_block(pos - IVec3::Y, block::DIRT, 0);
        terrain.set_remote_block(pos, below, 0);
        terrain.set_remote_block(pos + IVec3::Y, block::ICE, 0);
    }
    let palette = Palette(vec![Some([1., 0., 0.]); 256]);
    for depth in [true, false] {
        let options = SurfaceOptions {
            depth,
            relief: false,
            lighting: false,
            ..Default::default()
        };
        for x in 0..=1 {
            let color = surface(&terrain, IVec2::new(x, 0), options, Some(&palette), |pos| {
                column_top(&terrain, pos, CHUNK_HEIGHT, options.snow)
            });
            assert_eq!(color, Some(ICE_COLOR));
        }
    }
}

#[test]
fn surface_skips_unloaded_terrain() {
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((-1, 0), crate::chunk::Chunk::new());
    let position = IVec3::new(-1, 64, 0);
    terrain.set_remote_block(position, block::GRASS, 0);
    let mut map = Minimap::default();
    let pose = crate::protocol::Pose {
        feet: DVec3::new(-0.5, 65., 0.5),
        yaw: 0.,
        pitch: 0.,
    };
    let now = Instant::now();
    let mut ui = Mesh::default();
    map.append(&mut ui, &terrain, pose, (320, 240), &[6; 256], now);
    let grass = sample_texel(&map, IVec2::ZERO);
    assert!(grass[1] > grass[2]);
    assert_eq!(sample_texel(&map, IVec2::X)[3], 0);
    terrain.set_remote_block(position + IVec3::Y, block::WATER_STILL, 0);
    map.take_upload();
    map.note_changed(&[(100, 100)]);
    map.append(
        &mut ui,
        &terrain,
        pose,
        (320, 240),
        &[6; 256],
        now + Duration::from_secs(30),
    );
    assert!(
        map.take_upload().is_none(),
        "an unchanged area is not redrawn"
    );
    map.note_changed(&[(position.x.div_euclid(16), position.z.div_euclid(16))]);
    map.append(
        &mut ui,
        &terrain,
        pose,
        (320, 240),
        &[6; 256],
        now + Duration::from_millis(300),
    );
    let water = sample_texel(&map, IVec2::ZERO);
    assert!(water[2] > grass[2]);

    map.toggle_large();
    ui = Mesh::default();
    map.append(&mut ui, &terrain, pose, (320, 240), &[6; 256], now);
    assert_eq!(map.take_upload().unwrap().side, 272);
    ui = Mesh::default();
    map.append(&mut ui, &terrain, pose, (110, 100), &[6; 256], now);
    assert!(map.take_upload().is_none());
}

#[test]
fn map_moves_without_resampling() {
    let terrain = Terrain::empty();
    let mut map = Minimap::default();
    map.view.heading_up = true;
    let mut pose = crate::protocol::Pose {
        feet: DVec3::new(0.25, 65., 0.5),
        yaw: 180.,
        pitch: 0.,
    };
    let now = Instant::now();
    let mut ui = Mesh::default();
    map.append(&mut ui, &terrain, pose, (320, 240), &[6; 256], now);
    assert!(map.take_upload().is_some());
    let vertex = ui.vertices[0];
    assert_eq!(vertex.mode, 53.);
    pose.feet.x += 0.5;
    ui = Mesh::default();
    map.append(&mut ui, &terrain, pose, (320, 240), &[6; 256], now);
    assert!((ui.vertices[0].uv[0] - vertex.uv[0] - 0.5).abs() < 0.001);
    pose.yaw += 1.;
    let translated = ui.vertices[0].uv;
    ui = Mesh::default();
    map.append(&mut ui, &terrain, pose, (320, 240), &[6; 256], now);
    assert_ne!(ui.vertices[0].uv, translated);
    assert!(map.take_upload().is_none());
}

fn sample_texel(map: &Minimap, offset: IVec2) -> [u8; 4] {
    let upload = map.upload.as_ref().unwrap();
    let position = IVec2::splat(upload.side as i32 / 2) + offset;
    let index = (position.y as usize * upload.side as usize + position.x as usize) * 4;
    upload.rgba[index..][..4].try_into().unwrap()
}

#[test]
fn gui_scale_keeps_coverage() {
    let terrain = Terrain::empty();
    let now = Instant::now();
    let mut map = Minimap::default();
    let size = (1280, 960);
    let gui_scale = hud::gui_size(size).0;
    let pose = crate::protocol::Pose {
        feet: DVec3::new(0.5, 65., 0.5),
        yaw: 0.,
        pitch: 0.,
    };
    let mut draw = |map_scale, size: (u32, u32)| {
        map.view.map_scale = map_scale;
        let mut ui = Mesh::default();
        map.append(&mut ui, &terrain, pose, size, &[6; 256], now);
        let [a, b, ..] = ui.vertices.as_slice() else {
            panic!("expected a minimap quad");
        };
        assert!(ui.vertices.iter().all(|vertex| {
            (0.0..=size.0 as f32).contains(&vertex.position[0])
                && (0.0..=size.1 as f32).contains(&vertex.position[1])
        }));
        (b.position[0] - a.position[0], b.uv[0] - a.uv[0])
    };
    let (matched_width, matched_coverage) = draw(0, size);
    let (classic_width, classic_coverage) = draw(1, size);
    assert_eq!(matched_width, 68. * gui_scale);
    assert_eq!(classic_width, 68. * (gui_scale / 2.).ceil());
    assert_eq!(matched_coverage, classic_coverage);
    for scale in 2..=4 {
        let (width, coverage) = draw(scale, size);
        assert_eq!(width, 68. * f32::from(scale));
        assert_eq!(coverage, matched_coverage);
    }
    assert!(draw(4, (320, 240)).0 < 68. * 4.);
}

#[test]
fn compass_size_skips_resampling() {
    let terrain = Terrain::empty();
    let mut map = Minimap::default();
    let now = Instant::now();
    let pose = crate::protocol::Pose {
        feet: DVec3::new(0.5, 65., 0.5),
        yaw: 0.,
        pitch: 0.,
    };
    let settings = crate::settings::Settings::default();
    let draw = |map: &mut Minimap, settings: &crate::settings::Settings| {
        map.configure(settings);
        let mut ui = Mesh::default();
        map.append(&mut ui, &terrain, pose, (960, 720), &[6; 256], now);
        let north: Vec<_> = ui
            .vertices
            .iter()
            .filter(|vertex| vertex.mode == 7. && vertex.tint == [0.65, 0.94, 1.])
            .collect();
        north[0].position[1] - north[3].position[1]
    };
    let small = draw(&mut map, &settings);
    assert!(map.take_upload().is_some());
    let large_settings = crate::settings::Settings {
        map_compass_size: 2,
        ..settings
    };
    let large = draw(&mut map, &large_settings);
    assert!(large > small);
    assert!(map.take_upload().is_none());
}

#[test]
fn coordinate_and_hint_sizes() {
    let size = (960, 720);
    let terrain = Terrain::empty();
    let mut map = Minimap::default();
    let now = Instant::now();
    let pose = crate::protocol::Pose {
        feet: DVec3::new(-123_456., 65., 123_456.),
        yaw: 0.,
        pitch: 0.,
    };
    let mut draw = |map_coordinate_size, map_menu_hint_size| {
        map.configure(&crate::settings::Settings {
            map_corner: 3,
            map_coordinate_size,
            map_menu_hint_size,
            ..Default::default()
        });
        let mut ui = Mesh::default();
        map.append(&mut ui, &terrain, pose, size, &[6; 256], now);
        let map_bottom = ui.vertices[0].position[1];
        let bounds = |tint| {
            ui.vertices
                .iter()
                .filter(|vertex| {
                    vertex.mode == 7. && vertex.tint == tint && vertex.position[1] > map_bottom
                })
                .map(|vertex| vertex.position[1])
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(top, bottom), y| {
                    (top.min(y), bottom.max(y))
                })
        };
        let (coord_top, coord_bottom) = bounds([1.; 3]);
        let (hint_top, hint_bottom) = bounds([0.69, 0.85, 0.9]);
        let gui_scale = hud::gui_size(size).0;
        let single_line = 8. * text_scale(map_coordinate_size, gui_scale) * gui_scale;
        assert!((coord_bottom - coord_top - single_line).abs() < 0.001);
        assert!(coord_bottom <= hint_top);
        assert!(hint_bottom < size.1 as f32);
        (coord_bottom - coord_top, hint_bottom - hint_top)
    };
    let (small_coordinates, small_hint) = draw(0, 0);
    let (large_coordinates, same_hint) = draw(2, 0);
    let (same_coordinates, large_hint) = draw(0, 2);
    assert!(large_coordinates > small_coordinates);
    assert!(large_hint > small_hint);
    assert!((same_hint - small_hint).abs() < 0.001);
    assert!((same_coordinates - small_coordinates).abs() < 0.001);
}
