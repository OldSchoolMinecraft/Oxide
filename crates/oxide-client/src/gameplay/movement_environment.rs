//! Read-only block queries used by Beta player prediction. World/fluid simulation
//! remains the server's responsibility.
use crate::{block, geometry::BoundingBox, registry, terrain::Terrain};
use glam::{DVec3, IVec3};

const SIDES: [IVec3; 4] = [IVec3::NEG_X, IVec3::NEG_Z, IVec3::X, IVec3::Z];

pub fn blocks(bb: BoundingBox) -> impl Iterator<Item = IVec3> {
    let min = bb.min.floor().as_ivec3();
    let max = (bb.max + DVec3::ONE).floor().as_ivec3();
    (min.x..max.x).flat_map(move |x| {
        (min.y.max(0)..max.y.min(128))
            .flat_map(move |y| (min.z..max.z).map(move |z| IVec3::new(x, y, z)))
    })
}

/// Material.water: a mod's liquid made of it swims as water does.
pub fn water(id: u8) -> bool {
    crate::block_update::water(id)
}

/// Material.lava, a mod's lava-like liquid among it.
pub fn lava(id: u8) -> bool {
    crate::block_update::lava(id)
}

pub fn any_liquid(terrain: &Terrain, bb: BoundingBox) -> bool {
    blocks(bb).any(|p| water(terrain.block(p)) || lava(terrain.block(p)))
}

// Vec3D.normalize uses MathHelper.sqrt_double, which returns a float.
fn normalize(v: DVec3) -> DVec3 {
    let length = f64::from(v.length() as f32);
    if length < 1e-4 {
        DVec3::ZERO
    } else {
        v / length
    }
}

fn decay(terrain: &Terrain, pos: IVec3, is_lava: bool) -> Option<i32> {
    let (id, meta) = terrain.block_state(pos);
    (if is_lava { lava(id) } else { water(id) }).then_some(i32::from(if meta >= 8 {
        0
    } else {
        meta
    }))
}

pub(crate) fn flow(terrain: &Terrain, pos: IVec3) -> DVec3 {
    let is_lava = lava(terrain.block(pos));
    let level = decay(terrain, pos, is_lava).unwrap_or(0);
    let mut result = DVec3::ZERO;
    for side in SIDES {
        let neighbor = pos + side;
        let difference = if let Some(other) = decay(terrain, neighbor, is_lava) {
            Some(other - level)
        } else if !registry::block(terrain.block(neighbor)).is_some_and(|b| b.solid) {
            decay(terrain, neighbor - IVec3::Y, is_lava).map(|other| other - (level - 8))
        } else {
            None
        };
        if let Some(difference) = difference {
            result += side.as_dvec3() * f64::from(difference);
        }
    }
    if terrain.block_state(pos).1 >= 8
        && SIDES.iter().any(|side| {
            [pos + *side, pos + *side + IVec3::Y].into_iter().any(|p| {
                let id = terrain.block(p);
                id != block::ICE && block::material::is_opaque_cube(id)
            })
        })
    {
        result = normalize(result) + DVec3::NEG_Y * 6.;
    }
    normalize(result)
}

pub fn water_current(terrain: &Terrain, body: BoundingBox) -> (bool, DVec3) {
    let bb = body
        .inflate(DVec3::new(0., -f64::from(0.4_f32), 0.))
        .inflate(DVec3::splat(-0.001));
    water_current_box(terrain, bb)
}

/// EntityItem overrides the living-entity contraction and uses its full box.
pub fn water_current_box(terrain: &Terrain, bb: BoundingBox) -> (bool, DVec3) {
    let mut wet = false;
    let mut current = DVec3::ZERO;
    for pos in blocks(bb) {
        if water(terrain.block(pos)) {
            // World.handleMaterialAcceleration compares the integer scan ceiling
            // with the fluid surface, rather than using the eye-submersion rule.
            wet = true;
            current += flow(terrain, pos);
        }
    }
    (wet, normalize(current) * 0.014)
}

pub fn in_lava(terrain: &Terrain, body: BoundingBox) -> bool {
    let bb = body.inflate(DVec3::new(
        -f64::from(0.1_f32),
        -f64::from(0.4_f32),
        -f64::from(0.1_f32),
    ));
    blocks(bb).any(|p| lava(terrain.block(p)))
}

pub fn on_ladder(terrain: &Terrain, feet: DVec3) -> bool {
    terrain.block(feet.floor().as_ivec3()) == block::LADDER
}

#[cfg(test)]
mod tests;
