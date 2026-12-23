use super::*;
use crate::{inventory::ItemStack, local_world::LocalWorld, recipe_viewer::Clicker};

fn stack(id: u16, count: u8) -> ItemStack {
    ItemStack {
        id,
        count,
        damage: 0,
        enchants: Default::default(),
    }
}

#[test]
fn recipe_setup_clears_grid_then_places() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("oxide-hmi-setup-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let world = LocalWorld::open(
        &dir,
        "HMI",
        "173",
        2,
        &crate::rules::Rules::default(),
        &cancel,
    )?;
    let mut s = network::Session::singleplayer(world);
    // A plank's recipe (one log) set out in the inventory's grid by the viewer's "+":
    // what the grid held goes back to the inventory first.
    s.inventory.slots = [None; 45];
    s.inventory.slots[1] = Some(stack(4, 2));
    s.inventory.slots[20] = Some(stack(17, 5));
    s.inventory.slots[5] = Some(stack(310, 1));
    s.inventory.open_player();
    let mut cells = vec![None; 10];
    cells[0] = Some(stack(5, 4));
    cells[1] = Some(stack(17, 1));
    recipe_viewer::setup_recipe(&cells, true, false, &mut Clicks(&mut s));
    let slots = Clicks(&mut s).slots();
    assert_eq!(Clicks(&mut s).cursor(), None);
    assert_eq!(slots[1], Some(stack(17, 1)));
    assert_eq!(slots[0], Some(stack(5, 4)));
    assert_eq!(slots[20], Some(stack(17, 4)));
    assert!(slots[9..].contains(&Some(stack(4, 2))));
    // The armour is left where it is.
    assert_eq!(slots[5], Some(stack(310, 1)));
    // With shift, as many as the inventory has, up to a stack.
    recipe_viewer::setup_recipe(&cells, true, true, &mut Clicks(&mut s));
    let slots = Clicks(&mut s).slots();
    assert_eq!(slots[1], Some(stack(17, 5)));
    assert_eq!(slots[20], None);
    assert_eq!(s.inventory.slots[1], Some(stack(17, 5)));
    drop(s);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}
