use super::*;

fn map(name: &str, smooth: bool) -> Sampler {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../mods/better-weather/assets/textures")
        .join(name);
    let image = image::open(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
        .into_rgba8();
    Sampler::new(&image, smooth).expect("the maps are square")
}

/// BetterWeather's own maps and its default config.
pub(crate) fn better_weather() -> WeatherSpec {
    WeatherSpec {
        main_shape: map("main_shape.png", false),
        large_details: map("large_details.png", false),
        variation: map("variation.png", false),
        fronts: map("rain_fronts.png", false),
        rain_density: map("rain_density.png", false),
        vanilla_clouds: None,
        clouds_speed: 0.001,
        eternal_rain: false,
        frequent_rain: false,
        cloud_tile: 136,
        circle_tiles: Some([137, 138, 139, 141, 142, 143]),
        // As the mod in `mods/better-weather` sets them.
        storm_front: 0.25,
        rain_fog: 0.,
        rain_darkness: 0.,
        sunset_glow: 1.,
        cloud_height: None,
    }
}

fn field(time: f64) -> WeatherField {
    WeatherField {
        spec: Arc::new(better_weather()),
        time,
        storm: 0.,
        height: CLOUD_HEIGHT,
    }
}

/// What the original's WeatherAPI gives at ten places, printed by running its own classes:
/// x, y, z, sampleFront at 0.1 and at 0.2, getCoverage of the first, and getCloudDensity
/// with that front, with none and with a whole one.
#[allow(clippy::excessive_precision, clippy::type_complexity)]
const ORIGINAL: [(i32, i32, i32, f32, f32, f32, f32, f32, f32); 10] = [
    (
        0,
        0,
        0,
        0.011164937,
        0.011164937,
        1.291068,
        0.064123675,
        0.08098054,
        -1.4288234,
    ),
    (
        1,
        2,
        3,
        0.011662899,
        0.012076924,
        1.2906697,
        0.5313014,
        0.5453433,
        -0.65863955,
    ),
    (
        -17, 7, 250, 0.15170032, 0.22372097, 1.1786397, 1.2109457, 1.2597673, 0.9379382,
    ),
    (
        1000, 14, -2000, 0.21231835, 0.0, 1.1301453, 0.9119908, 0.79044116, 1.3629289,
    ),
    (
        -54461,
        20,
        6478,
        0.114608355,
        0.0023868387,
        1.2083132,
        1.2171452,
        1.1416667,
        1.800245,
    ),
    (
        33,
        40,
        -91,
        0.0015357947,
        0.0012736217,
        1.2987713,
        0.3668736,
        0.36559534,
        1.1978922,
    ),
    (
        512,
        63,
        512,
        0.002725098,
        0.0,
        1.2978199,
        0.587227,
        0.5907426,
        -0.6993413,
    ),
    (
        7,
        1,
        -7,
        0.008148717,
        0.0052670394,
        1.293481,
        0.1758755,
        0.18819857,
        -1.3240716,
    ),
    (
        123456,
        5,
        -654321,
        0.05740189,
        0.0035026944,
        1.2540784,
        1.1262679,
        1.1675123,
        0.44899213,
    ),
    (
        -3,
        31,
        2,
        0.013409613,
        0.015676284,
        1.2892723,
        0.205897,
        0.18983251,
        1.3878155,
    ),
];

#[test]
fn the_field_gives_the_originals_numbers() {
    let field = field(0.);
    for (x, y, z, near, wide, coverage, density, fair, storm) in ORIGINAL {
        let front = field.sample_front(x, z, 0.1);
        assert_eq!(front, near, "front at {x}, {z}");
        assert_eq!(
            field.sample_front(x, z, 0.2),
            wide,
            "wide front at {x}, {z}"
        );
        assert_eq!(WeatherField::coverage(front), coverage);
        assert_eq!(
            field.cloud_density(x, y, z, front),
            density,
            "at {x}, {y}, {z}"
        );
        assert_eq!(
            field.cloud_density(x, y, z, 0.),
            fair,
            "fair at {x}, {y}, {z}"
        );
        assert_eq!(
            field.cloud_density(x, y, z, 1.),
            storm,
            "storm at {x}, {y}, {z}"
        );
    }
}

#[test]
fn eternal_and_frequent_rain_change_the_front() {
    let mut spec = better_weather();
    spec.frequent_rain = true;
    let frequent = WeatherField {
        spec: Arc::new(spec.clone()),
        time: 0.,
        storm: 0.,
        height: CLOUD_HEIGHT,
    };
    let usual = field(0.);
    // Frequent rain leaves the second map out, which only ever takes from a front.
    let mut more = 0;
    for x in (-400..400).step_by(37) {
        for z in (-400..400).step_by(41) {
            let (a, b) = (
                usual.sample_front(x, z, 0.1),
                frequent.sample_front(x, z, 0.1),
            );
            assert!(a <= b);
            more += usize::from(a < b);
        }
    }
    assert!(more > 100);
    spec.eternal_rain = true;
    let eternal = WeatherField {
        spec: Arc::new(spec),
        time: 0.,
        storm: 0.,
        height: CLOUD_HEIGHT,
    };
    assert_eq!(eternal.sample_front(12, -900, 0.1), 1.);
}

#[test]
fn rain_falls_in_the_open_under_a_front_and_drifts_with_the_clouds() {
    let terrain = crate::weather::test_world();
    let still = field(0.);
    // Somewhere on the test world's floor it rains and somewhere it does not.
    let mut wet = Vec::new();
    let mut dry = Vec::new();
    for x in -16..32 {
        for z in -16..32 {
            if still.raining(&terrain, x, 65, z) {
                wet.push((x, z));
            } else {
                dry.push((x, z));
            }
        }
    }
    // The stock maps put no front over the origin at time 0: nothing falls there.
    assert!(wet.is_empty() && dry.len() == 48 * 48, "{} wet", wet.len());
    // With rain everywhere, it falls on the floor and above it, not under it, not above
    // the clouds, not where no chunk is loaded, and not in the Nether.
    let mut spec = better_weather();
    spec.eternal_rain = true;
    let eternal = WeatherField {
        spec: Arc::new(spec),
        time: 0.,
        storm: 0.,
        height: CLOUD_HEIGHT,
    };
    assert!(eternal.raining(&terrain, 8, 65, 8));
    assert!(eternal.raining(&terrain, 8, 100, 8));
    assert!(!eternal.raining(&terrain, 8, 64, 8), "inside the floor");
    assert!(!eternal.raining(&terrain, 8, CLOUD_HEIGHT + 9, 8));
    assert!(!eternal.raining(&terrain, 800, 65, 8), "no chunk");
    assert_eq!(
        eternal.rain_density(&terrain, DVec3::new(8.5, 65., 8.5), true),
        1.
    );
    assert_eq!(usual_density(&terrain), 0.);
    let mut nether = crate::weather::test_world();
    nether.lighting.dimension = -1;
    assert!(!eternal.raining(&nether, 8, 65, 8));
    assert_eq!(
        eternal.rain_density(&nether, DVec3::new(8.5, 65., 8.5), true),
        0.
    );
    // A front is where it was in the clouds' own place: after a thousand ticks at the
    // stock speed the clouds have moved 32 blocks along z, and the rain with them.
    let later = field(1000.);
    assert_eq!(later.drift(), 32.);
    for (x, z) in [(-300, 40), (-17, 250), (1000, -2000), (64, 64)] {
        assert_eq!(
            still.raining_over(x, z),
            later.raining_over(x, z + 32),
            "at {x}, {z}"
        );
    }
}

fn usual_density(terrain: &Terrain) -> f32 {
    field(0.).rain_density(terrain, DVec3::new(8.5, 65., 8.5), true)
}

#[test]
fn a_cloud_chunk_is_its_cells_with_an_open_side() {
    // Under a whole front every chunk holds cloud.
    let mut spec = better_weather();
    spec.eternal_rain = true;
    let storm = WeatherField {
        spec: Arc::new(spec),
        time: 0.,
        storm: 0.,
        height: CLOUD_HEIGHT,
    };
    let cells = cloud_chunk(&storm, 3, -2);
    assert!(cells.len() > 500, "{}", cells.len());
    assert!(cells.len() < CELLS);
    for cell in &cells {
        // Within a twentieth of a cell of its own corner, inside the chunk.
        for (axis, side) in [(0, 16.), (1, 32.), (2, 16.)] {
            let value = cell.position[axis];
            assert!((-0.05..side - 0.95).contains(&value), "{value}");
            assert!((value - value.round()).abs() <= 0.05 + 1e-6);
        }
        // Between the storm's grey and white.
        assert!(cell.color[0] >= 66 && cell.color[3] == 255);
        assert!(cell.color[2] >= cell.color[0]);
    }
    // The same chunk is the same cells, and another chunk is others.
    assert_eq!(cells, cloud_chunk(&storm, 3, -2));
    assert_ne!(cells, cloud_chunk(&storm, 4, -2));
    // Fair weather has far less cloud, and some chunks none.
    let fair = field(0.);
    let counts: Vec<usize> = (0..12).map(|x| cloud_chunk(&fair, x, 5).len()).collect();
    assert!(counts.iter().sum::<usize>() < cells.len() * 6, "{counts:?}");
}

#[test]
fn the_cell_is_six_quads_about_its_middle() {
    let shape = cell_shape();
    for quad in shape.chunks(4) {
        // Each is a flat sheet two cells long and two across.
        let corners: Vec<glam::Vec3> = quad
            .iter()
            .map(|(p, _)| glam::Vec3::from_array(*p))
            .collect();
        let normal = (corners[1] - corners[0]).cross(corners[3] - corners[0]);
        assert!(normal.dot(corners[2] - corners[0]).abs() < 1e-4);
        assert!(((corners[1] - corners[0]).length() - 2.).abs() < 1e-4);
        assert!(((corners[3] - corners[0]).length() - 2.).abs() < 1e-4);
        assert_eq!(
            quad.iter().map(|(_, uv)| *uv).collect::<Vec<_>>(),
            [[0., 0.], [1., 0.], [1., 1.], [0., 1.]]
        );
    }
    let middle = shape
        .iter()
        .map(|(p, _)| glam::Vec3::from_array(*p))
        .sum::<glam::Vec3>()
        / 24.;
    assert!((middle - glam::Vec3::new(0.5, 0.5, -0.5)).length() < 1e-4);
}

#[test]
fn the_volume_builds_the_nearest_chunks_first_and_follows_the_camera() {
    let mut spec = better_weather();
    spec.eternal_rain = true;
    let mut volume = CloudVolume::new(Arc::new(spec));
    let eye = DVec3::new(-54_461.5, 70., 6_478.5);
    let mut built = Vec::new();
    let first = volume.update(eye, 0., 0., 108);
    assert!(first.reset && first.built.is_empty());
    // The anchor is the chunk over the camera: the origin is within a chunk of it.
    assert!(first.origin[0].abs() <= 32. && first.origin[2].abs() <= 32.);
    assert_eq!(first.origin[1], 38.);
    let started = std::time::Instant::now();
    while built.len() < 9 && started.elapsed() < std::time::Duration::from_secs(20) {
        let changes = volume.update(eye, 0., 0., 108);
        assert!(!changes.reset);
        built.extend(changes.built);
        std::thread::yield_now();
    }
    assert!(built.len() >= 9, "the worker built {}", built.len());
    let center = ((eye.x / 32.).floor() as i32, (eye.z / 32.).floor() as i32);
    assert_eq!(built[0].0, center, "the chunk over the camera comes first");
    for (key, middle, cells) in &built[..9] {
        assert_eq!(
            *middle,
            [
                ((key.0 - center.0) * 16 + 8) as f32,
                ((key.1 - center.1) * 16 + 8) as f32
            ]
        );
        assert!((key.0 - center.0).abs() <= 1 && (key.1 - center.1).abs() <= 1);
        // Placed from the anchor, which is the centre: within a chunk either way.
        for cell in cells {
            assert!((-16.1..32.).contains(&cell.position[0]));
            assert!((-16.1..32.).contains(&cell.position[2]));
        }
    }
    // As the clouds drift the origin moves with them, and the camera's chunk in their
    // place changes; far enough, the built chunks behind are dropped.
    let later = volume.update(eye, 500., 0., 108);
    assert!((later.origin[2] - first.origin[2] - 16.).abs() < 1e-3);
    let far = volume.update(eye + DVec3::X * 32. * 40., 0., 0., 108);
    assert!(!far.reset && far.dropped.len() >= 9);
    // Very far, a float no longer holds a cell's place: everything starts again there.
    let moved = volume.update(eye + DVec3::X * 32. * 500., 0., 0., 108);
    assert!(moved.reset);
}

#[test]
fn precipitation_is_sheets_where_it_rains_and_rings_on_water() {
    let mut terrain = crate::weather::test_world();
    // A pond in the floor.
    for x in 4..8 {
        for z in 4..8 {
            terrain.set_remote_block(IVec3::new(x, 64, z), crate::block::WATER_STILL, 0);
        }
    }
    let viewer = DVec3::new(8.5, 66.62, 8.5);
    let dry = precipitation(&field(0.), &terrain, viewer, true);
    assert!(dry.vertices.is_empty(), "no front is over the origin");
    let mut spec = better_weather();
    spec.eternal_rain = true;
    let storm = WeatherField {
        spec: Arc::new(spec),
        time: 3.,
        storm: 0.,
        height: CLOUD_HEIGHT,
    };
    let mesh = precipitation(&storm, &terrain, viewer, true);
    let sheets: Vec<_> = mesh
        .vertices
        .chunks(4)
        .filter(|q| q[0].mode != 2.)
        .collect();
    let rings: Vec<_> = mesh
        .vertices
        .chunks(4)
        .filter(|q| q[0].mode == 2.)
        .collect();
    // Every column within ten blocks that is loaded, and every fourth one beyond.
    assert!(sheets.len() >= 21 * 21, "{}", sheets.len());
    assert_eq!(rings.len(), 16);
    let top = (CLOUD_HEIGHT + 8) as f32 - viewer.y as f32;
    for sheet in &sheets {
        // From the ground to the clouds, a block wide, facing the camera.
        assert!((sheet[1].position[1] - top).abs() < 1e-3);
        assert!((sheet[0].position[1] - (65. - viewer.y as f32)).abs() < 1e-3);
        let across =
            glam::Vec3::from_array(sheet[0].position) - glam::Vec3::from_array(sheet[3].position);
        assert!((across.length() - 1.).abs() < 1e-3);
        let middle = (glam::Vec3::from_array(sheet[0].position)
            + glam::Vec3::from_array(sheet[3].position))
            / 2.;
        assert!(across.dot(glam::Vec3::new(middle.x, 0., middle.z)).abs() < 1e-3);
        // A quarter of the rain's picture across, and a sixteenth of it a block up.
        assert!((sheet[3].uv[0] - sheet[0].uv[0] - 0.25).abs() < 1e-6);
        assert!(
            (sheet[1].uv[1] - sheet[0].uv[1] - (CLOUD_HEIGHT + 8 - 65) as f32 * 0.0625).abs()
                < 1e-4
        );
        assert_eq!((sheet[0].shade, sheet[0].mode), (1., 0.));
    }
    for ring in &rings {
        // Flat on the water, a block square, on one of the six frames.
        assert!(
            ring.iter()
                .all(|v| (v.position[1] - (65. - viewer.y as f32)).abs() < 1e-3)
        );
        assert!([137, 138, 139, 141, 142, 143].contains(&ring[0].tile));
        assert!(ring[0].shade > 0. && ring[0].shade <= 1.);
    }
    // Without the frames the mod draws no rings; in the Nether, nothing.
    let mut spec = (*storm.spec).clone();
    spec.circle_tiles = None;
    let plain = WeatherField {
        spec: Arc::new(spec),
        time: 3.,
        storm: 0.,
        height: CLOUD_HEIGHT,
    };
    assert_eq!(
        precipitation(&plain, &terrain, viewer, true).vertices.len(),
        sheets.len() * 4
    );
    terrain.lighting.dimension = -1;
    assert!(
        precipitation(&storm, &terrain, viewer, true)
            .vertices
            .is_empty()
    );
}

#[test]
#[ignore = "prints how much of the world the stock maps rain on"]
fn how_much_it_rains() {
    for (name, frequent, storm) in [
        ("stock", false, 0.),
        ("frequent", true, 0.),
        ("half a storm", false, 0.5),
        ("a storm", false, 1.),
    ] {
        let mut spec = better_weather();
        spec.frequent_rain = frequent;
        let field = WeatherField {
            spec: Arc::new(spec),
            time: 0.,
            storm,
            height: CLOUD_HEIGHT,
        };
        let (mut wet, mut front, mut cloud, mut all) = (0, 0, 0, 0);
        for x in (-20000..20000).step_by(16) {
            for z in (-20000..20000).step_by(16) {
                all += 1;
                wet += usize::from(field.raining_over(x, z));
                let f = field.sample_front(x, z, 0.1);
                front += usize::from(f >= 0.2);
                cloud += usize::from(
                    (0..32)
                        .any(|y| field.cloud_density(x, y * 2, z, f) > WeatherField::coverage(f)),
                );
            }
        }
        println!(
            "{name}: rain {:.2}%, front>=0.2 {:.2}%, cloud overhead {:.2}%",
            wet as f64 * 100. / all as f64,
            front as f64 * 100. / all as f64,
            cloud as f64 * 100. / all as f64
        );
    }
}

/// The original's rain came and went by its own maps alone, which rain on a twenty-fifth
/// of the world: on a server that was raining there was, nearly everywhere, none to see.
/// Here the world's own rain lays a front over everything.
#[test]
fn the_worlds_rain_brings_a_front_everywhere() {
    let share = |storm: f32| {
        let field = WeatherField {
            spec: Arc::new(better_weather()),
            time: 0.,
            storm,
            height: CLOUD_HEIGHT,
        };
        let mut wet = 0;
        for x in (-4000..4000).step_by(16) {
            for z in (-4000..4000).step_by(16) {
                wet += usize::from(field.raining_over(x, z));
            }
        }
        wet as f32 / 250_000.
    };
    let (fair, rising, storm) = (share(0.), share(0.5), share(1.));
    // Fair weather keeps the original's few fronts; a storm rains under the thicker
    // clouds, which is much of the sky and not all of it.
    assert!(fair < 0.1, "{fair}");
    assert!(rising > fair && storm > rising, "{fair} {rising} {storm}");
    assert!((0.3..0.9).contains(&storm), "{storm}");
    // The front is never less than the world's rain, and the maps' own where that is more.
    let field = WeatherField {
        spec: Arc::new(better_weather()),
        time: 0.,
        storm: 0.5,
        height: CLOUD_HEIGHT,
    };
    assert_eq!(field.sample_front(0, 0, 0.1), 0.5);
    assert_eq!(field.sample_front(-17, 250, 0.2), 0.5);
    // Under a storm there is far more cloud, and it is darker: built for the storm.
    let calm = field_cells(0.);
    let stormy = field_cells(1.);
    assert!(
        stormy.len() > calm.len() * 2,
        "{} {}",
        calm.len(),
        stormy.len()
    );
}

fn field_cells(storm: f32) -> Vec<CloudCell> {
    let field = WeatherField {
        spec: Arc::new(better_weather()),
        time: 0.,
        storm,
        height: CLOUD_HEIGHT,
    };
    (0..6).flat_map(|x| cloud_chunk(&field, x, 5)).collect()
}

#[test]
fn the_clouds_are_built_again_as_the_worlds_rain_changes() {
    let mut volume = CloudVolume::new(Arc::new(better_weather()));
    let eye = DVec3::new(8., 70., 8.);
    let wait = |volume: &mut CloudVolume, storm: f32, count: usize| {
        let mut built = Vec::new();
        let started = std::time::Instant::now();
        while built.len() < count && started.elapsed() < std::time::Duration::from_secs(20) {
            let changes = volume.update(eye, 0., storm, 108);
            assert!(changes.dropped.is_empty());
            built.extend(changes.built);
            std::thread::yield_now();
        }
        assert!(built.len() >= count, "the worker built {}", built.len());
        built
    };
    let first = volume.update(eye, 0., 0., 108);
    assert!(first.reset);
    let calm = wait(&mut volume, 0., 5);
    // The same chunks again, nearest first, once the rain has risen a step; a change
    // smaller than a step builds nothing.
    let stormy = wait(&mut volume, 1., 5);
    assert_eq!(calm[0].0, stormy[0].0);
    let cells = |built: &[BuiltChunk]| built.iter().map(|chunk| chunk.2.len()).sum::<usize>();
    assert!(cells(&stormy) > cells(&calm));
    // Nothing is reset for it: a chunk is drawn as it was until its new cells come.
    assert!(!volume.update(eye, 0., 1., 108).reset);
}

#[test]
fn a_change_of_look_keeps_the_clouds_that_are_built() {
    // The sunset's colour, the fog, the dark, the front's strength and the height are not
    // in the cells; the maps, the drift and the tile are.
    let spec = better_weather();
    let look = WeatherSpec {
        sunset_glow: 0.,
        rain_fog: 0.75,
        rain_darkness: 0.75,
        storm_front: 1.,
        cloud_height: Some(200),
        circle_tiles: None,
        ..spec.clone()
    };
    assert!(spec.same_clouds(&look) && look.same_clouds(&spec));
    for other in [
        WeatherSpec {
            clouds_speed: 0.002,
            ..spec.clone()
        },
        WeatherSpec {
            eternal_rain: true,
            ..spec.clone()
        },
        WeatherSpec {
            frequent_rain: true,
            ..spec.clone()
        },
        WeatherSpec {
            cloud_tile: 141,
            ..spec.clone()
        },
        WeatherSpec {
            vanilla_clouds: Some(map("vanilla_clouds.png", true)),
            ..spec.clone()
        },
        WeatherSpec {
            variation: spec.main_shape.clone(),
            ..spec.clone()
        },
    ] {
        assert!(!spec.same_clouds(&other));
    }
    // A volume that takes the new look goes on from where it was: nothing is reset, and
    // the chunks it had built are not built again.
    let mut volume = CloudVolume::new(Arc::new(spec));
    let eye = DVec3::new(8., 70., 8.);
    let wait = |volume: &mut CloudVolume, count: usize| {
        let mut built = Vec::new();
        let started = std::time::Instant::now();
        while built.len() < count && started.elapsed() < std::time::Duration::from_secs(20) {
            let changes = volume.update(eye, 0., 0., 108);
            assert!(!changes.reset && changes.dropped.is_empty());
            built.extend(changes.built.into_iter().map(|chunk| chunk.0));
            std::thread::yield_now();
        }
        assert!(built.len() >= count, "the worker built {}", built.len());
        built
    };
    assert!(volume.update(eye, 0., 0., 108).reset);
    let before = wait(&mut volume, 5);
    volume.restyle(Arc::new(WeatherSpec {
        sunset_glow: 0.,
        ..better_weather()
    }));
    assert_eq!(volume.spec().sunset_glow, 0.);
    let after = wait(&mut volume, 5);
    assert!(after.iter().all(|key| !before.contains(key)), "{after:?}");
}

#[test]
fn snow_falls_where_the_biome_is_cold() {
    // A cold place and a warm one, by the game's own climate.
    let climate = crate::terrain::Terrain::empty();
    let find = |cold: bool| {
        (0..4000)
            .map(|i| (i * 16 + 8, 8))
            .find(|(x, z)| {
                snows(&climate, *x, *z) == cold
                    && (cold || crate::weather::rainy_column(&climate, *x, *z))
            })
            .expect("the climate has both")
    };
    let storm = |x: i32, z: i32| {
        let mut terrain = crate::terrain::Terrain::empty();
        let mut chunk = crate::chunk::Chunk::new();
        for dx in 0..16 {
            for dz in 0..16 {
                Arc::make_mut(&mut chunk).set_block(IVec3::new(dx, 64, dz), 1, 0);
            }
        }
        terrain.chunks.insert((x >> 4, z >> 4), chunk);
        let mut spec = better_weather();
        spec.eternal_rain = true;
        let field = WeatherField {
            spec: Arc::new(spec),
            time: 0.,
            storm: 0.,
            height: CLOUD_HEIGHT,
        };
        let viewer = DVec3::new(f64::from(x) + 0.5, 66.62, f64::from(z) + 0.5);
        (
            precipitation(&field, &terrain, viewer, true),
            field,
            terrain,
        )
    };
    let (x, z) = find(true);
    let (snow, field, terrain) = storm(x, z);
    assert!(!snow.vertices.is_empty());
    // Every sheet over the cold chunk's own columns is snow's, drawn from the snow's
    // picture and scrolling at its slower pace; and snow is not rain to the ear.
    let own: Vec<_> = snow
        .vertices
        .chunks(4)
        .filter(|quad| snows(&terrain, x, z) && quad[0].mode == 1.)
        .collect();
    assert!(own.len() >= 100, "{}", own.len());
    assert_eq!(
        field.rain_density(&terrain, DVec3::new(f64::from(x), 65., f64::from(z)), false),
        0.
    );
    assert!(field.rain_density(&terrain, DVec3::new(f64::from(x), 65., f64::from(z)), true) > 0.);
    let (x, z) = find(false);
    let (rain, ..) = storm(x, z);
    assert!(rain.vertices.chunks(4).any(|quad| quad[0].mode == 0.));
}

#[test]
#[ignore = "prints cloud cover and rain for fronts of each strength"]
fn cover_by_front() {
    let field = field(0.);
    for step in 0..=10 {
        let front = step as f32 / 10.;
        let (mut wet, mut cloud, mut all) = (0, 0, 0);
        for x in (-8000..8000).step_by(16) {
            for z in (-8000..8000).step_by(16) {
                all += 1;
                wet += usize::from(
                    front >= 0.2
                        && field.cloud_density(x, 7, z, front) > WeatherField::coverage(front),
                );
                cloud += usize::from((0..32).any(|y| {
                    field.cloud_density(x, y * 2, z, front) > WeatherField::coverage(front)
                }));
            }
        }
        println!(
            "front {front}: rain {:.1}%, cloud overhead {:.1}%",
            wet as f64 * 100. / all as f64,
            cloud as f64 * 100. / all as f64
        );
    }
}

/// The world's rain need not close the sky: the mod says how strong a front it brings.
#[test]
fn a_weak_storm_front_leaves_gaps_in_the_clouds() {
    let spec = better_weather();
    // Whole by the time the world's rain is half come on, and never past the mod's limit.
    assert_eq!(spec.front_of(0.), 0.);
    assert_eq!(spec.front_of(0.25), 0.125);
    assert_eq!(spec.front_of(0.5), 0.25);
    assert_eq!(spec.front_of(1.), 0.25);
    assert_eq!(spec.front_of(7.), 0.25);
    let field = WeatherField {
        storm: spec.front_of(1.),
        height: CLOUD_HEIGHT,
        spec: Arc::new(spec),
        time: 0.,
    };
    let (mut wet, mut cloud, mut all) = (0, 0, 0);
    for x in (-4000..4000).step_by(16) {
        for z in (-4000..4000).step_by(16) {
            all += 1;
            wet += usize::from(field.raining_over(x, z));
            let front = field.sample_front(x, z, 0.1);
            cloud +=
                usize::from((0..32).any(|y| {
                    field.cloud_density(x, y * 2, z, front) > WeatherField::coverage(front)
                }));
        }
    }
    let (wet, cloud) = (wet as f32 / all as f32, cloud as f32 / all as f32);
    // About a third of the land is rained on and about a third of the sky is open.
    assert!((0.3..0.45).contains(&wet), "{wet}");
    assert!((0.55..0.75).contains(&cloud), "{cloud}");
}

/// The clouds' floor is where the mod or the player's Cloud Height setting puts it: the
/// clouds, the top of the rain and what counts as inside a cloud all move with it.
#[test]
fn the_weather_follows_the_height_of_the_clouds() {
    let terrain = crate::weather::test_world();
    let mut spec = better_weather();
    spec.eternal_rain = true;
    let at = |height: i32| WeatherField {
        spec: Arc::new(spec.clone()),
        time: 0.,
        storm: 0.,
        height,
    };
    let (low, high) = (at(CLOUD_HEIGHT), at(200));
    // Rain falls from eight blocks above the floor, wherever that is.
    assert!(!low.raining(&terrain, 8, 150, 8));
    assert!(high.raining(&terrain, 8, 150, 8));
    assert!(!high.raining(&terrain, 8, 209, 8));
    let viewer = DVec3::new(8.5, 66.62, 8.5);
    let top = |field: &WeatherField| {
        precipitation(field, &terrain, viewer, true)
            .vertices
            .iter()
            .filter(|v| v.mode == 0.)
            .map(|v| v.position[1])
            .fold(f32::MIN, f32::max)
    };
    assert!((top(&low) - (116. - viewer.y as f32)).abs() < 1e-3);
    assert!((top(&high) - (208. - viewer.y as f32)).abs() < 1e-3);
    // The same clouds, 92 blocks higher: a place inside one is inside it there.
    let inside = (0..64)
        .map(|y| DVec3::new(8., f64::from(CLOUD_HEIGHT + y), 8.))
        .find(|place| low.in_cloud(&terrain, *place) == 1.)
        .expect("a storm has cloud over the origin");
    assert_eq!(high.in_cloud(&terrain, inside + DVec3::Y * 92.), 1.);
    assert_eq!(low.in_cloud(&terrain, inside + DVec3::Y * 92.), 0.);
    // The volume's cells do not change with it: only where they are drawn from.
    let mut volume = CloudVolume::new(Arc::new(spec.clone()));
    let eye = DVec3::new(8., 70., 8.);
    assert_eq!(volume.update(eye, 0., 0., CLOUD_HEIGHT).origin[1], 38.);
    let moved = volume.update(eye, 0., 0., 200);
    assert_eq!(moved.origin[1], 130.);
    assert!(!moved.reset && moved.dropped.is_empty());
}
