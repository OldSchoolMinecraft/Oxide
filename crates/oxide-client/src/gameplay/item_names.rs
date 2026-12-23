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
    if let Some(own) = own_name(stack) {
        return Some(own).filter(|name| !name.is_empty());
    }
    if stack.id == 44 && crate::late::known() {
        match stack.damage {
            4 => return Some("Bricks Slab"),
            5 => return Some("Stone Bricks Slab"),
            _ => {}
        }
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
/// The name of a block or an item a mod added.
fn own_name(stack: crate::inventory::ItemStack) -> Option<&'static str> {
    // Every damage value of a potion is a potion of its own.
    if stack.id == crate::late::POTION && crate::late::known() {
        return Some(crate::potions::name(stack.damage));
    }
    if let Some(kind) = u8::try_from(stack.id).ok().and_then(crate::content::kind) {
        return Some(kind.name(stack.damage));
    }
    crate::content::item(stack.id).map(|item| item.name(stack.damage))
}
/// Whether a mod's block or item is another thing by its damage; `None` for Beta's own.
fn own_subtypes(id: u16) -> Option<bool> {
    if let Some(kind) = u8::try_from(id).ok().and_then(crate::content::kind) {
        return Some(kind.subtypes);
    }
    crate::content::item(id).map(|item| item.subtypes)
}
/// Every item ID, blocks' items included, in ID order (Item.itemsList), and then the
/// blocks and items the mods added.
pub fn ids() -> impl Iterator<Item = u16> {
    let own = crate::content::current().into_iter().flat_map(|content| {
        (content.blocks.keys().map(|&id| u16::from(id))).chain(content.items.keys().copied())
    });
    items().keys().copied().chain(own)
}
/// Item.getHasSubtypes: the damage value names a different item.
pub fn has_subtypes(id: u16) -> bool {
    own_subtypes(id).unwrap_or_else(|| items().get(&id).is_some_and(|item| item.subtypes))
}
pub fn same_kind(a: crate::inventory::ItemStack, b: crate::inventory::ItemStack) -> bool {
    a.id == b.id && (!has_subtypes(a.id) || a.damage == b.damage) && a.enchants == b.enchants
}

#[cfg(test)]
mod tests;
