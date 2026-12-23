//! Client placement checks. Vanilla servers compute the final metadata from the sent pose and stack.
use crate::{
    block::*,
    inventory::ItemStack,
    local_world::late_blocks,
    registry, shapes,
    targeting::{BlockHit, delta},
    terrain::Terrain,
};
use glam::{DVec3, IVec3};
mod late;
#[derive(Debug, PartialEq)]
pub struct Placement {
    pub blocks: Vec<(IVec3, u8, u8)>,
}
pub fn activated(id: u8) -> bool {
    matches!(
        id,
        DISPENSER
            | NOTE_BLOCK
            | BED
            | CHEST
            | CRAFTING_TABLE
            | FURNACE
            | FURNACE_LIT
            | WOOD_DOOR
            | IRON_DOOR
            | LEVER
            | BUTTON
            | JUKEBOX
            | CAKE
            | REPEATER
            | REPEATER_LIT
            | TRAPDOOR
    ) || late::activated(id)
        || late_blocks::activated(id)
}
pub fn activates(state: (u8, u8)) -> bool {
    activated(state.0) && (state.0 != JUKEBOX || state.1 > 0)
        || crate::late::is(state.0, crate::late::ENCHANTMENT_TABLE)
        || crate::late::is(state.0, crate::late::BREWING_STAND)
        || crate::late::is(state.0, crate::late::CAULDRON)
}
pub fn item_use_swings(terrain: &Terrain, hit: BlockHit, held: Option<ItemStack>) -> bool {
    let Some(stack) = held.filter(|s| s.count > 0) else {
        return false;
    };
    match stack.id {
        259 => true, // ItemFlintAndSteel returns true even when no fire is created.
        290..=294 => {
            hit.state.0 == DIRT
                || (hit.face != 0
                    && terrain.block(hit.pos + IVec3::Y) == AIR
                    && hit.state.0 == GRASS)
        }
        321 => hit.face >= 2,
        328 | 342 | 343 => matches!(hit.state.0, RAIL | POWERED_RAIL | DETECTOR_RAIL),
        351 => {
            stack.damage == 15
                && (matches!(hit.state.0, SAPLING | WHEAT | GRASS)
                    || late_blocks::fertile(hit.state.0))
        }
        2256..=2266 => hit.state.0 == JUKEBOX && hit.state.1 == 0,
        _ => false,
    }
}
/// World.isBlockNormalCube.
fn normal(t: &Terrain, p: IVec3) -> bool {
    crate::block_update::normal(t.block(p))
}
/// Whether the block on `side` of `p` can hold an attached block: a full cube, or for a torch's
/// floor also a fence (BlockTorch.func_31028_g).
fn holds(t: &Terrain, id: u8, p: IVec3, side: u8) -> bool {
    let q = p - delta(side);
    normal(t, q)
        || side == 1
            && (matches!(id, TORCH | REDSTONE_TORCH_LIT) || crate::content::torch(id))
            && crate::block_update::fence(t.block(q))
}
fn solid(t: &Terrain, p: IVec3) -> bool {
    registry::block(t.block(p)).is_some_and(|b| b.solid)
}
fn replaceable(t: &Terrain, p: IVec3) -> bool {
    matches!(
        t.block(p),
        AIR | WATER_MOVING | WATER_STILL | LAVA_MOVING | LAVA_STILL | FIRE
    ) || late::replaceable(t.block(p))
}
pub fn block_item(id: u16) -> Option<u8> {
    match id {
        1..=96 => Some(id as u8),
        323 => Some(SIGN),
        324 => Some(WOOD_DOOR),
        330 => Some(IRON_DOOR),
        331 => Some(REDSTONE),
        338 => Some(SUGAR_CANES),
        354 => Some(CAKE),
        355 => Some(BED),
        356 => Some(REPEATER),
        295 => Some(WHEAT),
        // A block a mod added is its own item, and an item of a mod's may place a block.
        _ => (u8::try_from(id).ok())
            .filter(|&block| crate::content::kind(block).is_some())
            .or_else(|| crate::content::item(id)?.places.map(|(block, _)| block)),
    }
}
pub fn plan(
    t: &Terrain,
    hit: BlockHit,
    stack: ItemStack,
    feet: DVec3,
    yaw: f32,
) -> Option<Placement> {
    if stack.count == 0 {
        return None;
    }
    let mut id = block_item(stack.id)?;
    let f = if hit.state.0 == SNOW { 0 } else { hit.face };
    // ItemBlock of Beta 1.8: a vine gives way to what is put on it.
    let mut p = if hit.state.0 == SNOW || late::replaceable(hit.state.0) {
        hit.pos
    } else {
        hit.pos + delta(f)
    };
    if stack.id == 295 {
        if hit.face != 1 || hit.state.0 != FARMLAND {
            return None;
        }
        p = hit.pos + IVec3::Y;
    }
    let planted = late_blocks::planted_in(stack.id);
    if let Some(soil) = planted {
        if hit.face != 1 || hit.state.0 != soil {
            return None;
        }
        p = hit.pos + IVec3::Y;
    }
    let q = ((yaw * 4. / 360. + 0.5).floor() as i32 & 3) as u8;
    let mut m = match id {
        WOOL => stack.damage as u8 & 15,
        LOG | SAPLING => stack.damage as u8 & 3,
        // Release 1.0's slabs of brick (4) and of stone brick (5).
        SLAB if crate::late::known() => stack.damage as u8 & 7,
        SLAB => stack.damage as u8 & 3,
        _ => match (crate::content::kind(id), crate::content::item(stack.id)) {
            (_, Some(item)) => item.places.map_or(0, |(_, metadata)| metadata),
            (Some(kind), _) if kind.subtypes => (stack.damage as u8 | kind.placed) & 15,
            (Some(kind), _) => kind.placed & 15,
            _ => 0,
        },
    };
    if !(0..128).contains(&p.y)
        || p.y == 127 && registry::block(id)?.solid
        || !t.area_loaded(p.as_dvec3() - DVec3::ONE, p.as_dvec3() + DVec3::ONE)
    {
        return None;
    }
    if !replaceable(t, p) && t.block(p) != SNOW {
        return None;
    }
    // ItemRedstone and ItemSeeds place only into air (dust also over a clicked snow layer).
    if (id == REDSTONE && hit.state.0 != SNOW || id == WHEAT || planted.is_some())
        && t.block(p) != AIR
    {
        return None;
    }
    let below = p - IVec3::Y;
    let support = match id {
        WHEAT => t.block(below) == FARMLAND,
        SAPLING | DANDELION | POPPY | TALL_GRASS => {
            matches!(t.block(below), GRASS | DIRT | FARMLAND)
        }
        DEAD_BUSH => t.block(below) == SAND,
        BROWN_MUSHROOM | RED_MUSHROOM | SNOW | REDSTONE | REPEATER | POWERED_RAIL
        | DETECTOR_RAIL | RAIL | STONE_PRESSURE_PLATE | WOOD_PRESSURE_PLATE => normal(t, below),
        CAKE | FENCE | PUMPKIN | PUMPKIN_LIT => solid(t, below),
        CACTUS => {
            matches!(t.block(below), SAND | CACTUS)
                && [2, 3, 4, 5].iter().all(|&f| !solid(t, p + delta(f)))
        }
        SUGAR_CANES => {
            t.block(below) == SUGAR_CANES
                || matches!(t.block(below), GRASS | DIRT)
                    && [2, 3, 4, 5]
                        .iter()
                        .any(|&f| matches!(t.block(below + delta(f)), WATER_MOVING | WATER_STILL))
        }
        TORCH | REDSTONE_TORCH_LIT => [5, 4, 3, 2, 1].iter().any(|&side| holds(t, id, p, side)),
        BUTTON | TRAPDOOR => f >= 2 && normal(t, p - delta(f)),
        LEVER => f != 0 && normal(t, p - delta(f)),
        LADDER => [2, 3, 4, 5].iter().any(|&side| normal(t, p - delta(side))),
        WOOD_DOOR | IRON_DOOR => {
            f == 1 && p.y < 127 && normal(t, below) && replaceable(t, p + IVec3::Y)
        }
        BED => f == 1 && normal(t, below),
        CHEST => {
            let adjacent: Vec<_> = [2, 3, 4, 5]
                .iter()
                .map(|&f| p + delta(f))
                .filter(|&p| t.block(p) == CHEST)
                .collect();
            adjacent.len() <= 1
                && adjacent.iter().all(|&n| {
                    [2, 3, 4, 5]
                        .iter()
                        .all(|&f| n + delta(f) == p || t.block(n + delta(f)) != CHEST)
                })
        }
        PISTON_EXT | PISTON_MOVING => false,
        id if crate::content::torch(id) => {
            [5, 4, 3, 2, 1].iter().any(|&side| holds(t, id, p, side))
        }
        // A mod's block that must stand on something.
        _ => late::held(t, id, stack.id, hit, p, f).unwrap_or_else(|| {
            crate::content::kind(id).is_none_or(|kind| {
                kind.stands_on.is_empty() || kind.stands_on.contains(&t.block(below))
            })
        }),
    };
    if !support || !late_blocks::may_place(t, p, id, f) {
        return None;
    }
    match id {
        WOOD_STAIR | COBBLESTONE_STAIR => m = [2, 1, 3, 0][q as usize],
        FURNACE | DISPENSER => m = [2, 5, 3, 4][q as usize],
        // BlockPumpkin.onBlockPlacedBy: the face looks back at the player.
        PUMPKIN | PUMPKIN_LIT => m = (q + 2) & 3,
        REPEATER => m = (q + 2) & 3,
        TORCH | REDSTONE_TORCH_LIT | LEVER | BUTTON => {
            let side = if f > 0 && holds(t, id, p, f) {
                f
            } else {
                [5, 4, 3, 2, 1].into_iter().find(|&s| holds(t, id, p, s))?
            };
            m = match side {
                5 => 1,
                4 => 2,
                3 => 3,
                2 => 4,
                _ => {
                    if id == LEVER {
                        if q.is_multiple_of(2) { 5 } else { 6 }
                    } else {
                        5
                    }
                }
            };
        }
        id if crate::content::torch(id) => {
            let side = if f > 0 && holds(t, id, p, f) {
                f
            } else {
                [5, 4, 3, 2, 1].into_iter().find(|&s| holds(t, id, p, s))?
            };
            m = match side {
                5 => 1,
                4 => 2,
                3 => 3,
                2 => 4,
                _ => 5,
            };
        }
        LADDER => {
            m = if f >= 2 && normal(t, p - delta(f)) {
                f
            } else {
                [2, 3, 4, 5]
                    .into_iter()
                    .find(|&s| normal(t, p - delta(s)))?
            }
        }
        TRAPDOOR => {
            m = match f {
                2 => 0,
                3 => 1,
                4 => 2,
                _ => 3,
            }
        }
        SIGN => {
            if f == 0 || !solid(t, hit.pos) {
                return None;
            }
            if f == 1 {
                m = ((yaw + 180.) * 16. / 360. + 0.5).floor() as u8 & 15;
            } else {
                id = WALL_SIGN;
                m = f;
            }
        }
        STICKY_PISTON | PISTON => {
            // BlockPistonBase.func_31039_c: up or down only within two blocks of the player.
            let near = (feet.x - f64::from(p.x)).abs() < 2. && (feet.z - f64::from(p.z)).abs() < 2.;
            m = if near && feet.y + 1.82 - f64::from(p.y) > 2. {
                1
            } else if near && f64::from(p.y) - (feet.y + 1.82) > 0. {
                0
            } else {
                [2, 5, 3, 4][q as usize]
            };
        }
        _ => m = late::facing(id, f, q).unwrap_or(m),
    }
    let mut blocks = vec![(p, id, m)];
    if id == BED {
        let head = p + [IVec3::Z, IVec3::NEG_X, IVec3::NEG_Z, IVec3::X][q as usize];
        if t.block(p) != AIR || t.block(head) != AIR || !normal(t, head - IVec3::Y) {
            return None;
        }
        blocks[0].2 = q;
        blocks.push((head, id, q + 8));
    }
    if matches!(id, WOOD_DOOR | IRON_DOOR) {
        m = (((yaw + 180.) * 4. / 360. - 0.5).floor() as i32 & 3) as u8;
        let side = [IVec3::Z, IVec3::NEG_X, IVec3::NEG_Z, IVec3::X][m as usize];
        let count = |p| u8::from(normal(t, p)) + u8::from(normal(t, p + IVec3::Y));
        let has = |p| t.block(p) == id || t.block(p + IVec3::Y) == id;
        if has(p - side) && !has(p + side) || count(p + side) > count(p - side) {
            m = ((m + 3) & 3) + 4;
        }
        blocks[0].2 = m;
        blocks.push((p + IVec3::Y, id, m + 8));
    }
    if blocks
        .iter()
        // ItemDoor and ItemBed skip World.canBlockBePlacedAt, so they may overlap the player.
        .any(|&(p, id, m)| {
            !matches!(id, WOOD_DOOR | IRON_DOOR | BED) && !shapes::player_clear(p, id, m, feet)
        })
    {
        return None;
    }
    Some(Placement { blocks })
}

/// World.canBlockBePlacedAt: other mobs, players, vehicles, falling sand and primed TNT block placement too.
pub fn entities_clear(
    plan: &Placement,
    entities: &crate::entities::Entities,
    now: web_time::Instant,
) -> bool {
    let boxes: Vec<_> = entities
        .tracked
        .iter()
        .filter(|&(&id, e)| {
            entities.own_id != Some(id) && !matches!(e.kind, crate::entities::Kind::Painting { .. })
        })
        .filter_map(|(_, e)| {
            crate::targeting::entity_bounds(&e.kind, e.byte(16), e.transform(now).0)
        })
        .collect();
    !plan.blocks.iter().any(|&(p, id, m)| {
        shapes::collision(p, id, m).any(|bb| boxes.iter().any(|&e| bb.intersects(e)))
    })
}

#[cfg(test)]
mod tests;
