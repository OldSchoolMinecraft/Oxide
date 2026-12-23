//! Beta recipes, including mirrored/offset shaped recipes and wildcard metadata, and Alpha's.
use crate::inventory::ItemStack;
use serde_json::Value;
use std::sync::OnceLock;

fn raw_recipes() -> &'static [Value] {
    static RECIPES: OnceLock<Vec<Value>> = OnceLock::new();
    RECIPES.get_or_init(|| {
        serde_json::from_str::<Value>(include_str!("../../../../data/beta-reference.json")).unwrap()
            ["recipes"]
            .as_array()
            .unwrap()
            .clone()
    })
}

fn alpha_recipes() -> &'static [Value] {
    static RECIPES: OnceLock<Vec<Value>> = OnceLock::new();
    RECIPES.get_or_init(|| {
        serde_json::from_str::<Value>(include_str!("../../../../data/alpha-recipes.json")).unwrap()
            ["recipes"]
            .as_array()
            .unwrap()
            .clone()
    })
}

/// One of CraftingManager's recipes, for showing it rather than matching a grid.
#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    pub shaped: bool,
    /// ShapedRecipes.recipeWidth; 0 for a shapeless recipe.
    pub width: usize,
    /// Each ingredient's ID and damage, -1 for any damage; none for an empty cell.
    pub ingredients: Vec<Option<(u16, i32)>>,
    pub output: ItemStack,
}

/// CraftingManager.getRecipeList, in its sorted order.
pub fn recipes() -> &'static [Recipe] {
    static LIST: OnceLock<Vec<Recipe>> = OnceLock::new();
    LIST.get_or_init(|| {
        raw_recipes()
            .iter()
            .map(|r| Recipe {
                shaped: r["kind"] == "shaped",
                width: r["width"].as_u64().unwrap_or(0) as usize,
                ingredients: r["ingredients"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|i| {
                        Some((
                            i["id"].as_u64()? as u16,
                            i["damage"].as_i64().unwrap_or(0) as i32,
                        ))
                    })
                    .collect(),
                output: ItemStack {
                    id: r["output"]["id"].as_u64().unwrap() as u16,
                    count: r["output"]["count"].as_u64().unwrap() as u8,
                    damage: r["output"]["damage"].as_u64().unwrap_or(0) as u16,
                    enchants: Default::default(),
                },
            })
            .collect()
    })
}

/// Beta's recipes, then the mods' in the order they were added: what HowManyItems shows.
pub fn shown_recipes() -> &'static [Recipe] {
    static LIST: crate::content::Table<Vec<Recipe>> = crate::content::Table::new();
    LIST.get(|| {
        let own = crate::content::current().into_iter().flat_map(|content| {
            content.recipes.iter().map(|recipe| Recipe {
                shaped: recipe.width > 0,
                width: recipe.width,
                ingredients: recipe.ingredients.clone(),
                output: recipe.output,
            })
        });
        recipes().iter().cloned().chain(own).collect()
    })
}

pub fn result(grid: &[Option<ItemStack>], size: usize) -> Option<ItemStack> {
    matching(raw_recipes(), grid, size).or_else(|| crate::content::crafted(grid, size))
}

/// CraftingManager.craft on an Alpha 1.2.6 server.
pub fn alpha_result(grid: &[Option<ItemStack>], size: usize) -> Option<ItemStack> {
    matching(alpha_recipes(), grid, size)
}

fn matching(recipes: &[Value], grid: &[Option<ItemStack>], size: usize) -> Option<ItemStack> {
    for r in recipes {
        let ingredients = r["ingredients"].as_array().unwrap();
        let matches = if r["kind"] == "shaped" {
            let w = r["width"].as_u64().unwrap() as usize;
            let h = r["height"].as_u64().unwrap() as usize;
            w <= size
                && h <= size
                && (0..=size - w).any(|ox| {
                    (0..=size - h).any(|oy| {
                        [false, true].into_iter().any(|mirror| {
                            (0..size * size).all(|i| {
                                let (x, y) = (i % size, i / size);
                                let ingredient = if x >= ox && x < ox + w && y >= oy && y < oy + h {
                                    &ingredients[if mirror { w - 1 - (x - ox) } else { x - ox }
                                        + (y - oy) * w]
                                } else {
                                    &Value::Null
                                };
                                accepts(ingredient, grid[i])
                            })
                        })
                    })
                })
        } else {
            let mut used = vec![false; ingredients.len()];
            grid.iter().flatten().all(|s| {
                if let Some(i) = ingredients
                    .iter()
                    .enumerate()
                    .position(|(i, r)| !used[i] && accepts(r, Some(*s)))
                {
                    used[i] = true;
                    true
                } else {
                    false
                }
            }) && used.iter().all(|&b| b)
        };
        if matches {
            return Some(ItemStack {
                id: r["output"]["id"].as_u64().unwrap() as u16,
                count: r["output"]["count"].as_u64().unwrap() as u8,
                damage: r["output"]["damage"].as_u64().unwrap_or(0) as u16,
                enchants: Default::default(),
            });
        }
    }
    None
}
fn accepts(r: &Value, s: Option<ItemStack>) -> bool {
    match s {
        None => r.is_null(),
        Some(s) => {
            r["id"].as_u64() == Some(u64::from(s.id))
                && (r["damage"].as_i64() == Some(-1)
                    || r["damage"].as_u64() == Some(u64::from(s.damage)))
        }
    }
}
#[cfg(test)]
mod tests;
