use super::*;
use crate::block;

const SIDE: u32 = 64;

/// A request for a small picture about the origin, with every shading off: what is drawn
/// is each block's own colour in full light.
fn plain() -> MapRequest {
    MapRequest {
        texture: 1,
        side: SIDE,
        center: [0, 64, 0],
        radius: 2,
        cave: false,
        pack: false,
        background: None,
        lighting: 3,
        undulate: false,
        depth: false,
        transparency: true,
        environment: false,
        omit_height: true,
        hide_snow: false,
        slime: false,
        light_angle: -45.,
    }
}

/// Chunks about the origin, each column built by `column(x, z)`: its blocks from y 0 up.
fn terrain(radius: i32, column: impl Fn(i32, i32) -> Vec<u8>) -> Terrain {
    let mut terrain = Terrain::empty();
    for cx in -radius..=radius {
        for cz in -radius..=radius {
            let mut chunk = Chunk::new();
            let blocks = Arc::make_mut(&mut chunk);
            for x in 0..16 {
                for z in 0..16 {
                    let stack = column(cx * 16 + x, cz * 16 + z);
                    for (y, id) in stack.iter().enumerate() {
                        let at = glam::IVec3::new(x, y as i32, z);
                        blocks.set_block(at, *id, 0);
                        if crate::lighting::properties(*id).opacity != 0 {
                            for below in 0..=y as i32 {
                                blocks.set_sky_light(glam::IVec3::new(x, below, z), 0);
                            }
                        }
                    }
                }
            }
            terrain.chunks.insert((cx, cz), chunk);
        }
    }
    terrain
}

fn picture(terrain: &Terrain, request: &MapRequest) -> Vec<u8> {
    draw(
        terrain,
        Some(1),
        request,
        &mut Biomes::default(),
        None,
        &AtomicBool::new(false),
    )
    .unwrap()
}

/// The texel of the block at `x`, `z`.
fn texel(rgba: &[u8], request: &MapRequest, x: i32, z: i32) -> [u8; 4] {
    let half = request.side as i32 / 2;
    let (tx, tz) = (half + x - request.center[0], half + z - request.center[2]);
    let at = ((tz * request.side as i32 + tx) * 4) as usize;
    rgba[at..at + 4].try_into().unwrap()
}

fn bytes(rgb: u32) -> [u8; 3] {
    crate::biome::rgb(rgb).map(byte)
}

fn flat(top: u8) -> impl Fn(i32, i32) -> Vec<u8> {
    move |_, _| {
        let mut stack = vec![block::STONE; 60];
        stack.push(top);
        stack
    }
}

#[test]
fn blocks_have_the_originals_colours() {
    // BlockColor's table: stone, grass without its biome, sand, and wool by its metadata.
    for (id, color) in [
        (block::STONE, 0x686868),
        (block::GRASS, 0x74B44A),
        (block::SAND, 0xDDD7A0),
        (block::SNOW, 0xEBEFEF),
    ] {
        let rgba = picture(&terrain(1, flat(id)), &plain());
        let [r, g, b] = bytes(color);
        assert_eq!(texel(&rgba, &plain(), 3, -5), [r, g, b, 255], "block {id}");
    }
    assert_eq!(block_color(35, 14).rgb, crate::biome::rgb(0xA32C28));
    // A block with no entry for its metadata takes metadata 0's; one with none is not drawn.
    assert_eq!(block_color(1, 7).rgb, block_color(1, 0).rgb);
    assert_eq!(block_color(200, 0).alpha, 0.);
    assert!(palette().metadata[35] && palette().metadata[55] && !palette().metadata[1]);
    assert_eq!(BLOCK_COLORS.len(), 210);
    // generateLightBrightnessTable(2 / 16).
    let lights = light_table();
    assert_eq!((lights[0], lights[15]), (0.125, 1.));
    assert!((lights[7] - ((7. / 15.) / ((8. / 15.) * 3. + 1.) * 0.875 + 0.125)).abs() < 1e-6);
}

#[test]
fn the_picture_is_laid_out_about_its_centre() {
    // One gold block east of the centre and north of it; the centre's own chunk and one out.
    let world = terrain(2, |x, z| {
        let mut stack = vec![block::STONE; 60];
        stack.push(if (x, z) == (5, -3) { 41 } else { block::STONE });
        stack
    });
    let mut request = plain();
    request.center = [2, 64, 1];
    request.radius = 1;
    let rgba = picture(&world, &request);
    let [r, g, b] = bytes(0xFEFB5D);
    assert_eq!(texel(&rgba, &request, 5, -3), [r, g, b, 255]);
    // x runs along a row and z down the rows: the texel is three right and four up.
    let half = SIDE as i32 / 2;
    let at = (((half - 4) * SIDE as i32 + half + 3) * 4) as usize;
    assert_eq!(rgba[at..at + 3], [r, g, b]);
    // Chunks further out than the radius, and chunks that are not loaded, stay clear.
    assert_eq!(texel(&rgba, &request, 31, 0)[3], 255);
    assert_eq!(texel(&rgba, &request, 32, 0), [0; 4]);
    assert_eq!(texel(&rgba, &request, -17, 0), [0; 4]);
    request.radius = 4;
    let rgba = picture(&world, &request);
    assert_eq!(texel(&rgba, &request, -17, 0)[3], 255);
}

#[test]
fn see_through_blocks_show_what_is_under_them() {
    let sand = block_color(block::SAND, 0);
    let water = block_color(block::WATER_STILL, 0);
    let stack = |depth: usize| {
        move |_: i32, _: i32| {
            let mut stack = vec![block::SAND; 50];
            stack.extend(std::iter::repeat_n(block::WATER_STILL, depth));
            stack
        }
    };
    // Sand laid down first, then the water over it by its alpha.
    let over = |under: [f32; 3], top: BlockColor| -> [u8; 3] {
        std::array::from_fn(|i| byte(under[i] + (top.rgb[i] - under[i]) * top.alpha))
    };
    let request = plain();
    let one = texel(&picture(&terrain(1, stack(1)), &request), &request, 0, 0);
    assert_eq!(one[..3], over(sand.rgb, water));
    assert_eq!(one[3], 255);
    // Water under water adds nothing: ten deep is as one.
    let deep = texel(&picture(&terrain(1, stack(10)), &request), &request, 0, 0);
    assert_eq!(deep, one);
    // With Transparency off the water is all there is.
    let mut opaque = plain();
    opaque.transparency = false;
    let solid = texel(&picture(&terrain(1, stack(3)), &opaque), &opaque, 0, 0);
    assert_eq!(solid[..3], water.rgb.map(byte));
    // A torch is drawn over what it stands on only a little; a block the table lacks, and
    // hidden snow, not at all.
    let on_stone = |top: u8, hide_snow: bool| {
        let mut request = plain();
        request.hide_snow = hide_snow;
        // The column is read from the top: no block here stops light above the stone.
        request.omit_height = false;
        texel(&picture(&terrain(1, flat(top)), &request), &request, 0, 0)
    };
    let stone = block_color(block::STONE, 0).rgb.map(byte);
    assert_eq!(on_stone(200, false)[..3], stone);
    assert_eq!(on_stone(block::SNOW, true)[..3], stone);
    assert_ne!(on_stone(block::SNOW, false)[..3], stone);
    assert_ne!(on_stone(block::TORCH, false)[..3], stone);
    // Omit Height Calc reads each column from just above its highest block that stops
    // light: it sees a torch standing there, and misses a glass roof higher up.
    let mut quick = plain();
    quick.omit_height = true;
    let torch = terrain(1, flat(block::TORCH));
    assert_eq!(
        texel(&picture(&torch, &quick), &quick, 0, 0),
        on_stone(block::TORCH, false)
    );
    let roofed = terrain(1, |_, _| {
        let mut stack = vec![block::STONE; 60];
        stack.extend([block::AIR, block::AIR, block::GLASS]);
        stack
    });
    assert_eq!(texel(&picture(&roofed, &quick), &quick, 0, 0)[..3], stone);
    quick.omit_height = false;
    assert_ne!(texel(&picture(&roofed, &quick), &quick, 0, 0)[..3], stone);
}

#[test]
fn light_height_and_slopes_shade_the_picture() {
    let mut request = plain();
    let world = terrain(1, flat(block::STONE));
    let stone = block_color(block::STONE, 0).rgb;
    // Lighting: the sky's light above the block, less what the hour takes.
    request.lighting = 0;
    let day = texel(&picture(&world, &request), &request, 0, 0);
    assert_eq!(day[..3], stone.map(byte));
    let mut dusk = terrain(1, flat(block::STONE));
    dusk.lighting.sky_subtracted = 11;
    let night = texel(&picture(&dusk, &request), &request, 0, 0);
    assert_eq!(night[..3], stone.map(|c| byte(c * light_table()[4])));
    request.lighting = 1;
    assert_eq!(texel(&picture(&dusk, &request), &request, 0, 0), day);
    request.lighting = 2;
    assert_eq!(texel(&picture(&world, &request), &request, 0, 0), night);

    // Terrain Depth: ground above the player is lighter, ground below darker.
    let mut depth = plain();
    depth.depth = true;
    depth.center = [0, 61, 0];
    let level = texel(&picture(&world, &depth), &depth, 0, 0);
    assert_eq!(level[..3], stone.map(byte));
    depth.center[1] = 41;
    let above = texel(&picture(&world, &depth), &depth, 0, 0);
    let amount = ((20_f64 * 0.125 + 1.).log10() as f32) * 0.6;
    assert_eq!(above[..3], stone.map(|c| byte(c + amount * (1. - c))));
    depth.center[1] = 81;
    let below = texel(&picture(&world, &depth), &depth, 0, 0);
    assert_eq!(below[..3], stone.map(|c| byte(c - amount * c)));

    // Terrain Undulate: a slope that rises to the east is lit on one side of the light and
    // shaded on the other, and flat ground is left alone.
    let ramp = terrain(1, |x, _| vec![block::STONE; (60 + x.clamp(-8, 8)) as usize]);
    let mut slope = plain();
    slope.undulate = true;
    slope.light_angle = 90.;
    let lit = texel(&picture(&ramp, &slope), &slope, 2, 0);
    // The western neighbour is one lower and the eastern one higher: (west - east) * sin.
    let factor = 1. + (-2_f32).clamp(-4., 3.) * 0.14142136 * 0.8;
    assert_eq!(lit[..3], stone.map(|c| byte(c * factor)));
    slope.light_angle = -90.;
    let shaded = texel(&picture(&ramp, &slope), &slope, 2, 0);
    assert!(shaded[0] > lit[0]);
    assert_eq!(
        texel(&picture(&ramp, &slope), &slope, 12, 0)[..3],
        stone.map(byte)
    );
    // A neighbour that is not loaded is as low as an empty chunk: the edge is lit hard.
    slope.light_angle = 90.;
    let edge = texel(&picture(&ramp, &slope), &slope, -16, 0);
    assert_eq!(
        edge[..3],
        stone.map(|c| byte(c * (1. - 4. * 0.14142136 * 0.8)))
    );
}

#[test]
fn grass_takes_the_biomes_colour_and_slime_chunks_their_tint() {
    let world = terrain(1, flat(block::GRASS));
    let mut request = plain();
    request.environment = true;
    let rgba = picture(&world, &request);
    // ColorizerGrass by the climate at the column, at 0.6 of the light.
    let (temperature, humidity) = world.lighting.climate.at(4, 9);
    let grass = world.lighting.colors.color(false, temperature, humidity);
    assert_eq!(
        texel(&rgba, &request, 4, 9)[..3],
        grass.map(|c| byte(c * 0.6))
    );
    // Pine and birch leaves have their own.
    let leaves = |metadata: u8| {
        let mut world = terrain(0, flat(block::LEAVES));
        let chunk = Arc::make_mut(world.chunks.get_mut(&(0, 0)).unwrap());
        chunk.set_block(glam::IVec3::new(0, 60, 0), block::LEAVES, metadata);
        let mut request = request;
        request.transparency = false;
        request.radius = 0;
        texel(&picture(&world, &request), &request, 0, 0)
    };
    assert_eq!(
        leaves(1)[..3],
        crate::biome::rgb(0x619961).map(|c| byte(c * 0.5))
    );
    assert_eq!(
        leaves(2)[..3],
        crate::biome::rgb(0x80A755).map(|c| byte(c * 0.5))
    );

    // Slime chunks, where the seed is known: redder, in the overworld's surface map only.
    let mut slime = plain();
    slime.slime = true;
    slime.radius = 8;
    let wide = terrain(8, flat(block::STONE));
    let (cx, cz) = (-8..=8)
        .flat_map(|x| (-8..=8).map(move |z| (x, z)))
        .find(|&(x, z)| crate::world_mobs::slime_chunk(1, x, z))
        .expect("a slime chunk near the origin");
    let mut around = slime;
    around.center = [cx * 16 + 8, 64, cz * 16 + 8];
    let rgba = picture(&wide, &around);
    let stone = block_color(block::STONE, 0).rgb;
    let tinted = [
        byte((f64::from(stone[0]) * 1.2) as f32),
        byte((f64::from(stone[1]) * 0.5) as f32),
        byte((f64::from(stone[2]) * 0.5) as f32),
    ];
    assert_eq!(texel(&rgba, &around, cx * 16 + 8, cz * 16 + 8)[..3], tinted);
    let unknown = draw(
        &wide,
        None,
        &around,
        &mut Biomes::default(),
        None,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(
        texel(&unknown, &around, cx * 16 + 8, cz * 16 + 8)[..3],
        stone.map(byte)
    );
}

#[test]
fn the_cave_view_shows_open_space_about_the_player() {
    // Solid rock with a lit room from y 30 to 34 in one column.
    let mut world = terrain(0, |_, _| vec![block::STONE; 100]);
    {
        let chunk = Arc::make_mut(world.chunks.get_mut(&(0, 0)).unwrap());
        for y in 30..35 {
            let at = glam::IVec3::new(4, y, 4);
            chunk.set_block(at, block::AIR, 0);
            chunk.set_block_light(at, 14);
        }
        // A dark hole is not open space.
        chunk.set_block(glam::IVec3::new(9, 32, 9), block::AIR, 0);
    }
    let mut request = plain();
    request.cave = true;
    request.radius = 0;
    request.center = [4, 32, 4];
    let rgba = picture(&world, &request);
    assert_eq!(texel(&rgba, &request, 0, 0), [0, byte(0.8), 0, 255]);
    assert_eq!(texel(&rgba, &request, 9, 9), [0, byte(0.8), 0, 255]);
    // Levels 32, 31, 30 below and 33, 34 above are open: the nearest count for most.
    let weights = cave_weights();
    assert!((weights.iter().sum::<f32>() - 0.3).abs() < 1e-6);
    let open = weights[0] * 2. + weights[1] * 2. + weights[2];
    assert_eq!(texel(&rgba, &request, 4, 4), [0, byte(0.8 - open), 0, 255]);
    // Near the top of the world everything about the player is open: the lit air under
    // them, and the sky over the top of the overworld. The Nether has no sky to count.
    request.center = [4, 126, 4];
    let high = picture(&world, &request);
    // Summed as the drawing sums them: below and above for each level out.
    let both = weights
        .iter()
        .fold(0_f32, |open, weight| open + weight + weight);
    assert!((both - 0.6).abs() < 1e-6);
    assert_eq!(texel(&high, &request, 0, 0), [0, byte(0.8 - both), 0, 255]);
    world.lighting.dimension = -1;
    let nether = picture(&world, &request);
    let below = weights
        .iter()
        .enumerate()
        .fold(0_f32, |open, (level, weight)| {
            open + weight + if level == 0 { *weight } else { 0. }
        });
    assert_eq!(
        texel(&nether, &request, 0, 0),
        [0, byte(0.8 - below), 0, 255]
    );
}

#[test]
fn pictures_are_drawn_on_a_worker_one_a_texture() {
    let world = terrain(1, flat(block::STONE));
    let mut maps = Maps::default();
    maps.start(&world, None, None, plain());
    // A second picture for the same texture waits for the first.
    maps.start(&world, None, None, plain());
    let mut other = plain();
    other.texture = 2;
    other.center = [5, 64, -7];
    maps.start(&world, None, None, other);
    let mut pictures = Vec::new();
    for _ in 0..500 {
        pictures.extend(maps.finished());
        if pictures.len() == 2 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    pictures.sort_by_key(|picture| picture.texture);
    assert_eq!(pictures.len(), 2);
    assert_eq!((pictures[0].texture, pictures[0].center), (1, [0, 0]));
    assert_eq!((pictures[1].texture, pictures[1].center), (2, [5, -7]));
    assert_eq!(pictures[0].rgba.len(), (SIDE * SIDE * 4) as usize);
    assert_eq!(pictures[0].rgba, picture(&world, &plain()));
    assert!(maps.finished().is_empty());
    // A picture given up is named, so that its map is not left waiting.
    maps.start(&world, None, None, plain());
    assert_eq!(maps.cancel(), [1]);
    assert!(maps.finished().is_empty());
    // A drawing that is told to stop draws nothing.
    let stopped = draw(
        &world,
        None,
        &plain(),
        &mut Biomes::default(),
        None,
        &AtomicBool::new(true),
    );
    assert!(stopped.is_none());
}
