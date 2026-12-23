use super::*;
#[test]
fn grids_match_java_recipes() {
    let stack = |cell: &str| -> Option<ItemStack> {
        if cell == "-" {
            return None;
        }
        let v: Vec<u16> = cell.split(':').map(|s| s.parse().unwrap()).collect();
        Some(ItemStack {
            id: v[0],
            count: v[1] as u8,
            damage: v[2],
            enchants: Default::default(),
        })
    };
    let mut count = 0;
    for row in include_str!("../../../../../data/vanilla-crafting.tsv").lines() {
        let cells: Vec<_> = row.split('\t').collect();
        let size: usize = cells[1].parse().unwrap();
        let grid: Vec<_> = cells[2].split(';').map(stack).collect();
        assert_eq!(
            result(&grid, size),
            stack(cells[3]),
            "Original Java mismatch for {}",
            cells[0]
        );
        count += 1;
    }
    assert_eq!(count, 5148);
}
fn s(id: u16, damage: u16) -> Option<ItemStack> {
    Some(ItemStack {
        id,
        damage,
        count: 1,
        enchants: Default::default(),
    })
}
#[test]
fn beta_recipe_offsets_and_metadata() {
    assert_eq!(result(&[None, None, None, s(17, 2)], 2), sized(5, 4));
    assert_eq!(
        result(&[s(5, 0), s(5, 0), s(5, 0), s(5, 0)], 2),
        sized(58, 1)
    );
    assert_eq!(result(&[s(5, 0), None, s(5, 0), None], 2), sized(280, 4));
    assert_eq!(result(&[s(1, 0), None, None, None], 2), None);
}
fn sized(id: u16, count: u8) -> Option<ItemStack> {
    Some(ItemStack {
        id,
        count,
        damage: 0,
        enchants: Default::default(),
    })
}

#[test]
fn alpha_recipes_differ() {
    let stick = s(280, 0);
    let ladder = [stick, None, stick, stick, stick, stick, stick, None, stick];
    assert_eq!(alpha_result(&ladder, 3), sized(65, 1));
    assert_eq!(result(&ladder, 3), sized(65, 2));
    let row = [
        s(4, 0),
        s(4, 0),
        s(4, 0),
        None,
        None,
        None,
        None,
        None,
        None,
    ];
    assert_eq!(alpha_result(&row, 3), sized(44, 3));
    // No beds before Beta.
    let bed = [
        s(35, 0),
        s(35, 0),
        s(35, 0),
        s(5, 0),
        s(5, 0),
        s(5, 0),
        None,
        None,
        None,
    ];
    assert_eq!(alpha_result(&bed, 3), None);
    assert_eq!(alpha_result(&[None, None, None, s(17, 0)], 2), sized(5, 4));
}
