//! The sizes of the blocks of `late`: what a player points at and what bumps into them, by
//! their metadata and by what stands beside them.
//!
//! In Release 1.0 these are Block.setBlockBoundsBasedOnState (and the bounds its selection
//! box is drawn from) and Block.getCollidingBoundingBoxes of each block's class.
use crate::{block, block_update, geometry::BoundingBox, late::*, registry, terrain::Terrain};
use glam::IVec3;

/// What a pane or a fence joins, on each side of it. All `false` where nothing is known of
/// its neighbours.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Joins {
    pub north: bool,
    pub south: bool,
    pub west: bool,
    pub east: bool,
}

impl Joins {
    fn any(self) -> bool {
        self.north || self.south || self.west || self.east
    }
    /// How far a pane reaches along X, and along Z, from 0 to 1; `None` for no sheet that
    /// way. One that joins nothing is a cross.
    pub fn sheets(self) -> [Option<(f64, f64)>; 2] {
        let sheet = |low: bool, high: bool| match (low, high) {
            _ if !self.any() => Some((0., 1.)),
            (true, true) => Some((0., 1.)),
            (true, false) => Some((0., 0.5)),
            (false, true) => Some((0.5, 1.)),
            (false, false) => None,
        };
        [sheet(self.west, self.east), sheet(self.north, self.south)]
    }
}

/// BlockPane.func_35298_d: an opaque cube (leaves among them, whatever the graphics), glass,
/// or more of the same.
fn pane_joins(id: u8, beside: u8) -> bool {
    beside == id || beside == block::GLASS || registry::block(beside).is_some_and(|b| b.opaque)
}

/// BlockFence.isFenceAt: more of the same, a gate, or a solid cube that is no pumpkin or
/// melon.
fn fence_joins(id: u8, beside: u8) -> bool {
    beside == id
        || beside == FENCE_GATE
        || block_update::normal(beside)
            && !matches!(beside, block::PUMPKIN | block::PUMPKIN_LIT | MELON_BLOCK)
}

/// Whether what is beside a block of `late` changes its shape.
pub fn joining(id: u8) -> bool {
    matches!(id, IRON_BARS | GLASS_PANE | NETHER_FENCE) && one(id)
}

pub fn joins(terrain: &Terrain, pos: IVec3, id: u8) -> Joins {
    if !joining(id) {
        return Joins::default();
    }
    let joined = |side: IVec3| {
        let beside = terrain.block(pos + side);
        if id == NETHER_FENCE {
            fence_joins(id, beside)
        } else {
            pane_joins(id, beside)
        }
    };
    Joins {
        north: joined(IVec3::NEG_Z),
        south: joined(IVec3::Z),
        west: joined(IVec3::NEG_X),
        east: joined(IVec3::X),
    }
}

/// Whether a vine can hang on a block (BlockVine.canBePlacedOn): one that is drawn as a whole
/// cube, seen through or not, and stops what walks into it.
pub fn holds_vines(id: u8) -> bool {
    let whole = if one(id) {
        // BlockEndPortalFrame does not say that it is not one.
        id == END_PORTAL_FRAME || registry::block(id).is_some_and(|b| b.opaque)
    } else {
        crate::special_blocks::normal_render(id) || block_update::normal(id)
    };
    whole && registry::block(id).is_some_and(|b| b.solid)
}

/// The box from (x, z) to (x, z) in sixteenths, up from the ground to `y`.
fn standing([x0, z0]: [f64; 2], [x1, z1]: [f64; 2], y: f64) -> BoundingBox {
    BoundingBox::new(x0 / 16., 0., z0 / 16., x1 / 16., y / 16., z1 / 16.)
}

fn fence(joins: Joins, height: f64) -> BoundingBox {
    let low = |joined: bool| if joined { 0. } else { 6. };
    let high = |joined: bool| if joined { 16. } else { 10. };
    standing(
        [low(joins.west), low(joins.north)],
        [high(joins.east), high(joins.south)],
        height,
    )
}

/// BlockVine.setBlockBoundsBasedOnState: a sheet on each side it hangs on, all in one box, or
/// one under the ceiling.
fn vine(metadata: u8) -> BoundingBox {
    const THIN: f64 = 0.0625;
    if metadata & 15 == 0 {
        return BoundingBox::new(0., 1. - THIN, 0., 1., 1., 1.);
    }
    let (mut low, mut high) = ([1_f64; 2], [0_f64; 2]);
    for (bit, axis, far) in [(2, 0, false), (8, 0, true), (4, 1, false), (1, 1, true)] {
        if metadata & bit == 0 {
            continue;
        }
        if far {
            low[axis] = low[axis].min(1. - THIN);
            high[axis] = 1.;
        } else {
            high[axis] = high[axis].max(THIN);
            low[axis] = 0.;
        }
        (low[1 - axis], high[1 - axis]) = (0., 1.);
    }
    BoundingBox::new(low[0], 0., low[1], high[0], 1., high[1])
}

/// What a player points at of a block of `late`, in the block's own space.
pub fn bounds(id: u8, metadata: u8, joins: Joins) -> BoundingBox {
    match id {
        NETHER_FENCE => fence(joins, 16.),
        IRON_BARS | GLASS_PANE => {
            let [x, z] = joins
                .sheets()
                .map(|sheet| sheet.unwrap_or((0.4375, 0.5625)));
            BoundingBox::new(
                x.0.min(0.4375),
                0.,
                z.0.min(0.4375),
                x.1.max(0.5625),
                1.,
                z.1.max(0.5625),
            )
        }
        VINE => vine(metadata),
        PUMPKIN_STEM | MELON_STEM => {
            standing([6., 6.], [10., 10.], f64::from(metadata.min(7) * 2 + 2))
        }
        BREWING_STAND => standing([0.; 2], [16.; 2], 2.),
        END_PORTAL_FRAME => standing([0.; 2], [16.; 2], 13.),
        END_PORTAL => standing([0.; 2], [16.; 2], 1.),
        _ => registry::block(id).map_or(BoundingBox::CUBE, |b| b.bounds[0]),
    }
}

/// The boxes that stop what walks into a block of `late`, in its own space, and how many of
/// the five there are.
pub fn collision(id: u8, metadata: u8, joins: Joins) -> ([BoundingBox; 5], usize) {
    let mut boxes = [BoundingBox::CUBE; 5];
    let mut count = 0;
    let mut push = |one: BoundingBox| {
        boxes[count] = one;
        count += 1;
    };
    match id {
        VINE | PUMPKIN_STEM | MELON_STEM | NETHER_WART | END_PORTAL => {}
        // BlockFenceGate: none while it is open.
        FENCE_GATE if metadata & 4 != 0 => {}
        FENCE_GATE => push(BoundingBox::new(0., 0., 0., 1., 1.5, 1.)),
        NETHER_FENCE => push(fence(joins, 24.)),
        BRICK_STAIR | STONE_BRICK_STAIR | NETHER_BRICK_STAIR => {
            push(BoundingBox::new(0., 0., 0., 1., 0.5, 1.));
            push(match metadata & 3 {
                0 => BoundingBox::new(0.5, 0.5, 0., 1., 1., 1.),
                1 => BoundingBox::new(0., 0.5, 0., 0.5, 1., 1.),
                2 => BoundingBox::new(0., 0.5, 0.5, 1., 1., 1.),
                _ => BoundingBox::new(0., 0.5, 0., 1., 1., 0.5),
            });
        }
        IRON_BARS | GLASS_PANE => {
            let [x, z] = joins.sheets();
            if let Some((low, high)) = x {
                push(BoundingBox::new(low, 0., 0.4375, high, 1., 0.5625));
            }
            if let Some((low, high)) = z {
                push(BoundingBox::new(0.4375, 0., low, 0.5625, 1., high));
            }
        }
        CAULDRON => {
            push(standing([0., 0.], [16., 16.], 5.));
            push(standing([0., 0.], [2., 16.], 16.));
            push(standing([0., 0.], [16., 2.], 16.));
            push(standing([14., 0.], [16., 16.], 16.));
            push(standing([0., 14.], [16., 16.], 16.));
        }
        BREWING_STAND => {
            push(standing([7., 7.], [9., 9.], 14.));
            push(standing([0., 0.], [16., 16.], 2.));
        }
        END_PORTAL_FRAME => {
            push(standing([0., 0.], [16., 16.], 13.));
            if metadata & 4 != 0 {
                push(BoundingBox::new(0.3125, 0.8125, 0.3125, 0.6875, 1., 0.6875));
            }
        }
        _ => push(bounds(id, metadata, joins)),
    }
    (boxes, count)
}

#[cfg(test)]
mod tests;
