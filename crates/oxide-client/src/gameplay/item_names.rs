//! English Beta names and subtype flags extracted from actual ItemStack methods.
use std::{collections::BTreeMap, sync::OnceLock};
struct Item {
    subtypes: bool,
    names: Vec<String>,
}
fn items() -> &'static BTreeMap<u16, Item> {
    static DATA: OnceLock<BTreeMap<u16, Item>> = OnceLock::new();
    DATA.get_or_init(|| {
        let data: serde_json::Value =
            serde_json::from_str(include_str!("../../../../data/vanilla-inventory.json")).unwrap();
        data["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| {
                (
                    item["id"].as_u64().unwrap() as u16,
                    Item {
                        subtypes: item["subtypes"].as_bool().unwrap(),
                        names: item["names"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|s| s.as_str().unwrap().into())
                            .collect(),
                    },
                )
            })
            .collect()
    })
}
pub fn name(stack: crate::inventory::ItemStack) -> Option<&'static str> {
    // Beta leaves the double slab unnamed. Unlike item 44 it has no item subtypes.
    if stack.id == 43 {
        return Some("Double Step");
    }
    let item = items().get(&stack.id)?;
    item.names
        .get(if item.subtypes {
            usize::from(stack.damage)
        } else {
            0
        })
        .or_else(|| item.names.first())
        .map(String::as_str)
        .filter(|s| !s.is_empty())
}
/// Every item ID, blocks' items included, in ID order (Item.itemsList).
pub fn ids() -> impl Iterator<Item = u16> {
    items().keys().copied()
}
/// Item.getHasSubtypes: the damage value names a different item.
pub fn has_subtypes(id: u16) -> bool {
    items().get(&id).is_some_and(|item| item.subtypes)
}
pub fn same_kind(a: crate::inventory::ItemStack, b: crate::inventory::ItemStack) -> bool {
    a.id == b.id && (!items().get(&a.id).is_some_and(|item| item.subtypes) || a.damage == b.damage)
}

#[cfg(test)]
mod tests;
