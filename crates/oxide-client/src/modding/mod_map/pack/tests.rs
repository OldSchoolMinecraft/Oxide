use super::*;

/// The colour of the column at `x`, 0, of a map with no shading but what `change` turns on.
fn sample(
    terrain: &Terrain,
    tiles: Option<&TileColors>,
    x: i32,
    change: impl Fn(&mut MapRequest),
) -> Option<[f32; 3]> {
    let mut request = request();
    change(&mut request);
    let look = Look {
        terrain,
        request: &request,
        tiles,
    };
    look.surface(IVec2::new(x, 0), |pos| {
        column(terrain, pos).and_then(|(_, blocks)| top(blocks, !request.hide_snow))
    })
}

fn request() -> MapRequest {
    MapRequest {
        texture: 1,
        side: 64,
        center: [0, 64, 0],
        radius: 2,
        cave: false,
        pack: true,
        background: None,
        lighting: 3,
        undulate: false,
        depth: false,
        transparency: true,
        environment: true,
        omit_height: true,
        hide_snow: false,
        slime: false,
        light_angle: -45.,
    }
}

fn world() -> Terrain {
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), Chunk::new());
    terrain
}

#[test]
fn water_is_darker_as_it_deepens() {
    let mut terrain = world();
    let surface = 64;
    for (x, depth, bed) in [
        (0, 1, block::SAND),
        (1, 6, block::DIRT),
        (2, 12, block::STONE),
    ] {
        terrain.set_remote_block(IVec3::new(x, surface - depth, 0), bed, 0);
        for y in surface - depth + 1..=surface {
            let water = if y == surface {
                block::WATER_MOVING
            } else {
                block::WATER_STILL
            };
            terrain.set_remote_block(IVec3::new(x, y, 0), water, 0);
        }
    }
    let [shallow, middle, deep] =
        std::array::from_fn(|x| sample(&terrain, None, x as i32, |_| {}).unwrap());
    assert_eq!(shallow, SHALLOW_WATER);
    assert!(shallow[2] > middle[2] && middle[2] > deep[2]);
    assert!(deep[2] > deep[1] && deep[1] > deep[0]);
    assert_eq!(
        sample(&terrain, None, 2, |r| r.transparency = false),
        Some(shallow)
    );
}

#[test]
fn ice_is_ice_and_snow_can_be_looked_through() {
    let mut terrain = world();
    let red = TileColors(vec![Some([1., 0., 0.]); 256]);
    for (y, id) in [(63, block::DIRT), (64, block::ICE)] {
        terrain.set_remote_block(IVec3::new(0, y, 0), id, 0);
    }
    for (y, id) in [(64, block::DIRT), (65, block::SNOW)] {
        terrain.set_remote_block(IVec3::new(1, y, 0), id, 0);
    }
    assert_eq!(sample(&terrain, Some(&red), 0, |_| {}), Some(ICE_COLOR));
    assert_eq!(sample(&terrain, None, 1, |_| {}), Some([0.94, 0.96, 0.98]));
    assert_eq!(
        sample(&terrain, None, 1, |r| r.hide_snow = true),
        Some([0.51, 0.36, 0.24])
    );
    // A block takes its tile's colour, and nothing is drawn where no chunk is.
    assert_eq!(
        sample(&terrain, Some(&red), 1, |r| r.hide_snow = true),
        Some([1., 0., 0.])
    );
    assert_eq!(sample(&terrain, None, -1, |_| {}), None);
}

#[test]
fn a_tiles_colour_is_its_average_without_its_clear_part() {
    let mut atlas = image::RgbaImage::new(256, 256);
    for y in 0..16 {
        for x in 0..16 {
            let clear = if x < 8 { 0 } else { 255 };
            atlas.put_pixel(16 + x, y, image::Rgba([255, 0, 51, clear]));
        }
    }
    let tiles = TileColors::from_atlas(&atlas);
    assert_eq!(tiles.0.len(), 256);
    assert_eq!(tiles.0[0], None);
    let [r, g, b] = tiles.0[1].unwrap();
    assert!((r - 1.).abs() < 1e-5 && g == 0. && (b - 0.2).abs() < 1e-5);
}

#[test]
fn the_picture_has_its_background_and_the_nether_its_floor() {
    let mut terrain = world();
    for (y, id) in [(40, block::SAND), (120, block::OBSIDIAN)] {
        terrain.set_remote_block(IVec3::new(0, y, 0), id, 0);
    }
    let picture = |terrain: &Terrain, request: &MapRequest| {
        let mut biomes = Biomes::default();
        let rgba = super::super::draw(
            terrain,
            None,
            request,
            &mut biomes,
            None,
            &AtomicBool::new(false),
        )
        .unwrap();
        // The centre's block, and one of a chunk that is not loaded.
        [(32, 32), (31, 32)].map(|(x, z)| {
            let at = (z * 64 + x) * 4;
            <[u8; 4]>::try_from(&rgba[at..at + 4]).unwrap()
        })
    };
    let mut request = request();
    assert_eq!(picture(&terrain, &request), [[56, 43, 71, 255], [0; 4]]);
    request.background = Some(0x09141A);
    assert_eq!(picture(&terrain, &request)[1], [9, 20, 26, 255]);
    terrain.lighting.dimension = -1;
    assert_eq!(picture(&terrain, &request)[0], [212, 196, 135, 255]);
}
