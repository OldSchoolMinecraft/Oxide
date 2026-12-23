//! Selection bounds from Java data; physical shapes follow Beta's block collision rules.
use crate::{
    block::*,
    geometry::BoundingBox,
    late_shapes::{self, Joins},
    registry,
};
use glam::{DVec3, IVec3};
pub fn selection(pos: IVec3, id: u8, meta: u8) -> Option<BoundingBox> {
    if !registry::block(id).is_some_and(|b| b.pickable[usize::from(meta & 15)]) {
        return None;
    }
    if crate::late::one(id) {
        let bounds = late_shapes::bounds(id, meta, Joins::default());
        return Some(bounds.offset(pos.as_dvec3()));
    }
    if id == CACTUS {
        return Some(
            BoundingBox::new(0.0625, 0., 0.0625, 0.9375, 1., 0.9375).offset(pos.as_dvec3()),
        );
    }
    if matches!(
        id,
        AIR | WATER_MOVING | WATER_STILL | LAVA_MOVING | LAVA_STILL | PISTON_MOVING
    ) {
        return None;
    }
    if matches!(id, TORCH | REDSTONE_TORCH | REDSTONE_TORCH_LIT) || crate::content::torch(id) {
        let w = 0.15_f32 as f64;
        let bb = match meta & 7 {
            1 => BoundingBox::new(0., 0.2_f32 as f64, 0.5 - w, w * 2., 0.8_f32 as f64, 0.5 + w),
            2 => BoundingBox::new(
                1. - w * 2.,
                0.2_f32 as f64,
                0.5 - w,
                1.,
                0.8_f32 as f64,
                0.5 + w,
            ),
            3 => BoundingBox::new(0.5 - w, 0.2_f32 as f64, 0., 0.5 + w, 0.8_f32 as f64, w * 2.),
            4 => BoundingBox::new(
                0.5 - w,
                0.2_f32 as f64,
                1. - w * 2.,
                0.5 + w,
                0.8_f32 as f64,
                1.,
            ),
            _ => BoundingBox::new(
                0.4_f32 as f64,
                0.,
                0.4_f32 as f64,
                0.6_f32 as f64,
                0.6_f32 as f64,
                0.6_f32 as f64,
            ),
        };
        return Some(bb.offset(pos.as_dvec3()));
    }
    if id == LADDER {
        return Some(ladder(meta).offset(pos.as_dvec3()));
    }
    registry::block(id).map(|b| b.bounds[usize::from(meta & 15)].offset(pos.as_dvec3()))
}
fn ladder(meta: u8) -> BoundingBox {
    match meta {
        2 => BoundingBox::new(0., 0., 0.875, 1., 1., 1.),
        3 => BoundingBox::new(0., 0., 0., 1., 1., 0.125),
        4 => BoundingBox::new(0.875, 0., 0., 1., 1., 1.),
        5 => BoundingBox::new(0., 0., 0., 0.125, 1., 1.),
        _ => BoundingBox::CUBE,
    }
}
pub fn collision(pos: IVec3, id: u8, meta: u8) -> impl ExactSizeIterator<Item = BoundingBox> {
    joined_collision(pos, id, meta, Joins::default())
}
/// `collision` of a block that joins what is beside it (`late_shapes::joins`).
pub fn joined_collision(
    pos: IVec3,
    id: u8,
    meta: u8,
    joins: Joins,
) -> impl ExactSizeIterator<Item = BoundingBox> {
    let (boxes, count) = if crate::late::one(id) {
        late_shapes::collision(id, meta, joins)
    } else {
        beta_collision(id, meta)
    };
    boxes
        .into_iter()
        .take(count)
        .map(move |bounds| bounds.offset(pos.as_dvec3()))
}
fn beta_collision(id: u8, meta: u8) -> ([BoundingBox; 5], usize) {
    let mut second = None;
    let bb = match id {
        AIR | WATER_MOVING | WATER_STILL | LAVA_MOVING | LAVA_STILL | SAPLING | TALL_GRASS
        | DEAD_BUSH | DANDELION | POPPY | BROWN_MUSHROOM | RED_MUSHROOM | TORCH
        | REDSTONE_TORCH | REDSTONE_TORCH_LIT | FIRE | REDSTONE | WHEAT | SIGN | WALL_SIGN
        | LEVER | BUTTON | STONE_PRESSURE_PLATE | WOOD_PRESSURE_PLATE | RAIL | POWERED_RAIL
        | DETECTOR_RAIL | SUGAR_CANES | PORTAL | COBWEB | PISTON_MOVING => None,
        LADDER => Some(ladder(meta)),
        SLAB => Some(BoundingBox::new(0., 0., 0., 1., 0.5, 1.)),
        FENCE => Some(BoundingBox::new(0., 0., 0., 1., 1.5, 1.)),
        PISTON_EXT if meta & 7 > 5 => None,
        PISTON_EXT => {
            // Separate head and centered shaft. Do not copy Beta's malformed
            // north/west shaft bounds, which cause server corrections on the arm.
            let facing = meta & 7;
            let axis = if facing < 2 {
                1
            } else if facing < 4 {
                2
            } else {
                0
            };
            let mut head = BoundingBox::CUBE;
            let mut shaft = BoundingBox::new(0.375, 0.375, 0.375, 0.625, 0.625, 0.625);
            if facing & 1 == 0 {
                head.max[axis] = 0.25;
                shaft.min[axis] = 0.25;
                shaft.max[axis] = 1.;
            } else {
                head.min[axis] = 0.75;
                shaft.min[axis] = 0.;
                shaft.max[axis] = 0.75;
            }
            second = Some(head);
            Some(shaft)
        }
        SOULSAND => Some(BoundingBox::new(0., 0., 0., 1., 0.875, 1.)),
        CACTUS => Some(BoundingBox::new(0.0625, 0., 0.0625, 0.9375, 0.9375, 0.9375)),
        SNOW => {
            if meta & 7 >= 3 {
                Some(BoundingBox::new(0., 0., 0., 1., 0.5, 1.))
            } else {
                None
            }
        }

        WOOD_STAIR | COBBLESTONE_STAIR => {
            second = Some(match meta & 3 {
                0 => BoundingBox::new(0.5, 0.5, 0., 1., 1., 1.),
                1 => BoundingBox::new(0., 0.5, 0., 0.5, 1., 1.),
                2 => BoundingBox::new(0., 0.5, 0.5, 1., 1., 1.),
                _ => BoundingBox::new(0., 0.5, 0., 1., 1., 0.5),
            });
            Some(BoundingBox::new(0., 0., 0., 1., 0.5, 1.))
        }
        // A mod's block that stops nothing has no box to bump into.
        _ => registry::block(id)
            .filter(|b| b.solid || crate::content::kind(id).is_none())
            .map(|b| b.bounds[usize::from(meta & 15)]),
    };
    let count = usize::from(bb.is_some()) + usize::from(second.is_some());
    let mut boxes = [BoundingBox::CUBE; 5];
    boxes[0] = bb.unwrap_or(BoundingBox::CUBE);
    boxes[1] = second.unwrap_or(BoundingBox::CUBE);
    (boxes, count)
}
pub fn player_clear(pos: IVec3, id: u8, meta: u8, feet: DVec3) -> bool {
    !collision(pos, id, meta).any(|bb| bb.intersects(crate::player::body(feet)))
}

#[cfg(test)]
mod tests;
