//! The Creative inventory: release 1.6.4's GuiContainerCreative, holding only what Beta 1.7.3
//! has. Its tabs, their order and what each holds are 1.6.4's (`tab_of`), less Brewing, which
//! Beta has nothing for; within a tab the items come in ID order, as 1.6.4 lists them.
//!
//! The screen stands in for the player's inventory while the world is in Creative mode. Its
//! list hands out items without end: a click takes one, Shift a whole stack, and a click with
//! something else held throws that away. The nine slots under the list are the hotbar, and the
//! last tab is the player's own inventory with a slot that destroys what is put in it.
//!
//! 1.6.4 draws the screen from textures of its own that Beta's texture packs don't have, so
//! the panel, slots and tabs are drawn here from flat colors in the same places.
use crate::{hud::Builder, inventory::ItemStack};
use winit::keyboard::KeyCode;

/// GuiContainerCreative's xSize and ySize.
const WIDTH: i32 = 195;
const HEIGHT: i32 = 136;
/// The list: nine across and five down.
const COLUMNS: usize = 9;
const ROWS: usize = 5;
/// GuiTextField.setMaxStringLength for the search.
const SEARCH_LENGTH: usize = 15;

const PANEL: [f32; 3] = [198. / 255.; 3];
const DARK: [f32; 3] = [85. / 255.; 3];
const SLOT: [f32; 3] = [139. / 255.; 3];
const SLOT_EDGE: [f32; 3] = [55. / 255.; 3];
const BEHIND: [f32; 3] = [160. / 255.; 3];
const TEXT: [f32; 3] = [64. / 255.; 3];

/// CreativeTabs, in the order of their indices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Building,
    Decorations,
    Redstone,
    Transportation,
    Misc,
    Search,
    Food,
    Tools,
    Combat,
    Materials,
    Inventory,
}

impl Tab {
    pub const ALL: [Self; 11] = [
        Self::Building,
        Self::Decorations,
        Self::Redstone,
        Self::Transportation,
        Self::Misc,
        Self::Search,
        Self::Food,
        Self::Tools,
        Self::Combat,
        Self::Materials,
        Self::Inventory,
    ];

    /// The tab's name, as 1.6.4's `itemGroup` strings have it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Building => "Building Blocks",
            Self::Decorations => "Decoration Blocks",
            Self::Redstone => "Redstone",
            Self::Transportation => "Transportation",
            Self::Misc => "Miscellaneous",
            Self::Search => "Search Items",
            Self::Food => "Foodstuffs",
            Self::Tools => "Tools",
            Self::Combat => "Combat",
            Self::Materials => "Materials",
            Self::Inventory => "Survival Inventory",
        }
    }

    /// CreativeTabs.getTabIconItem: bricks, a rose, redstone, a powered rail, a lava bucket,
    /// a compass, an apple, an iron axe, a golden sword, a stick and a chest.
    fn icon(self) -> ItemStack {
        let id = match self {
            Self::Building => 45,
            Self::Decorations => 38,
            Self::Redstone => 331,
            Self::Transportation => 27,
            Self::Misc => 327,
            Self::Search => 345,
            Self::Food => 260,
            Self::Tools => 258,
            Self::Combat => 283,
            Self::Materials => 280,
            Self::Inventory => 54,
        };
        stack(id, 0)
    }

    /// Whether the tab is in the top row, and its column there. The search and the inventory
    /// keep the right edge; Materials moves up into the place Brewing leaves.
    fn place(self) -> (bool, i32) {
        match self {
            Self::Building => (true, 0),
            Self::Decorations => (true, 1),
            Self::Redstone => (true, 2),
            Self::Transportation => (true, 3),
            Self::Misc => (true, 4),
            Self::Search => (true, 5),
            Self::Food => (false, 0),
            Self::Tools => (false, 1),
            Self::Combat => (false, 2),
            Self::Materials => (false, 3),
            Self::Inventory => (false, 5),
        }
    }
}

fn stack(id: u16, damage: u16) -> ItemStack {
    ItemStack {
        id,
        count: 1,
        damage,
    }
}

/// The tab release 1.6.4 puts a Beta 1.7.3 block or item in (Block.setCreativeTab and
/// Item.setCreativeTab), or none for what it leaves out: fluids, fire, the halves of doors and
/// beds, lit furnaces and the like, and the mob spawner.
pub fn tab_of(id: u16) -> Option<Tab> {
    use Tab::*;
    Some(match id {
        1..=5 | 7 | 12..=17 | 19..=22 | 24 | 35 | 41 | 42 | 44 | 45 | 47..=49 => Building,
        53 | 56 | 57 | 67 | 73 | 79 | 80 | 82 | 86..=89 | 91 => Building,
        6 | 18 | 30..=32 | 37..=40 | 50 | 54 | 58 | 61 | 65 | 78 | 81 | 84 | 85 => Decorations,
        321 | 323 | 355 => Decorations,
        23 | 25 | 29 | 33 | 46 | 69 | 70 | 72 | 76 | 77 | 96 => Redstone,
        324 | 330 | 331 | 356 => Redstone,
        27 | 28 | 66 | 328 | 329 | 333 | 342 | 343 => Transportation,
        325..=327 | 332 | 335 | 339..=341 | 352 | 358 | 2256 | 2257 => Misc,
        260 | 282 | 297 | 319 | 320 | 322 | 349 | 350 | 354 | 357 => Food,
        256..=259 | 269..=271 | 273..=275 | 277..=279 | 284..=286 | 290..=294 => Tools,
        345..=347 | 359 => Tools,
        261 | 262 | 267 | 268 | 272 | 276 | 283 | 298..=317 => Combat,
        263..=266 | 280 | 281 | 287..=289 | 295 | 296 | 318 | 334 | 336..=338 => Materials,
        344 | 348 | 351 | 353 => Materials,
        _ => return None,
    })
}

/// The damage values that are items of their own (Block.getSubBlocks and Item.getSubItems):
/// three woods, saplings and leaves, grass and fern, sixteen wools and dyes, four slabs, and
/// coal and charcoal.
fn kinds(id: u16) -> &'static [u16] {
    match id {
        6 | 17 | 18 => &[0, 1, 2],
        31 => &[1, 2],
        35 | 351 => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
        44 => &[0, 1, 2, 3],
        263 => &[0, 1],
        _ => &[0],
    }
}

/// What a tab holds, in ID order. The search holds every tab's items.
pub fn items(tab: Tab) -> Vec<ItemStack> {
    if tab == Tab::Inventory {
        return Vec::new();
    }
    (1..=96)
        .chain(256..=359)
        .chain([2256, 2257])
        .filter(|&id| tab_of(id).is_some_and(|t| tab == Tab::Search || t == tab))
        .flat_map(|id| kinds(id).iter().map(move |&damage| stack(id, damage)))
        .collect()
}

/// The item's name, as the tooltip shows it.
pub fn name(item: ItemStack) -> String {
    crate::item_browser::nice_name(item, false)
}

/// What the screen reads of the game.
pub struct Context<'a> {
    /// The GUI's size and the pointer, in its units.
    pub size: [i32; 2],
    pub mouse: [i32; 2],
    pub shift: bool,
    /// The player's slots, numbered as the inventory window numbers them.
    pub slots: &'a [Option<ItemStack>; 45],
    pub cursor: Option<ItemStack>,
}

/// What a click or key asks of the game.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    /// What the pointer holds now.
    Cursor(Option<ItemStack>),
    /// One of the player's slots, set outright.
    Set(usize, Option<ItemStack>),
    /// A click on one of the player's slots, by the inventory's own rules; -999 is outside
    /// the screen, which throws what is held.
    Click { slot: i16, button: u8, shift: bool },
    /// Every one of the player's slots emptied.
    Clear,
}

/// What a key did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// Not the screen's: the game's own keys get it.
    Pass,
    Used,
    /// The inventory key: the screen shuts.
    Close,
}

/// What is under the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Over {
    Tab(Tab),
    /// An item of the list, by its place in `Creative::items`.
    Item(usize),
    /// One of the player's slots.
    Slot(usize),
    /// The inventory tab's "Destroy Item" slot.
    Bin,
    Scroll,
    /// The panel itself.
    Panel,
    Outside,
}

pub struct Creative {
    pub open: bool,
    tab: Tab,
    /// GuiContainerCreative.currentScroll: how far down the list is, 0 to 1.
    scroll: f32,
    search: String,
    /// The list shown: the tab's items, or what the search found.
    items: Vec<ItemStack>,
    /// The scroll bar is held.
    dragging: bool,
}

impl Default for Creative {
    fn default() -> Self {
        Self {
            open: false,
            tab: Tab::Building,
            scroll: 0.,
            search: String::new(),
            items: items(Tab::Building),
            dragging: false,
        }
    }
}

/// A character the search can show: one of Beta's font, or of the Unicode font's loaded
/// pages.
fn drawable(c: char) -> bool {
    crate::hud::font_glyph(c).is_some() || crate::lang::glyph(c).is_some()
}

fn inside(mouse: [i32; 2], [x, y, w, h]: [i32; 4]) -> bool {
    mouse[0] >= x && mouse[1] >= y && mouse[0] < x + w && mouse[1] < y + h
}

/// Slot's hover area: the item's 16 square and a pixel around it.
fn over_slot(mouse: [i32; 2], [x, y]: [i32; 2]) -> bool {
    inside(mouse, [x - 1, y - 1, 18, 18])
}

/// The panel's top left corner (GuiContainer's guiLeft and guiTop).
fn origin(size: [i32; 2]) -> [i32; 2] {
    [(size[0] - WIDTH) / 2, (size[1] - HEIGHT) / 2]
}

/// GuiContainerCreative.renderCreativeTab's place for a tab: 28 wide and 32 high, four of
/// those pixels under the panel's edge.
fn tab_rect(tab: Tab, [left, top]: [i32; 2]) -> [i32; 4] {
    let (upper, column) = tab.place();
    let x = if column == 5 {
        left + WIDTH - 28
    } else {
        left + 28 * column + column
    };
    let y = if upper { top - 28 } else { top + HEIGHT - 4 };
    [x, y, 28, 32]
}

/// Where the list's `index`th visible item is drawn.
fn list_slot(index: usize, [left, top]: [i32; 2]) -> [i32; 2] {
    let (column, row) = ((index % COLUMNS) as i32, (index / COLUMNS) as i32);
    [left + 9 + column * 18, top + 18 + row * 18]
}

/// Where a tab shows one of the player's slots, if it does: the hotbar under every list, and
/// on the inventory tab the armour in two columns and the rest above the hotbar
/// (ContainerCreative and GuiContainerCreative.setCurrentCreativeTab).
fn player_slot(tab: Tab, slot: usize, [left, top]: [i32; 2]) -> Option<[i32; 2]> {
    match slot {
        36..=44 => Some([left + 9 + (slot as i32 - 36) * 18, top + 112]),
        _ if tab != Tab::Inventory => None,
        5..=8 => {
            let armour = slot as i32 - 5;
            Some([left + 9 + armour / 2 * 54, top + 6 + armour % 2 * 27])
        }
        9..=35 => {
            let (column, row) = ((slot as i32 - 9) % 9, (slot as i32 - 9) / 9);
            Some([left + 9 + column * 18, top + 54 + row * 18])
        }
        _ => None,
    }
}

/// The inventory tab's "Destroy Item" slot.
fn bin([left, top]: [i32; 2]) -> [i32; 2] {
    [left + 173, top + 112]
}

/// The scroll bar's track: 14 wide, down the list's right side.
fn track([left, top]: [i32; 2]) -> [i32; 4] {
    [left + 175, top + 18, 14, 112]
}

impl Creative {
    /// Opens on the tab it was last on.
    pub fn show(&mut self) {
        self.open = true;
        self.dragging = false;
        self.refresh();
    }

    pub fn close(&mut self) {
        self.open = false;
        self.dragging = false;
    }

    #[cfg(test)]
    pub fn tab(&self) -> Tab {
        self.tab
    }

    /// GuiContainerCreative.setCurrentCreativeTab.
    pub fn select(&mut self, tab: Tab) {
        self.tab = tab;
        self.scroll = 0.;
        self.dragging = false;
        if tab == Tab::Search {
            self.search.clear();
        }
        self.refresh();
    }

    /// GuiContainerCreative.updateCreativeSearch: the items whose names hold the text typed,
    /// whatever the case.
    fn refresh(&mut self) {
        self.items = items(self.tab);
        if self.tab == Tab::Search && !self.search.is_empty() {
            // By the name as it is shown, in the chosen language, or by its English one.
            let _translating = crate::lang::translating();
            let wanted = self.search.to_lowercase();
            self.items.retain(|&item| {
                let english = name(item);
                english.to_lowercase().contains(&wanted)
                    || crate::lang::shown(&english)
                        .to_lowercase()
                        .contains(&wanted)
            });
        }
        self.scroll = self.scroll.clamp(0., 1.);
    }

    /// GuiContainerCreative.needsScrollBars.
    fn scrolls(&self) -> bool {
        self.tab != Tab::Inventory && self.items.len() > COLUMNS * ROWS
    }

    /// The rows the list can be scrolled by (ContainerCreative.scrollTo's count).
    fn hidden_rows(&self) -> usize {
        (self.items.len() / COLUMNS + 1).saturating_sub(ROWS)
    }

    /// ContainerCreative.scrollTo: the first row shown.
    fn first_row(&self) -> usize {
        if !self.scrolls() {
            return 0;
        }
        (self.scroll * self.hidden_rows() as f32 + 0.5) as usize
    }

    /// The item in the list's `visible`th place, if there is one.
    fn shown(&self, visible: usize) -> Option<(usize, ItemStack)> {
        let index = self.first_row() * COLUMNS + visible;
        self.items.get(index).map(|&item| (index, item))
    }

    fn over(&self, ctx: &Context<'_>) -> Over {
        let at = origin(ctx.size);
        if let Some(&tab) = Tab::ALL
            .iter()
            .find(|&&tab| inside(ctx.mouse, tab_rect(tab, at)) && !self.covered(tab, ctx))
        {
            return Over::Tab(tab);
        }
        if !inside(ctx.mouse, [at[0], at[1], WIDTH, HEIGHT]) {
            return Over::Outside;
        }
        if self.tab != Tab::Inventory {
            if self.scrolls() && inside(ctx.mouse, track(at)) {
                return Over::Scroll;
            }
            for visible in 0..COLUMNS * ROWS {
                if over_slot(ctx.mouse, list_slot(visible, at)) {
                    return self
                        .shown(visible)
                        .map_or(Over::Panel, |(index, _)| Over::Item(index));
                }
            }
        } else if over_slot(ctx.mouse, bin(at)) {
            return Over::Bin;
        }
        (5..45)
            .find(|&slot| player_slot(self.tab, slot, at).is_some_and(|p| over_slot(ctx.mouse, p)))
            .map_or(Over::Panel, Over::Slot)
    }

    /// The part of a tab that is not the current one lies under the panel.
    fn covered(&self, tab: Tab, ctx: &Context<'_>) -> bool {
        let at = origin(ctx.size);
        tab != self.tab && inside(ctx.mouse, [at[0], at[1], WIDTH, HEIGHT])
    }

    /// A mouse button down (GuiContainerCreative.handleMouseClick). `button` is 0 for the
    /// left, 1 for the right and 2 for the middle.
    pub fn press(&mut self, ctx: &Context<'_>, button: u8) -> Vec<Action> {
        let held = ctx.cursor;
        match self.over(ctx) {
            Over::Tab(tab) => {
                if button == 0 {
                    self.select(tab);
                }
                Vec::new()
            }
            Over::Scroll => {
                if button == 0 {
                    self.dragging = true;
                    self.drag(ctx);
                }
                Vec::new()
            }
            // Outside the screen what is held is thrown: all of it, or one with the right.
            Over::Outside if button < 2 => vec![Action::Click {
                slot: -999,
                button,
                shift: false,
            }],
            Over::Item(index) => {
                let item = self.items[index];
                let most = crate::registry::max_stack(item.id);
                let full = ItemStack {
                    count: most,
                    ..item
                };
                let cursor = match held {
                    // The middle button takes a whole stack, into an empty hand only.
                    _ if button == 2 => match held {
                        None => Some(full),
                        Some(_) => return Vec::new(),
                    },
                    // The same item: one more with the left (a stack with Shift), one less
                    // with the right.
                    Some(held) if held.id == item.id && held.damage == item.damage => {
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
                    // An empty hand takes one, or a stack with Shift.
                    None => Some(if ctx.shift { full } else { item }),
                    // Anything else held is gone.
                    Some(_) => None,
                };
                vec![Action::Cursor(cursor)]
            }
            Over::Slot(slot) if button < 2 => {
                // ContainerCreative.transferStackInSlot: Shift empties a hotbar slot under
                // the list.
                if ctx.shift && self.tab != Tab::Inventory {
                    vec![Action::Set(slot, None)]
                } else {
                    vec![Action::Click {
                        slot: slot as i16,
                        button,
                        shift: ctx.shift,
                    }]
                }
            }
            // "Destroy Item": what is held is gone, and with Shift everything carried.
            Over::Bin if button < 2 => {
                if ctx.shift {
                    vec![Action::Clear]
                } else {
                    vec![Action::Cursor(None)]
                }
            }
            // The list's empty places take what is held, as any of its items would.
            Over::Panel if button < 2 && self.tab != Tab::Inventory && self.over_list(ctx) => {
                vec![Action::Cursor(None)]
            }
            _ => Vec::new(),
        }
    }

    fn over_list(&self, ctx: &Context<'_>) -> bool {
        let at = origin(ctx.size);
        (0..COLUMNS * ROWS).any(|visible| over_slot(ctx.mouse, list_slot(visible, at)))
    }

    pub fn release(&mut self) {
        self.dragging = false;
    }

    /// The pointer moved: a held scroll bar follows it.
    pub fn moved(&mut self, ctx: &Context<'_>) {
        if self.dragging {
            self.drag(ctx);
        }
    }

    /// GuiContainerCreative.drawScreen's scrolling: the knob's middle under the pointer.
    fn drag(&mut self, ctx: &Context<'_>) {
        let [_, y, _, h] = track(origin(ctx.size));
        self.scroll = (((ctx.mouse[1] - y) as f32 - 7.5) / (h as f32 - 15.)).clamp(0., 1.);
    }

    /// GuiContainerCreative.handleMouseInput: a notch of the wheel is a row.
    pub fn wheel(&mut self, steps: i32) {
        if !self.scrolls() || steps == 0 {
            return;
        }
        let rows = self.hidden_rows() as f32;
        self.scroll = (self.scroll - steps.signum() as f32 / rows).clamp(0., 1.);
    }

    /// A key (GuiContainerCreative.keyTyped and checkHotbarKeys). `number` is the hotbar
    /// slot a number key stands for; `inventory` and `chat` say the key is bound to those.
    pub fn key(
        &mut self,
        ctx: &Context<'_>,
        key: KeyCode,
        text: Option<&str>,
        number: Option<usize>,
        inventory: bool,
        chat: bool,
    ) -> (Vec<Action>, Key) {
        // A number key over an item puts a stack of it in that hotbar slot; over one of the
        // player's slots it trades places with the hotbar's.
        if let Some(hotbar) = number.filter(|&n| n < 9) {
            let target = 36 + hotbar;
            match self.over(ctx) {
                Over::Item(index) => {
                    let item = self.items[index];
                    let full = ItemStack {
                        count: crate::registry::max_stack(item.id),
                        ..item
                    };
                    return (vec![Action::Set(target, Some(full))], Key::Used);
                }
                Over::Slot(slot) if slot != target => {
                    return (
                        vec![
                            Action::Set(target, ctx.slots[slot]),
                            Action::Set(slot, ctx.slots[target]),
                        ],
                        Key::Used,
                    );
                }
                Over::Slot(_) => return (Vec::new(), Key::Used),
                _ => {}
            }
        }
        if self.tab != Tab::Search {
            if chat {
                self.select(Tab::Search);
                return (Vec::new(), Key::Used);
            }
            let result = if inventory { Key::Close } else { Key::Pass };
            return (Vec::new(), result);
        }
        // The search has the keyboard: what is typed is looked for, not acted on.
        match key {
            KeyCode::Escape => return (Vec::new(), Key::Pass),
            KeyCode::Backspace => {
                self.search.pop();
            }
            _ => {
                let typed = text
                    .unwrap_or_default()
                    .chars()
                    .filter(|c| !c.is_control() && drawable(*c));
                for c in typed {
                    if self.search.chars().count() < SEARCH_LENGTH {
                        self.search.push(c);
                    }
                }
            }
        }
        self.scroll = 0.;
        self.refresh();
        (Vec::new(), Key::Used)
    }

    /// Text pasted into the search.
    pub fn paste(&mut self, text: &str) {
        if self.tab != Tab::Search {
            return;
        }
        for c in text.chars().filter(|c| !c.is_control() && drawable(*c)) {
            if self.search.chars().count() < SEARCH_LENGTH {
                self.search.push(c);
            }
        }
        self.scroll = 0.;
        self.refresh();
    }

    /// Draws the screen and returns the tooltip, for the game to draw over the held item:
    /// the name of the item or the tab under the pointer.
    pub fn build(&self, ctx: &Context<'_>, b: &mut Builder<'_>) -> Option<(String, [i32; 2])> {
        let _translating = crate::lang::translating();
        let at = origin(ctx.size);
        let [left, top] = at;
        // GuiScreen.drawDefaultBackground over the world.
        b.alpha(
            [0., 0., ctx.size[0] as f32, ctx.size[1] as f32],
            [16. / 255.; 3],
            192. / 255.,
        );
        for tab in Tab::ALL.into_iter().filter(|&tab| tab != self.tab) {
            draw_tab(b, tab, at, false);
        }
        panel(b, [left, top, WIDTH, HEIGHT], PANEL);
        draw_tab(b, self.tab, at, true);
        let over = self.over(ctx);
        let mut hovered = None;
        if self.tab == Tab::Inventory {
            let [x, y] = bin(at);
            slot(b, [x, y]);
            cross(b, [x, y]);
            if over == Over::Bin {
                hovered = Some([x, y]);
            }
        } else {
            b.text_plain(self.tab.name(), (left + 8) as f32, (top + 6) as f32, TEXT);
            if self.tab == Tab::Search {
                let [x, y, w, h] = [left + 81, top + 4, 90, 12].map(|v| v as f32);
                b.solid([x - 1., y - 1., w + 2., h + 2.], SLOT_EDGE);
                b.solid([x, y, w, h], [0.; 3]);
                b.text(&format!("{}_", self.search), x + 2., y + 2., [1.; 3]);
            }
            for visible in 0..COLUMNS * ROWS {
                let place = list_slot(visible, at);
                slot(b, place);
                if let Some((index, item)) = self.shown(visible) {
                    b.item(item, place[0] as f32, place[1] as f32);
                    if over == Over::Item(index) {
                        hovered = Some(place);
                    }
                }
            }
            self.draw_scroll_bar(b, at);
        }
        for index in 5..45 {
            let Some(place) = player_slot(self.tab, index, at) else {
                continue;
            };
            slot(b, place);
            if let Some(item) = ctx.slots[index] {
                b.item(item, place[0] as f32, place[1] as f32);
                b.item_overlay(item, place[0] as f32, place[1] as f32);
            }
            if over == Over::Slot(index) {
                hovered = Some(place);
            }
        }
        // GuiContainer.drawScreen: the slot under the pointer whitens.
        if let Some([x, y]) = hovered {
            b.alpha([x as f32, y as f32, 16., 16.], [1.; 3], 128. / 255.);
        }
        for tab in Tab::ALL {
            let [x, y, ..] = tab_rect(tab, at);
            // The icon sits a pixel nearer the panel on its own side.
            let lift = if tab.place().0 { 9 } else { 7 };
            b.item(tab.icon(), (x + 6) as f32, (y + lift) as f32);
        }
        // Nothing is named while something is held (GuiContainer.drawScreen).
        if ctx.cursor.is_some() {
            return None;
        }
        let text = match over {
            Over::Tab(tab) => tab.name().to_owned(),
            Over::Item(index) => name(self.items[index]),
            Over::Slot(index) => ctx.slots[index].map(name).unwrap_or_default(),
            Over::Bin => "Destroy Item".to_owned(),
            _ => String::new(),
        };
        (!text.is_empty()).then(|| {
            // Kept inside the screen's right edge and below its top.
            let width = b.width(&text) as i32;
            let [mut x, mut y] = ctx.mouse;
            if x + width + 12 > ctx.size[0] - 3 {
                x -= x + width + 12 - ctx.size[0] + 2;
            }
            if y - 15 < 0 {
                y = 15;
            }
            (text, [x, y])
        })
    }

    /// The scroll bar: its track, and the knob as far down it as the list is scrolled, dark
    /// when there is nothing to scroll.
    fn draw_scroll_bar(&self, b: &mut Builder<'_>, at: [i32; 2]) {
        let [x, y, w, h] = track(at);
        let [fx, fy, fw, fh] = [x, y, w, h].map(|v| v as f32);
        b.solid([fx - 1., fy - 1., fw + 2., fh + 2.], SLOT_EDGE);
        b.solid([fx, fy, fw + 1., fh + 1.], [1.; 3]);
        b.solid([fx, fy, fw, fh], SLOT);
        let scrolls = self.scrolls();
        let offset = if scrolls {
            ((h - 17) as f32 * self.scroll) as i32
        } else {
            0
        };
        let face = if scrolls { PANEL } else { DARK };
        panel(b, [x + 1, y + 1 + offset, 12, 15], face);
    }
}

/// A raised panel, as Beta's own screens are: a black edge with the corners cut, light along
/// the top and left, dark along the bottom and right.
fn panel(b: &mut Builder<'_>, [x, y, w, h]: [i32; 4], face: [f32; 3]) {
    let [x, y, w, h] = [x, y, w, h].map(|v| v as f32);
    b.solid([x + 2., y, w - 4., h], [0.; 3]);
    b.solid([x, y + 2., w, h - 4.], [0.; 3]);
    b.solid([x + 1., y + 1., w - 2., h - 2.], [0.; 3]);
    b.solid([x + 2., y + 1., w - 4., h - 2.], DARK);
    b.solid([x + 1., y + 2., w - 2., h - 4.], DARK);
    b.solid([x + 2., y + 1., w - 5., h - 4.], [1.; 3]);
    b.solid([x + 1., y + 2., w - 4., h - 5.], [1.; 3]);
    b.solid([x + 3., y + 3., w - 6., h - 6.], face);
}

/// A slot, sunk into the panel: dark along the top and left, light along the bottom and right.
fn slot(b: &mut Builder<'_>, [x, y]: [i32; 2]) {
    let (x, y) = (x as f32, y as f32);
    b.solid([x - 1., y - 1., 18., 18.], SLOT_EDGE);
    b.solid([x, y, 17., 17.], [1.; 3]);
    b.solid([x, y, 16., 16.], SLOT);
}

/// The mark in the "Destroy Item" slot: a cross.
fn cross(b: &mut Builder<'_>, [x, y]: [i32; 2]) {
    for i in 0..8 {
        let (left, right) = ((x + 4 + i) as f32, (x + 11 - i) as f32);
        let row = (y + 4 + i) as f32;
        b.solid([left, row, 1., 1.], DARK);
        b.solid([right, row, 1., 1.], DARK);
    }
}

/// A tab: the current one runs into the panel, the others stand behind it, darker.
fn draw_tab(b: &mut Builder<'_>, tab: Tab, at: [i32; 2], current: bool) {
    let [x, y, w, h] = tab_rect(tab, at);
    let upper = tab.place().0;
    if !current {
        // Its four pixels under the panel are the panel's.
        let y = if upper { y } else { y + 4 };
        panel(b, [x, y, w, h - 4], BEHIND);
        return;
    }
    panel(b, [x, y, w, h], PANEL);
    // Where it meets the panel the edges between them go: the face runs on, with the
    // tab's light and dark sides.
    let (fx, fw) = (x as f32, w as f32);
    let join = if upper { y + h - 5 } else { y } as f32;
    b.solid([fx + 3., join, fw - 6., 5.], PANEL);
    b.solid([fx + 1., join, 2., 5.], [1.; 3]);
    b.solid([fx + fw - 3., join, 2., 5.], DARK);
    b.solid([fx, join, 1., 5.], [0.; 3]);
    b.solid([fx + fw - 1., join, 1., 5.], [0.; 3]);
}

#[cfg(test)]
mod tests;
