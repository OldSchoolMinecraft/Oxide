//! Putting down the blocks of `late` in a real singleplayer world.
use super::*;
use crate::late;

fn held(id: u8, count: u8, damage: u16) -> Inventory {
    let mut inventory = Inventory::default();
    inventory.slots[36] = Some(ItemStack {
        id: id.into(),
        count,
        damage,
        enchants: Default::default(),
    });
    inventory
}

#[test]
fn late_slabs_stack_and_lily_pads_float() -> Result<()> {
    let dir =
        std::env::temp_dir().join(format!("oxide-late-put-{}-{}", std::process::id(), clock()));
    let _late = late::Opened::new(late::Groups::all());
    let mut world = LocalWorld::open_seeded(
        &dir,
        "Late placing",
        "173",
        2,
        &crate::rules::Rules::default(),
        &AtomicBool::new(false),
        173,
    )?;
    let base = world.player.feet.floor().as_ivec3() + IVec3::new(3, 20, 0);
    for x in -1..=1 {
        for z in -1..=1 {
            world.set_block(base + IVec3::new(x, -1, z), block::STONE, 0);
            for y in 0..4 {
                world.set_block(base + IVec3::new(x, y, z), block::AIR, 0);
            }
        }
    }
    let click = |w: &LocalWorld, pos: IVec3| BlockHit {
        pos,
        face: 1,
        state: w.terrain.block_state(pos),
        bounds: Default::default(),
        distance: 0.,
    };
    for kind in [4_u8, 5] {
        world.set_block(base, block::AIR, 0);
        let mut inventory = held(block::SLAB, 2, kind.into());
        let hit = click(&world, base - IVec3::Y);
        world.place(hit, &mut inventory);
        assert_eq!(world.terrain.block_state(base), (block::SLAB, kind));
        let hit = click(&world, base);
        world.place(hit, &mut inventory);
        assert_eq!(world.terrain.block_state(base), (block::DOUBLE_SLAB, kind));
        assert_eq!(world.terrain.block(base + IVec3::Y), block::AIR);
        assert_eq!(inventory.slots[36], None);
    }
    // A pad goes on the water under the player's eyes, and on nothing else.
    world.player.feet = base.as_dvec3() + DVec3::new(0.5, 1., 0.5);
    world.player.pitch = 90.;
    let mut inventory = held(late::LILY_PAD, 2, 0);
    world.use_item(&mut inventory);
    assert_eq!(world.terrain.block(base + IVec3::Y), block::AIR);
    world.set_block(base, block::WATER_STILL, 0);
    world.use_item(&mut inventory);
    assert_eq!(world.terrain.block(base + IVec3::Y), late::LILY_PAD);
    assert_eq!(inventory.slots[36].map(|stack| stack.count), Some(1));
    world.use_item(&mut inventory);
    assert_eq!(inventory.slots[36].map(|stack| stack.count), Some(1));
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}
