use super::*;
use crate::chunk::Chunk;

/// Stone ground at 63 with `blocks` on it, over three chunks by three so that light can
/// cross their edges. Dark: the sky gives nothing.
fn cave(blocks: &[(IVec3, u8)]) -> Terrain {
    let mut terrain = Terrain::empty();
    for x in -1..2 {
        for z in -1..2 {
            let mut chunk = Chunk::new();
            let filling = Arc::make_mut(&mut chunk);
            for column in 0..256 {
                for y in 0..CHUNK_HEIGHT as i32 {
                    let at = IVec3::new(column / 16, y, column % 16);
                    filling.set_sky_light(at, 0);
                    if y <= 63 {
                        filling.set_block(at, block::STONE, 0);
                    }
                }
            }
            terrain.chunks.insert((x, z), chunk);
        }
    }
    for (at, id) in blocks {
        terrain.set_remote_block(*at, *id, 0);
    }
    terrain
}

fn red_torches() -> Looks {
    Looks::new([], [((block::TORCH, None), [1., 0.2, 0.2])]).unwrap()
}

#[test]
fn a_colour_spreads_as_the_light_does() {
    let torch = IVec3::new(15, 64, 8);
    // A wall two long beside it, which light goes round.
    let terrain = cave(&[(torch, block::TORCH), (torch + IVec3::X, block::STONE)]);
    let glow = Glow::spread(&red_torches(), &terrain, (0, 0), 64..80).unwrap();
    let cell = |at: IVec3| glow.cells[glow.index(at).unwrap()];
    let close = |a: [f32; 3], level: f32| {
        a.iter()
            .zip([1., 0.2, 0.2])
            .all(|(got, share)| (got - share * level).abs() < 1e-3)
    };
    // A torch gives 14, and each step takes one.
    assert!(close(cell(torch), 14.), "{:?}", cell(torch));
    assert!(close(cell(torch + IVec3::NEG_X * 3), 11.));
    assert!(close(cell(torch + IVec3::new(-2, 1, 2)), 9.));
    // Stone lets none in, and behind it is as far as the way round: over it is two more.
    assert_eq!(cell(torch + IVec3::X), [0.; 3]);
    assert!(close(cell(torch + IVec3::X * 2), 10.));
    // The chunk beside sees the same light: no seam between the two.
    let beside = Glow::spread(&red_torches(), &terrain, (1, 0), 64..80).unwrap();
    for step in 2..8 {
        let at = torch + IVec3::X * step;
        assert_eq!(beside.cells[beside.index(at).unwrap()], cell(at));
    }
    // Out of its reach there is nothing to work out, nor without a light.
    assert!(Glow::spread(&red_torches(), &terrain, (0, 0), 96..112).is_none());
    assert!(Glow::spread(&red_torches(), &cave(&[]), (0, 0), 64..80).is_none());
}

#[test]
fn lights_that_meet_mix_and_the_day_washes_them_out() {
    let (red, blue) = (IVec3::new(4, 64, 8), IVec3::new(10, 64, 8));
    let mut terrain = cave(&[(red, block::TORCH), (blue, block::GLOWSTONE)]);
    let looks = Looks::new(
        [],
        [
            ((block::TORCH, None), [1., 0., 0.]),
            ((block::GLOWSTONE, None), [0., 0., 1.]),
        ],
    )
    .unwrap();
    let glow = Glow::spread(&looks, &terrain, (0, 0), 64..80).unwrap();
    let between = glow.cells[glow.index(IVec3::new(7, 64, 8)).unwrap()];
    assert_eq!(between, [11., 0., 12.]);
    let white = |terrain: &Terrain| {
        let mut vertex = [Vertex {
            #[cfg(debug_assertions)]
            prism: Default::default(),
            position_low: [0.; 3],
            position: [3., 64., 8.],
            uv: [0.; 2],
            tint: [1.; 3],
            shade: 1.,
            mode: 0.,
            tile: 1,
        }];
        glow.tint(terrain, &mut vertex);
        vertex[0].tint
    };
    // By the red torch at night the ground is red; under the open sky by day it is not.
    // (The light is stored with the block, as the game's own spreading leaves it.)
    let [r, g, b] = white(&terrain);
    assert!((r - 1.).abs() < 1e-6 && g < 0.2 && b < 0.9, "{r} {g} {b}");
    for x in 0..16 {
        for z in 0..16 {
            for y in 64..80 {
                Arc::make_mut(terrain.chunks.get_mut(&(0, 0)).unwrap())
                    .set_sky_light(IVec3::new(x, y, z), 15);
            }
        }
    }
    assert_eq!(white(&terrain), [1.; 3]);
}

#[test]
fn a_block_is_drawn_as_its_shape_says() {
    let pos = IVec3::new(5, 64, 5);
    let terrain = cave(&[(pos, block::TORCH)]);
    let slab = ShapeBox {
        low: [0.25, 0., 0.25],
        high: [0.75, 0.5, 0.75],
        tiles: [Some(40), None, Some(41), None, None, None],
    };
    let shape = BlockShape {
        boxes: vec![slab],
        states: [(3, vec![slab, slab])].into(),
    };
    let mut mesh = Mesh::default();
    let mut climate = ColumnClimate::default();
    mesh.shaped_block(&terrain, &mut climate, pos, (block::TORCH, 0), &shape);
    // Its bottom lies on stone and is never seen; the other five faces are.
    assert_eq!(mesh.vertices.len(), 5 * 4);
    let tiles: Vec<u32> = mesh
        .vertices
        .iter()
        .step_by(4)
        .map(Vertex::atlas_tile)
        .collect();
    assert_eq!((tiles[0], tiles[2]), (40, 41));
    let place = |v: &Vertex| Vec3::from(v.position_low);
    let (low, high) = (
        mesh.vertices.iter().map(place).reduce(Vec3::min).unwrap(),
        mesh.vertices.iter().map(place).reduce(Vec3::max).unwrap(),
    );
    assert_eq!(
        (low, high),
        (Vec3::new(0.25, 0., 0.25), Vec3::new(0.75, 0.5, 0.75))
    );
    // The kind with boxes of its own has those.
    let mut mesh = Mesh::default();
    mesh.shaped_block(&terrain, &mut climate, pos, (block::TORCH, 3), &shape);
    assert_eq!(mesh.vertices.len(), 2 * 5 * 4);
    // What is drawn another way is known to be.
    let looks = Looks::new([(block::TORCH, Arc::new(shape))], []).unwrap();
    assert!(looks.alike((block::TORCH, 0), (block::TORCH, 1)));
    assert!(!looks.alike((block::TORCH, 0), (block::TORCH, 3)));
    assert!(!looks.alike((block::TORCH, 0), (block::STONE, 0)));
    assert!(Looks::new([], []).is_none());
}
