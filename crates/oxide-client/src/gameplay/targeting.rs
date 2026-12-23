//! Survival picking: 4 blocks, 3 for entities, nearest visible selection box. Creative mode
//! reaches as far as release 1.6.4's does (`Reach::CREATIVE`).
use crate::geometry::BoundingBox;
use crate::{
    entities::{Entities, Kind},
    terrain::Terrain,
};
use glam::{DVec3, IVec3};
use web_time::Instant;

pub const BLOCK_REACH: f64 = 4.;
pub const ENTITY_REACH: f64 = 3.;
/// How far the player reaches: PlayerController.getBlockReachDistance, and the limit
/// EntityRenderer.getMouseOver puts on entities.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reach {
    pub block: f64,
    pub entity: f64,
}
impl Reach {
    /// Beta: 4 blocks, 3 for entities.
    pub const SURVIVAL: Self = Self {
        block: BLOCK_REACH,
        entity: ENTITY_REACH,
    };
    /// Release 1.6.4's Creative mode: 5 blocks, and entities to 6 (extendedReach).
    pub const CREATIVE: Self = Self {
        block: 5.,
        entity: 6.,
    };
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockHit {
    pub pos: IVec3,
    pub face: u8,
    pub state: (u8, u8),
    pub bounds: BoundingBox,
    pub distance: f64,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    Block(BlockHit),
    Entity(i32),
}

/// Protocol face order: bottom, top, north, south, west, east.
pub fn delta(face: u8) -> IVec3 {
    [
        IVec3::NEG_Y,
        IVec3::Y,
        IVec3::NEG_Z,
        IVec3::Z,
        IVec3::NEG_X,
        IVec3::X,
    ][usize::from(face.min(5))]
}

pub fn ray_box(origin: DVec3, direction: DVec3, bb: BoundingBox, reach: f64) -> Option<(f64, u8)> {
    // Block.collisionRayTrace checks the six planes in X/Y/Z order,
    // including exit faces when the ray starts inside the selection box.
    let mut nearest = None;
    for axis in 0..3 {
        if (direction[axis] * reach).powi(2) < 1.0000000116860974e-7 {
            continue;
        }
        for (plane, face) in [
            (bb.min[axis], [4, 0, 2][axis]),
            (bb.max[axis], [5, 1, 3][axis]),
        ] {
            let distance = (plane - origin[axis]) / direction[axis];
            if !(0. ..=reach).contains(&distance) {
                continue;
            }
            let point = origin + direction * distance;
            if (0..3)
                .filter(|&a| a != axis)
                .all(|a| point[a] >= bb.min[a] && point[a] <= bb.max[a])
                && nearest.is_none_or(|(previous, _)| distance < previous)
            {
                nearest = Some((distance, face));
            }
        }
    }
    nearest
}

#[cfg(test)]
pub fn selection(pos: IVec3, id: u8, meta: u8) -> Option<BoundingBox> {
    crate::shapes::selection(pos, id, meta)
}

pub fn painting_size(title: &str) -> (u16, u16) {
    match title {
        "Pool" | "Courbet" | "Sea" | "Sunset" | "Creebet" => (32, 16),
        "Wanderer" | "Graham" => (16, 32),
        "Match" | "Bust" | "Stage" | "Void" | "SkullAndRoses" => (32, 32),
        "Fighters" => (64, 32),
        "Pointer" | "Pigscene" | "BurningSkull" => (64, 64),
        "Skeleton" | "DonkeyKong" => (64, 48),
        _ => (16, 16),
    }
}
pub fn entity_bounds(kind: &Kind, meta_size: u8, position: DVec3) -> Option<BoundingBox> {
    if let Kind::Painting {
        direction,
        width,
        height,
        ..
    } = kind
    {
        let (w, h) = (f64::from(*width) / 32., f64::from(*height) / 32.);
        let half = if direction.is_multiple_of(2) {
            DVec3::new(w, h, 0.015625)
        } else {
            DVec3::new(0.015625, h, w)
        } - DVec3::splat(f64::from(0.1_f32) / 16.);
        return Some(BoundingBox {
            min: position - half,
            max: position + half,
        });
    }
    let (width, height) = match kind {
        Kind::Player(_) => (0.6, 1.8),
        Kind::Mob(id) => match id {
            48 | 49 | 50 | 51 | 54 | 57 | 61 => (0.6, 1.8),
            52 => (1.4, 0.9),
            53 => (3.6, 10.8),
            55 | 62 => {
                let s = f64::from(meta_size.max(1)) * 0.6;
                (s, s)
            }
            56 => (4., 4.),
            90 => (0.9, 0.9),
            91 | 92 => (0.9, 1.3),
            93 => (0.3, 0.4),
            94 => (0.95, 0.95),
            95 => (0.8, 0.8),
            // The enderman, cave spider, silverfish, mooshroom, snow golem and villager.
            58 => (0.6, 2.9),
            59 => (0.7, 0.5),
            60 => (0.3, 0.7),
            96 => (0.9, 1.3),
            97 => (0.4, 1.8),
            120 => (0.6, 1.8),
            // EntityOcelot, a pet (`pet::CAT`).
            98 => (0.6, 0.8),
            // EntityRabbit, a pet too (`pet::RABBIT`).
            101 => (0.6, 0.7),
            63 => (16., 8.),
            // EntityParrot, another (`pet::PARROT`).
            105 => (0.5, 0.6),
            // The mini ghast, a pet too (`pet::MINI_GHAST`).
            156 => (0.6, 0.9),
            // The Aether's pets: the mini phyg and flying cow, the sheepuff and the aerbunny.
            157 => (0.45, 0.5),
            158 => (0.45, 0.7),
            159 => (0.9, 1.3),
            160 => (0.4, 0.5),
            // The pet dragons (`pet::ENDER_DRAGON`, `pet::RED_DRAGON`).
            161 | 162 => (0.8, 0.6),
            // The mini Herobrine and the mini enderman (`pet::HEROBRINE`, `pet::ENDERMAN`).
            163 => (0.3, 0.9),
            164 => (0.3, 1.45),
            // The mini player (`pet::MINI_PLAYER`).
            165 => (0.3, 0.9),
            // A dog (`pet::DOG`).
            166 => (0.6, 0.85),
            _ => return None,
        },
        Kind::Object { kind: 1, .. } => (1.5, 0.6),
        Kind::Object { kind: 10..=12, .. } => (0.98, 0.7),
        Kind::Object {
            kind: 50 | 70 | 71, ..
        } => (0.98, 0.98),
        Kind::Object { kind: 63, .. } => (1., 1.),
        // EntityEnderCrystal and EntityDragon. A dragon is pointed at by its parts.
        Kind::Object { kind: 200, .. } => (2., 2.),
        _ => return None,
    };
    // Boats and minecarts sit their posY half their height up the box (yOffset).
    let low = match kind {
        Kind::Object { kind: 1, .. } => f64::from(0.6_f32 / 2.),
        Kind::Object { kind: 10..=12, .. } => f64::from(0.7_f32 / 2.),
        Kind::Object { kind: 200, .. } => 1.,
        _ => 0.,
    };
    Some(
        BoundingBox::new(
            -width / 2.,
            -low,
            -width / 2.,
            width / 2.,
            height - low,
            width / 2.,
        )
        .offset(position),
    )
}

fn pick_block(terrain: &Terrain, origin: DVec3, direction: DVec3, reach: f64) -> Option<BlockHit> {
    trace(terrain, origin, origin + direction * reach, false)
}
/// World.rayTraceBlocks_do from `origin` to `end`; with `liquids`, still and flowing source
/// blocks stop it as full cubes (BlockFluid.canCollideCheck), as an empty bucket's ray does.
pub fn trace(terrain: &Terrain, origin: DVec3, end: DVec3, liquids: bool) -> Option<BlockHit> {
    trace_by(terrain, origin, end, |cell, state| {
        let source = liquids && crate::block_update::liquid(state.0) && state.1 == 0;
        if source {
            Some(BoundingBox::new(0., 0., 0., 1., 1., 1.).offset(cell.as_dvec3()))
        } else {
            terrain.selection(cell)
        }
    })
}
/// An item's own 5-block ray from the eyes where the player looks (ItemBucket and ItemBoat),
/// with `liquids` stopping it at still water and lava.
pub fn item_ray(
    terrain: &Terrain,
    feet: DVec3,
    yaw: f32,
    pitch: f32,
    liquids: bool,
) -> Option<BlockHit> {
    use crate::lighting::{java_cos, java_sin};
    use std::f32::consts::PI;
    // posY + 1.62 - yOffset, with posY at the eyes.
    let eyes = DVec3::new(
        feet.x,
        feet.y + f64::from(1.62_f32) + 1.62 - f64::from(1.62_f32),
        feet.z,
    );
    let radians = PI / 180.;
    let (z, x) = (java_cos(-yaw * radians - PI), java_sin(-yaw * radians - PI));
    let (horizontal, y) = (-java_cos(-pitch * radians), java_sin(-pitch * radians));
    let look = DVec3::new(
        f64::from(x * horizontal),
        f64::from(y),
        f64::from(z * horizontal),
    );
    trace(terrain, eyes, eyes + look * 5., liquids)
}
/// World.func_28105_a with its last flag, as EntityArrow flies: blocks without a collision box
/// (flowers, torches, open doors' gaps) let it through.
pub fn trace_solid(terrain: &Terrain, origin: DVec3, end: DVec3) -> Option<BlockHit> {
    trace_by(terrain, origin, end, |cell, _| {
        terrain.collision(cell).next()?;
        terrain.selection(cell)
    })
}
fn trace_by(
    terrain: &Terrain,
    origin: DVec3,
    end: DVec3,
    shape: impl Fn(IVec3, (u8, u8)) -> Option<BoundingBox>,
) -> Option<BlockHit> {
    let mut cursor = origin;
    let mut cell = origin.floor().as_ivec3();
    let last = end.floor().as_ivec3();
    // World.func_28105_a traverses cells along the ray. Testing every box in
    // the enclosing volume also hits tangential neighbors at shared edges.
    for step in 0..=200 {
        let state = terrain.block_state(cell);
        let remaining = end - cursor;
        let length = remaining.length();
        // A mod's block with a look is pointed at by the box of it the ray meets first, as
        // BlockGenericPipe.collisionRayTrace has a pipe's parts.
        if let Some(parts) = terrain.look_boxes(cell) {
            let nearest = (parts.into_iter())
                .filter_map(|bounds| {
                    let (distance, face) = (length > 0.)
                        .then(|| ray_box(cursor, remaining / length, bounds, length))??;
                    Some((distance, face, bounds))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((distance, face, bounds)) = nearest {
                return Some(BlockHit {
                    pos: cell,
                    state,
                    bounds,
                    face,
                    distance: origin.distance(cursor + remaining / length * distance),
                });
            }
        } else if let Some(bounds) = shape(cell, state) {
            if length > 0.
                && let Some((distance, face)) = ray_box(cursor, remaining / length, bounds, length)
            {
                return Some(BlockHit {
                    pos: cell,
                    state,
                    bounds,
                    face,
                    distance: origin.distance(cursor + remaining / length * distance),
                });
            }
        }
        if cell == last || step == 200 {
            break;
        }
        let mut crossing = DVec3::splat(999.);
        let mut planes = DVec3::ZERO;
        let remaining = end - cursor;
        for axis in 0..3 {
            if cell[axis] != last[axis] {
                planes[axis] =
                    f64::from(cell[axis]) + if last[axis] > cell[axis] { 1. } else { 0. };
                crossing[axis] = (planes[axis] - cursor[axis]) / remaining[axis];
            }
        }
        let axis = if crossing.x < crossing.y && crossing.x < crossing.z {
            0
        } else if crossing.y < crossing.z {
            1
        } else {
            2
        };
        let fraction = crossing[axis];
        cursor += remaining * fraction;
        // Advance every axis at an exact shared edge. Keeping cell coordinates
        // avoids bouncing between zero-distance planes for negative rays.
        for a in 0..3 {
            if crossing[a] == fraction {
                cursor[a] = planes[a];
                cell[a] += if last[a] > cell[a] { 1 } else { -1 };
            }
        }
    }
    None
}
#[cfg(test)]
pub fn pick(
    terrain: &Terrain,
    entities: Option<&Entities>,
    origin: DVec3,
    direction: DVec3,
    now: Instant,
) -> Option<Target> {
    pick_within(terrain, entities, origin, direction, now, Reach::SURVIVAL)
}
/// EntityRenderer.getMouseOver: the block the look meets within reach, or an entity nearer
/// than it.
pub fn pick_within(
    terrain: &Terrain,
    entities: Option<&Entities>,
    origin: DVec3,
    direction: DVec3,
    now: Instant,
    reach: Reach,
) -> Option<Target> {
    if !origin.is_finite() || !direction.is_finite() || direction.length_squared() < 1e-12 {
        return None;
    }
    let direction = direction.normalize();
    let block = pick_block(terrain, origin, direction, reach.block);
    let mut nearest = block.map_or(reach.block.max(reach.entity) + 1e-8, |hit| hit.distance);
    let mut target = block.map(Target::Block);
    if let Some(entities) = entities {
        for (&id, entity) in &entities.tracked {
            if entity.dying() {
                continue;
            }
            if entities.own_id == Some(id) {
                continue;
            }
            // DragonPart.canBeCollidedWith, and not EntityDragon's: the parts have the IDs
            // after its own.
            if let Some(look) = entity.mob_animation.dragon_look() {
                for (part, bb) in look.parts.iter().enumerate() {
                    if let Some((distance, _)) =
                        ray_box(origin, direction, bb.inflate(DVec3::splat(0.1)), reach.entity)
                        && distance < nearest
                    {
                        nearest = distance;
                        target = Some(Target::Entity(id + 1 + part as i32));
                    }
                }
                continue;
            }
            // Entity.getCollisionBorderSize: 0.1, or 1 for a fireball.
            let border = if matches!(entity.kind, Kind::Object { kind: 63, .. }) {
                1.
            } else {
                0.1
            };
            if let Some(bb) = entity_bounds(&entity.kind, entity.byte(16), entity.transform(now).0)
                && let Some((distance, _)) = ray_box(
                    origin,
                    direction,
                    bb.inflate(DVec3::splat(border)),
                    reach.entity,
                )
                && distance < nearest
            {
                nearest = distance;
                target = Some(Target::Entity(id));
            }
        }
    }
    target
}

#[cfg(test)]
mod tests;
