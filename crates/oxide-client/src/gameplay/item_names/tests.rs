use super::*;
#[test]
fn names_include_metadata_not_wear() {
    let stack = |id, damage| crate::inventory::ItemStack {
        id,
        count: 1,
        damage,
        enchants: Default::default(),
    };
    assert_eq!(name(stack(35, 14)), Some("Red Wool"));
    assert_eq!(name(stack(263, 1)), Some("Charcoal"));
    assert_eq!(name(stack(351, 4)), Some("Lapis Lazuli"));
    assert_eq!(name(stack(256, 100)), Some("Iron Shovel"));
    assert!(!same_kind(stack(35, 1), stack(35, 2)));
    assert!(same_kind(stack(256, 1), stack(256, 2)));
}
