use super::*;
use crate::chunk::{CHUNK_HEIGHT, Chunk};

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

#[test]
fn colours_of_light_leave_the_meshes_alone() {
    let looks = || {
        Looks::new(
            [],
            [
                ((block::TORCH, None), [1., 0.2, 0.2]),
                ((block::TORCH, Some(3)), [0., 0., 1.]),
            ],
        )
        .unwrap()
    };
    // A change from one light to another is still one to hear of.
    assert!(looks().alike((block::TORCH, 1), (block::TORCH, 2)));
    assert!(!looks().alike((block::TORCH, 1), (block::TORCH, 3)));
    let torch = IVec3::new(8, 64, 8);
    let terrain = cave(&[(torch, block::TORCH)]);
    let plain = Mesh::build(&terrain);
    assert!(!set_looks(Some(looks())), "no mesh is out of date");
    let lit = Mesh::build(&terrain);
    assert!(!set_looks(None));
    assert_eq!(
        bytemuck::cast_slice::<_, u8>(&plain.vertices),
        bytemuck::cast_slice::<_, u8>(&lit.vertices)
    );
    assert_eq!(plain.indices, lit.indices);
}
