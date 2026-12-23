//! Release 1.0's Creative inventory: its GuiContainerCreative and ContainerCreative, holding
//! only what Beta 1.7.3 has. One list of every item, eight across and nine down, with a
//! scroll bar beside it and the hotbar under it; no tabs, no search, and none of the player's
//! other slots. It is the choice `Style::List` of the Creative Menu setting.
//!
//! The list is 1.0's own, in its order (`items`): ContainerCreative's array of blocks, then
//! every item by its ID, then the dyes after the first. Everything is where 1.0 puts it, and
//! is drawn from 1.0's `/gui/allitems.png`, which is Mojang's and not part of Oxide: it is
//! read from `creative` in the data folder, where `lang::fetch` puts it out of 1.0's jar the
//! first time the screen is opened. Until it is there the same screen is drawn from flat
//! colors in the same places.

use super::*;

/// GuiContainer's xSize, and the ySize GuiContainerCreative sets.
const WIDTH: i32 = 176;
const HEIGHT: i32 = 208;
/// ContainerCreative's slots: eight across and nine down.
const COLUMNS: usize = 8;
const ROWS: usize = 9;
/// The scroll bar's track is 162 high, and its knob 16 with a pixel to spare.
const TRACK: i32 = 162;
const KNOB_TRAVEL: f32 = 145.;

/// The texture's name in `folder()`.
pub const TEXTURE: &str = "allitems.png";

/// ContainerCreative's blocks that Beta 1.7.3 has, in its order, each with its damage: the
/// four slabs, three logs, leaves and saplings, grass and fern, and sixteen wools. What 1.0
/// lists and Beta lacks is left out: stone bricks and their slabs and stairs, melons, vines,
/// iron bars, glass panes, nether brick, end stone, mycelium, lily pads, fence gates and the
/// enchantment table.
const BLOCKS: [(u16, u16); 94] = [
    (4, 0),
    (1, 0),
    (56, 0),
    (14, 0),
    (15, 0),
    (16, 0),
    (21, 0),
    (73, 0),
    (82, 0),
    (57, 0),
    (41, 0),
    (42, 0),
    (7, 0),
    (22, 0),
    (45, 0),
    (48, 0),
    (44, 0),
    (44, 1),
    (44, 2),
    (44, 3),
    (49, 0),
    (87, 0),
    (88, 0),
    (89, 0),
    (17, 0),
    (17, 1),
    (17, 2),
    (18, 0),
    (18, 1),
    (18, 2),
    (3, 0),
    (2, 0),
    (12, 0),
    (24, 0),
    (13, 0),
    (30, 0),
    (5, 0),
    (6, 0),
    (6, 1),
    (6, 2),
    (32, 0),
    (19, 0),
    (79, 0),
    (80, 0),
    (37, 0),
    (38, 0),
    (39, 0),
    (40, 0),
    (81, 0),
    (86, 0),
    (91, 0),
    (31, 1),
    (31, 2),
    (54, 0),
    (58, 0),
    (20, 0),
    (46, 0),
    (47, 0),
    (35, 0),
    (35, 1),
    (35, 2),
    (35, 3),
    (35, 4),
    (35, 5),
    (35, 6),
    (35, 7),
    (35, 8),
    (35, 9),
    (35, 10),
    (35, 11),
    (35, 12),
    (35, 13),
    (35, 14),
    (35, 15),
    (23, 0),
    (61, 0),
    (25, 0),
    (84, 0),
    (29, 0),
    (33, 0),
    (85, 0),
    (65, 0),
    (66, 0),
    (27, 0),
    (28, 0),
    (50, 0),
    (53, 0),
    (67, 0),
    (69, 0),
    (70, 0),
    (72, 0),
    (76, 0),
    (77, 0),
    (96, 0),
];

/// ContainerCreative's blocks that came after Beta 1.7.3, which follow this one of `BLOCKS`:
/// those the world's rules give.
fn late_after(before: (u16, u16)) -> Vec<(u16, u16)> {
    use crate::late;
    let next: &[(u16, u16, u8)] = match before {
        (73, 0) => &[
            (98, 0, late::STONE_BRICK),
            (98, 1, late::STONE_BRICK),
            (98, 2, late::STONE_BRICK),
        ],
        (44, 3) => &[(44, 4, late::BRICK_STAIR), (44, 5, late::STONE_BRICK)],
        (81, 0) => &[(103, 0, late::MELON_BLOCK)],
        (91, 0) => &[
            (106, 0, late::VINE),
            (101, 0, late::IRON_BARS),
            (102, 0, late::GLASS_PANE),
            (112, 0, late::NETHER_BRICK),
            (113, 0, late::NETHER_FENCE),
            (114, 0, late::NETHER_BRICK_STAIR),
            (121, 0, late::END_STONE),
            (110, 0, late::MYCELIUM),
            (111, 0, late::LILY_PAD),
        ],
        (85, 0) => &[(107, 0, late::FENCE_GATE)],
        (67, 0) => &[
            (108, 0, late::BRICK_STAIR),
            (109, 0, late::STONE_BRICK_STAIR),
        ],
        (96, 0) => &[(116, 0, late::ENCHANTMENT_TABLE)],
        _ => &[],
    };
    (next.iter())
        .filter(|(.., of)| crate::late_growth::given(*of))
        .map(|&(id, damage, _)| (id, damage))
        .collect()
}

/// Release 1.0's items after Beta's that the world's rules give, but for the potion, which its
/// list leaves out.
fn late_items() -> Vec<u16> {
    let Some(content) = crate::content::current().filter(|_| crate::late::known()) else {
        return Vec::new();
    };
    (content.items.keys().copied())
        .filter(|&id| id != crate::late::POTION && crate::late::group_of(id).is_some())
        .filter(|&id| !crate::content::hidden(id))
        .collect()
}

/// What the list holds (ContainerCreative's constructor): the blocks, then every item from
/// 256 up by its ID, the records among them, then the fifteen dyes after the ink sac.
pub fn items() -> Vec<ItemStack> {
    let (records, items): (Vec<u16>, Vec<u16>) =
        (late_items().into_iter()).partition(|&id| id > 2257);
    BLOCKS
        .iter()
        .flat_map(|&block| std::iter::once(block).chain(late_after(block)))
        .map(|(id, damage)| stack(id, damage))
        .chain(
            (256..=359)
                .chain(items)
                .chain([2256, 2257])
                .chain(records)
                .map(|id| stack(id, 0)),
        )
        .chain((1..16).map(|damage| stack(351, damage)))
        .collect()
}

/// The panel's top left corner (GuiContainer's guiLeft and guiTop).
fn origin(size: [i32; 2]) -> [i32; 2] {
    [(size[0] - WIDTH) / 2, (size[1] - HEIGHT) / 2]
}

/// Where the list's `index`th visible item is drawn.
fn list_slot(index: usize, [left, top]: [i32; 2]) -> [i32; 2] {
    let (column, row) = ((index % COLUMNS) as i32, (index / COLUMNS) as i32);
    [left + 8 + column * 18, top + 18 + row * 18]
}

/// Where a hotbar slot is, 36 to 44 as the inventory window numbers them.
fn hotbar_slot(slot: usize, [left, top]: [i32; 2]) -> [i32; 2] {
    [left + 8 + (slot as i32 - 36) * 18, top + 184]
}

/// Where a press takes hold of the scroll bar (GuiContainerCreative.drawScreen): 14 wide
/// down the list's right side.
fn track([left, top]: [i32; 2]) -> [i32; 4] {
    [left + 155, top + 17, 14, TRACK]
}

impl Creative {
    /// How many rows the list can be scrolled by: ContainerCreative.scrollTo's count.
    fn list_hidden_rows(&self) -> i32 {
        (self.items.len() / COLUMNS) as i32 - 8 + 1
    }

    /// ContainerCreative.scrollTo: the first row shown.
    fn list_first_row(&self) -> usize {
        let row = (f64::from(self.scroll * self.list_hidden_rows() as f32) + 0.5) as i32;
        row.max(0) as usize
    }

    /// The item in the list's `visible`th place, if there is one.
    fn list_shown(&self, visible: usize) -> Option<(usize, ItemStack)> {
        let index = self.list_first_row() * COLUMNS + visible;
        self.items.get(index).map(|&item| (index, item))
    }

    pub(super) fn list_over(&self, ctx: &Context<'_>) -> Over {
        let at = origin(ctx.size);
        if !inside(ctx.mouse, [at[0], at[1], WIDTH, HEIGHT]) {
            return Over::Outside;
        }
        if inside(ctx.mouse, track(at)) {
            return Over::Scroll;
        }
        for visible in 0..COLUMNS * ROWS {
            if over_slot(ctx.mouse, list_slot(visible, at)) {
                return self
                    .list_shown(visible)
                    .map_or(Over::Panel, |(index, _)| Over::Item(index));
            }
        }
        (36..45)
            .find(|&slot| over_slot(ctx.mouse, hotbar_slot(slot, at)))
            .map_or(Over::Panel, Over::Slot)
    }

    fn list_over_list(&self, ctx: &Context<'_>) -> bool {
        let at = origin(ctx.size);
        (0..COLUMNS * ROWS).any(|visible| over_slot(ctx.mouse, list_slot(visible, at)))
    }

    /// A mouse button down (GuiContainer.mouseClicked, which takes the left and the right,
    /// and GuiContainerCreative.handleMouseClick).
    pub(super) fn list_press(&mut self, ctx: &Context<'_>, button: u8) -> Vec<Action> {
        if button > 1 {
            return Vec::new();
        }
        let held = ctx.cursor;
        match self.list_over(ctx) {
            Over::Scroll => {
                if button == 0 {
                    self.dragging = true;
                    self.list_drag(ctx);
                }
                Vec::new()
            }
            // Outside the screen what is held is thrown: all of it, or one with the right.
            Over::Outside => vec![Action::Click {
                slot: -999,
                button,
                shift: false,
            }],
            Over::Item(index) => {
                let item = self.items[index];
                let most = crate::registry::max_stack(item.id);
                let cursor = match held {
                    // The same item, which 1.0 tells by its ID alone, whatever its damage:
                    // one more with the left (a stack with Shift), one less with the right.
                    Some(held) if held.id == item.id => {
                        if button == 0 {
                            Some(ItemStack {
                                count: if ctx.shift {
                                    most
                                } else {
                                    held.count.saturating_add(1).min(most)
                                },
                                ..held
                            })
                        } else {
                            (held.count > 1).then_some(ItemStack {
                                count: held.count - 1,
                                ..held
                            })
                        }
                    }
                    // Anything else held is gone.
                    Some(_) => None,
                    // An empty hand takes one, or a stack with Shift, with either button.
                    None => Some(ItemStack {
                        count: if ctx.shift { most } else { 1 },
                        ..item
                    }),
                };
                vec![Action::Cursor(cursor)]
            }
            // The hotbar is clicked as any inventory's is. With Shift nothing happens:
            // ContainerCreative has nowhere to send a stack.
            Over::Slot(_) if ctx.shift => Vec::new(),
            Over::Slot(slot) => vec![Action::Click {
                slot: slot as i16,
                button,
                shift: false,
            }],
            // The list's empty places take what is held.
            Over::Panel if held.is_some() && self.list_over_list(ctx) => {
                vec![Action::Cursor(None)]
            }
            _ => Vec::new(),
        }
    }

    /// GuiContainerCreative.drawScreen's scrolling: the knob's middle under the pointer.
    pub(super) fn list_drag(&mut self, ctx: &Context<'_>) {
        let [_, y, _, h] = track(origin(ctx.size));
        self.scroll = ((ctx.mouse[1] - (y + 8)) as f32 / (h as f32 - 16.)).clamp(0., 1.);
    }

    /// GuiContainerCreative.handleMouseInput: a notch of the wheel is a row.
    pub(super) fn list_wheel(&mut self, steps: i32) {
        let rows = self.list_hidden_rows();
        if steps == 0 || rows <= 0 {
            return;
        }
        self.scroll = (self.scroll - steps.signum() as f32 / rows as f32).clamp(0., 1.);
    }

    /// Draws the screen and returns the tooltip, from `/gui/allitems.png` when `skin` names
    /// its layer, otherwise from flat colors.
    pub(super) fn list_draw(
        &self,
        ctx: &Context<'_>,
        b: &mut Builder<'_>,
        skin: Option<u32>,
    ) -> Option<Tooltip> {
        let _translating = crate::lang::translating();
        let at = origin(ctx.size);
        let [left, top] = at;
        // GuiScreen.drawDefaultBackground over the world: 0xC0101010 down to 0xD0101010.
        gradient(
            b,
            [0, 0, ctx.size[0], ctx.size[1]],
            ([16. / 255.; 3], 192. / 255.),
            ([16. / 255.; 3], 208. / 255.),
        );
        // drawGuiContainerBackgroundLayer: the panel, then the knob from under it in the
        // texture.
        let knob = [
            left + 154,
            top + 17 + (KNOB_TRAVEL * self.scroll) as i32,
            16,
            16,
        ];
        match skin {
            Some(layer) => {
                sprite(b, layer, [left, top, WIDTH, HEIGHT], [0, 0]);
                sprite(b, layer, knob, [0, 208]);
            }
            None => {
                panel(b, [left, top, WIDTH, HEIGHT], PANEL);
                for visible in 0..COLUMNS * ROWS {
                    slot(b, list_slot(visible, at));
                }
                for index in 36..45 {
                    slot(b, hotbar_slot(index, at));
                }
                let [x, y, w, h] = [left + 155, top + 18, 14, TRACK - 2].map(|v| v as f32);
                b.solid([x - 1., y - 1., w + 2., h + 2.], SLOT_EDGE);
                b.solid([x, y, w + 1., h + 1.], [1.; 3]);
                b.solid([x, y, w, h], SLOT);
                panel(b, knob, PANEL);
            }
        }
        // drawGuiContainerForegroundLayer.
        b.text_plain("Item selection", (left + 8) as f32, (top + 6) as f32, TEXT);
        let over = self.list_over(ctx);
        let mut hovered = None;
        for visible in 0..COLUMNS * ROWS {
            let place = list_slot(visible, at);
            if let Some((index, item)) = self.list_shown(visible) {
                b.item(item, place[0] as f32, place[1] as f32);
                if over == Over::Item(index) {
                    hovered = Some(place);
                }
            } else if over == Over::Panel && over_slot(ctx.mouse, place) {
                hovered = Some(place);
            }
        }
        for index in 36..45 {
            let place = hotbar_slot(index, at);
            if let Some(item) = ctx.slots[index] {
                b.item(item, place[0] as f32, place[1] as f32);
                b.item_overlay(item, place[0] as f32, place[1] as f32);
            }
            if over == Over::Slot(index) {
                hovered = Some(place);
            }
        }
        // GuiContainer.drawScreen: the slot under the pointer whitens, and names its item
        // when nothing is held.
        if let Some([x, y]) = hovered {
            b.alpha([x as f32, y as f32, 16., 16.], [1.; 3], 128. / 255.);
        }
        let item = match over {
            Over::Item(index) => Some(self.items[index]),
            Over::Slot(index) => ctx.slots[index],
            _ => None,
        };
        let named = name(item.filter(|_| ctx.cursor.is_none())?);
        (!named.is_empty()).then(|| Tooltip {
            lines: vec![crate::lang::shown(&named).into_owned()],
            mouse: ctx.mouse,
        })
    }
}

#[cfg(test)]
mod tests;
