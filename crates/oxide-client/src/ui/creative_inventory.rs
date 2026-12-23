//! The Creative inventory: release 1.6.4's GuiContainerCreative, holding only what Beta 1.7.3
//! has. Its tabs, their places and what each holds are 1.6.4's (`tab_of`); Brewing, which Beta
//! has nothing for, is left out and its place stays empty. Within a tab the items come in ID
//! order, as 1.6.4 lists them.
//!
//! The screen stands in for the player's inventory while the world is in Creative mode. Its
//! list hands out items without end: a click takes one, Shift a whole stack, and a click with
//! something else held throws that away. The nine slots under the list are the hotbar, and the
//! last tab is the player's own inventory with a slot that destroys what is put in it.
//!
//! Everything is where GuiContainerCreative puts it, and is drawn from 1.6.4's own textures
//! (`textures/gui/container/creative_inventory`): the tabs, the three backgrounds and the
//! scroll bar's knob. Those are Mojang's and are not part of Oxide: they are read from
//! `creative` in the data folder, where `lang::fetch` puts them out of 1.6.4's jar the first
//! time the screen is opened. Until they are there (or offline) the same screen is drawn from
//! flat colors in the same places.
//!
//! The Creative Menu setting chooses between that screen and release 1.0's (`Style`): one
//! list of everything with the hotbar under it, which `classic` holds.
use crate::{hud::Builder, inventory::ItemStack, tooltip::gradient};
use std::{
    path::PathBuf,
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
};
use winit::keyboard::KeyCode;

/// GuiContainerCreative's xSize and ySize.
const WIDTH: i32 = 195;
const HEIGHT: i32 = 136;
/// The list: nine across and five down.
const COLUMNS: usize = 9;
const ROWS: usize = 5;
/// GuiTextField.setMaxStringLength for the search.
const SEARCH_LENGTH: usize = 15;
/// How far the scroll bar's knob travels: the track's 112 less 17.
const KNOB_TRAVEL: f32 = 95.;

const PANEL: [f32; 3] = [198. / 255.; 3];
const DARK: [f32; 3] = [85. / 255.; 3];
const SLOT: [f32; 3] = [139. / 255.; 3];
const SLOT_EDGE: [f32; 3] = [55. / 255.; 3];
const BEHIND: [f32; 3] = [160. / 255.; 3];
const TEXT: [f32; 3] = [64. / 255.; 3];

/// Which release's Creative inventory the screen is: the Creative Menu setting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Style {
    /// Release 1.6.4's, with its tabs, its search and the player's own inventory.
    #[default]
    Tabs,
    /// Release 1.0's one list (`classic`).
    List,
}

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

    /// CreativeTabs.isTabInFirstRow and getTabColumn: 1.6.4's tab indices 0 to 11, six to a
    /// row. Brewing is index 9, the fourth of the lower row, which nothing takes here.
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
            Self::Materials => (false, 4),
            Self::Inventory => (false, 5),
        }
    }
}

fn stack(id: u16, damage: u16) -> ItemStack {
    ItemStack {
        id,
        count: 1,
        damage,
        enchants: Default::default(),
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
        _ => return own_tab(id),
    })
}

/// The tab of a block or an item a mod added: whole blocks with the building blocks and the
/// rest with the decorations, tools, weapons and food with their kind, and anything else
/// with the materials. A block that cannot be dug, as a portal, is in none.
fn own_tab(id: u16) -> Option<Tab> {
    use crate::content::{Shape, Tool};
    if let Some(kind) = u8::try_from(id).ok().and_then(crate::content::kind) {
        return (kind.hardness >= 0.).then_some(match kind.shape {
            Shape::Cube | Shape::Cutout | Shape::Clear => Tab::Building,
            Shape::Cross | Shape::Torch | Shape::Pane => Tab::Decorations,
            // Its bucket is listed, as Beta's water's is.
            Shape::Liquid => return None,
        });
    }
    let item = crate::content::item(id)?;
    Some(match item.tool {
        Some(tool) if tool.tool == Tool::Sword => Tab::Combat,
        Some(_) => Tab::Tools,
        None if item.food.is_some() => Tab::Food,
        None => Tab::Materials,
    })
}

/// The damage values of a mod's block or item that are things of their own: those it gave
/// names, but for the ones that only mark a block a player put down.
fn own_kinds(id: u16) -> Option<Vec<u16>> {
    if let Some(kind) = u8::try_from(id).ok().and_then(crate::content::kind) {
        let named = (kind.names.iter())
            .map(|(damage, _)| *damage)
            .filter(|damage| kind.subtypes && damage & kind.placed == 0 && *damage != 0);
        return Some(std::iter::once(0).chain(named.map(u16::from)).collect());
    }
    let item = crate::content::item(id)?;
    let named = (item.names.iter())
        .map(|(damage, _)| *damage)
        .filter(|damage| item.subtypes && *damage != 0);
    Some(std::iter::once(0).chain(named).collect())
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
    // Beta's own, and then what the mods added.
    let own = crate::content::current().into_iter().flat_map(|content| {
        (content.blocks.keys().map(|&id| u16::from(id))).chain(content.items.keys().copied())
    });
    (1..=96)
        .chain(256..=359)
        .chain([2256, 2257])
        .chain(own)
        .filter(|&id| !crate::content::hidden(id))
        .filter(|&id| tab_of(id).is_some_and(|t| tab == Tab::Search || t == tab))
        .flat_map(|id| {
            let mut kinds = own_kinds(id).unwrap_or_else(|| kinds(id).to_vec());
            if id == 44 {
                kinds.extend(crate::late::slabs());
            }
            kinds.into_iter().map(move |damage| stack(id, damage))
        })
        .collect()
}

/// The item's name, as the tooltip shows it.
pub fn name(item: ItemStack) -> String {
    crate::item_browser::nice_name(item, false)
}

/// 1.6.4's textures for the screen, by the names they are kept under in `folder()`, in the
/// order of their layers: the tabs and the knob, then the list's, the search's and the
/// inventory's backgrounds.
pub const TEXTURES: [&str; 4] = [
    "tabs.png",
    "tab_items.png",
    "tab_item_search.png",
    "tab_inventory.png",
];
const TABS: u32 = 0;

/// `creative` in the data folder.
pub fn folder() -> PathBuf {
    crate::settings::root().join("creative")
}

fn texture_slot() -> &'static RwLock<Option<Arc<Vec<image::RgbaImage>>>> {
    static LOADED: RwLock<Option<Arc<Vec<image::RgbaImage>>>> = RwLock::new(None);
    &LOADED
}
/// Whether the textures are loaded, without taking the lock.
static HAS_TEXTURES: AtomicBool = AtomicBool::new(false);
/// The GUI texture layer the first of them is on.
static FIRST_LAYER: AtomicU32 = AtomicU32::new(0);
/// They changed since the renderer last took them.
static TEXTURES_CHANGED: AtomicBool = AtomicBool::new(false);

fn classic_slot() -> &'static RwLock<Option<Arc<image::RgbaImage>>> {
    static LOADED: RwLock<Option<Arc<image::RgbaImage>>> = RwLock::new(None);
    &LOADED
}
/// Whether 1.0's texture is loaded, and the GUI texture layer it is on.
static HAS_CLASSIC: AtomicBool = AtomicBool::new(false);
static CLASSIC_LAYER: AtomicU32 = AtomicU32::new(0);

/// Reads release 1.0's `allitems.png` from the data folder. True when it is there.
pub fn load_classic_texture() -> bool {
    if HAS_CLASSIC.load(Ordering::Relaxed) {
        return true;
    }
    let image = crate::fs::read(folder().join(classic::TEXTURE))
        .ok()
        .and_then(|bytes| image::load_from_memory(&bytes).ok())
        .map(|image| image.into_rgba8())
        .filter(|image| image.dimensions() == (256, 256));
    let Some(image) = image else {
        return false;
    };
    *classic_slot().write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(image));
    HAS_CLASSIC.store(true, Ordering::Relaxed);
    TEXTURES_CHANGED.store(true, Ordering::Relaxed);
    true
}

/// Reads what a style is drawn from. True when it is there.
pub fn load_textures_for(style: Style) -> bool {
    match style {
        Style::Tabs => load_textures(),
        Style::List => load_classic_texture(),
    }
}

/// The layer 1.0's texture is on, when it is loaded.
fn classic_skin() -> Option<u32> {
    HAS_CLASSIC
        .load(Ordering::Relaxed)
        .then(|| CLASSIC_LAYER.load(Ordering::Relaxed))
}

/// Reads the textures from the data folder, all four or none. True when they are there.
pub fn load_textures() -> bool {
    if HAS_TEXTURES.load(Ordering::Relaxed) {
        return true;
    }
    let images: Option<Vec<image::RgbaImage>> = TEXTURES
        .iter()
        .map(|name| {
            let bytes = crate::fs::read(folder().join(name)).ok()?;
            let image = image::load_from_memory(&bytes).ok()?.into_rgba8();
            (image.dimensions() == (256, 256)).then_some(image)
        })
        .collect();
    let Some(images) = images else {
        return false;
    };
    *texture_slot().write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(images));
    HAS_TEXTURES.store(true, Ordering::Relaxed);
    TEXTURES_CHANGED.store(true, Ordering::Relaxed);
    true
}

/// Whether the textures changed since this was last asked: the renderer's GUI textures are
/// then out of date.
pub fn textures_changed() -> bool {
    TEXTURES_CHANGED.swap(false, Ordering::Relaxed)
}

/// The GUI's texture layers with the screen's textures after them, each scaled to the
/// layers' size: 1.6.4's four, then 1.0's one. The renderer uploads these.
pub fn with_textures(mut layers: Vec<image::RgbaImage>) -> Vec<image::RgbaImage> {
    let (width, height) = layers.first().map_or((256, 256), |l| l.dimensions());
    let sized = |image: &image::RgbaImage| {
        if image.dimensions() == (width, height) {
            image.clone()
        } else {
            image::imageops::resize(image, width, height, image::imageops::FilterType::Nearest)
        }
    };
    FIRST_LAYER.store(layers.len() as u32, Ordering::Relaxed);
    let loaded = texture_slot()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if let Some(images) = loaded {
        layers.extend(images.iter().map(sized));
    }
    CLASSIC_LAYER.store(layers.len() as u32, Ordering::Relaxed);
    let classic = classic_slot()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if let Some(image) = classic {
        layers.push(sized(&image));
    }
    layers
}

/// The layer `tabs.png` is on, when the textures are loaded: the backgrounds follow it.
fn skin() -> Option<u32> {
    HAS_TEXTURES
        .load(Ordering::Relaxed)
        .then(|| FIRST_LAYER.load(Ordering::Relaxed))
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

/// GuiContainer.drawHoveringText's lines, and the pointer they hang from: `tooltip::draw`
/// draws them.
#[derive(Clone, Debug, PartialEq)]
pub struct Tooltip {
    pub lines: Vec<String>,
    pub mouse: [i32; 2],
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
    /// Which release's screen it is.
    style: Style,
    tab: Tab,
    /// GuiContainerCreative.currentScroll: how far down the list is, 0 to 1.
    scroll: f32,
    search: String,
    /// The list shown: the tab's items, or what the search found.
    items: Vec<ItemStack>,
    /// The scroll bar is held.
    dragging: bool,
    /// When the screen opened, which the search's cursor blinks from.
    opened: web_time::Instant,
}

impl Default for Creative {
    fn default() -> Self {
        Self {
            open: false,
            style: Style::Tabs,
            tab: Tab::Building,
            scroll: 0.,
            search: String::new(),
            items: items(Tab::Building),
            dragging: false,
            opened: web_time::Instant::now(),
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

/// GuiContainer.isPointInRegion: the region and a pixel around it, less the far edge.
fn in_region(mouse: [i32; 2], [x, y, w, h]: [i32; 4]) -> bool {
    inside(mouse, [x - 1, y - 1, w + 2, h + 2])
}

/// Slot's hover area: the item's 16 square as isPointInRegion takes it.
fn over_slot(mouse: [i32; 2], [x, y]: [i32; 2]) -> bool {
    in_region(mouse, [x, y, 16, 16])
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

/// Where GuiContainerCreative.func_74232_a and renderCreativeInventoryHoveringText look for
/// a tab: 32 high outside the panel, and the last column two pixels to the right of where it
/// is drawn.
fn tab_corner(tab: Tab, [left, top]: [i32; 2]) -> [i32; 2] {
    let (upper, column) = tab.place();
    let x = if column == 5 {
        WIDTH - 28 + 2
    } else {
        28 * column + column
    };
    [left + x, if upper { top - 32 } else { top + HEIGHT }]
}

/// func_74232_a: a click here is the tab's. Both far edges count.
fn clicks_tab(mouse: [i32; 2], tab: Tab, at: [i32; 2]) -> bool {
    let [x, y] = tab_corner(tab, at);
    inside(mouse, [x, y, 29, 33])
}

/// renderCreativeInventoryHoveringText: the pointer here names the tab.
fn names_tab(mouse: [i32; 2], tab: Tab, at: [i32; 2]) -> bool {
    let [x, y] = tab_corner(tab, at);
    in_region(mouse, [x + 3, y + 3, 23, 27])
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

/// Where a press takes hold of the scroll bar: 14 wide down the list's right side
/// (GuiContainerCreative.drawScreen). The knob itself is 12 wide.
fn track([left, top]: [i32; 2]) -> [i32; 4] {
    [left + 175, top + 18, 14, 112]
}

impl Creative {
    /// Opens on the tab it was last on.
    pub fn show(&mut self) {
        self.open = true;
        self.dragging = false;
        self.opened = web_time::Instant::now();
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

    pub fn style(&self) -> Style {
        self.style
    }

    /// The Creative Menu setting: the other release's screen, from the top of its list.
    pub fn set_style(&mut self, style: Style) {
        if self.style != style {
            self.style = style;
            self.scroll = 0.;
            self.dragging = false;
            self.refresh();
        }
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
        if self.style == Style::List {
            self.items = classic::items();
            self.scroll = self.scroll.clamp(0., 1.);
            return;
        }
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

    /// The scroll bar's knob: where its top left corner is, 12 wide and 15 high
    /// (drawGuiContainerBackgroundLayer).
    fn knob(&self, [left, top]: [i32; 2]) -> [i32; 2] {
        [left + 175, top + 18 + (KNOB_TRAVEL * self.scroll) as i32]
    }

    fn over(&self, ctx: &Context<'_>) -> Over {
        let at = origin(ctx.size);
        // GuiContainerCreative.mouseClicked looks at the tabs before anything else.
        if let Some(&tab) = Tab::ALL.iter().find(|&&tab| clicks_tab(ctx.mouse, tab, at)) {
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

    /// A mouse button down (GuiContainerCreative.mouseClicked and handleMouseClick). `button`
    /// is 0 for the left, 1 for the right and 2 for the middle.
    pub fn press(&mut self, ctx: &Context<'_>, button: u8) -> Vec<Action> {
        if self.style == Style::List {
            return self.list_press(ctx, button);
        }
        let held = ctx.cursor;
        match self.over(ctx) {
            // A tab takes the press and is chosen when the button comes up.
            Over::Tab(_) => Vec::new(),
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

    /// The left button up (GuiContainerCreative.mouseMovedOrUp): the scroll bar is let go,
    /// and a tab under the pointer is chosen.
    pub fn release(&mut self, ctx: &Context<'_>) {
        let scrolling = std::mem::take(&mut self.dragging);
        if self.style == Style::List {
            return;
        }
        if !scrolling && let Over::Tab(tab) = self.over(ctx) {
            self.select(tab);
        }
    }

    /// The pointer moved: a held scroll bar follows it.
    pub fn moved(&mut self, ctx: &Context<'_>) {
        if !self.dragging {
            return;
        }
        match self.style {
            Style::Tabs => self.drag(ctx),
            Style::List => self.list_drag(ctx),
        }
    }

    /// GuiContainerCreative.drawScreen's scrolling: the knob's middle under the pointer.
    fn drag(&mut self, ctx: &Context<'_>) {
        let [_, y, _, h] = track(origin(ctx.size));
        self.scroll = (((ctx.mouse[1] - y) as f32 - 7.5) / (h as f32 - 15.)).clamp(0., 1.);
    }

    /// GuiContainerCreative.handleMouseInput: a notch of the wheel is a row.
    pub fn wheel(&mut self, steps: i32) {
        if self.style == Style::List {
            return self.list_wheel(steps);
        }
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
        // 1.0's GuiContainer.keyTyped: the inventory key shuts the screen, and nothing else
        // is the screen's.
        if self.style == Style::List {
            let result = if inventory { Key::Close } else { Key::Pass };
            return (Vec::new(), result);
        }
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
        if self.style == Style::List || self.tab != Tab::Search {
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

    /// Where the inventory tab stands the player (GuiInventory.func_110423_a's place): its
    /// feet, the height it looks from, and its size. None on the other tabs.
    pub fn doll(&self, size: [i32; 2]) -> Option<([f32; 2], f32, f32)> {
        let [left, top] = origin(size);
        (self.style == Style::Tabs && self.tab == Tab::Inventory).then(|| {
            (
                [(left + 43) as f32, (top + 45) as f32],
                (top + 15) as f32,
                20.,
            )
        })
    }

    /// Draws the screen and returns the tooltip, for the game to draw over the held item.
    pub fn build(&self, ctx: &Context<'_>, b: &mut Builder<'_>) -> Option<Tooltip> {
        match self.style {
            Style::Tabs => self.draw(ctx, b, skin()),
            Style::List => self.list_draw(ctx, b, classic_skin()),
        }
    }

    /// `build`, from 1.6.4's textures when `skin` names the layer the first is on, otherwise
    /// from flat colors.
    fn draw(&self, ctx: &Context<'_>, b: &mut Builder<'_>, skin: Option<u32>) -> Option<Tooltip> {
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
        // drawGuiContainerBackgroundLayer: the other tabs, the background over their feet,
        // the search's text, the knob, then the tab that is open.
        for tab in Tab::ALL.into_iter().filter(|&tab| tab != self.tab) {
            draw_tab(b, tab, at, false, skin);
        }
        match skin {
            Some(first) => {
                let background = match self.tab {
                    Tab::Search => 2,
                    Tab::Inventory => 3,
                    _ => 1,
                };
                sprite(b, first + background, [left, top, WIDTH, HEIGHT], [0, 0]);
            }
            None => self.draw_plain_background(b, at),
        }
        if self.tab == Tab::Search {
            // GuiTextField without its own background: white, shadowed, a cursor that
            // blinks every six ticks.
            let blink = (self.opened.elapsed().as_millis() / 300).is_multiple_of(2);
            let text = format!("{}{}", self.search, if blink { "_" } else { "" });
            b.text(&text, (left + 82) as f32, (top + 6) as f32, [1.; 3]);
        }
        if self.tab != Tab::Inventory {
            let [x, y] = self.knob(at);
            match skin {
                // tabs.png has the knob at 232, and the one that can't move beside it.
                Some(first) => {
                    let u = if self.scrolls() { 232 } else { 244 };
                    sprite(b, first + TABS, [x, y, 12, 15], [u, 0]);
                }
                None => {
                    let face = if self.scrolls() { PANEL } else { DARK };
                    panel(b, [x, y, 12, 15], face);
                }
            }
        }
        draw_tab(b, self.tab, at, true, skin);
        for tab in Tab::ALL {
            let [x, y, ..] = tab_rect(tab, at);
            // renderCreativeTab: six in, and a pixel nearer the panel on its own side.
            let lift = if tab.place().0 { 9 } else { 7 };
            b.item(tab.icon(), (x + 6) as f32, (y + lift) as f32);
        }
        // drawGuiContainerForegroundLayer: the tab's name, except over the inventory.
        if self.tab != Tab::Inventory {
            b.text_plain(self.tab.name(), (left + 8) as f32, (top + 6) as f32, TEXT);
        }
        let over = self.over(ctx);
        let mut hovered = None;
        if self.tab == Tab::Inventory {
            if over == Over::Bin {
                hovered = Some(bin(at));
            }
        } else {
            for visible in 0..COLUMNS * ROWS {
                let place = list_slot(visible, at);
                if let Some((index, item)) = self.shown(visible) {
                    b.item(item, place[0] as f32, place[1] as f32);
                    if over == Over::Item(index) {
                        hovered = Some(place);
                    }
                } else if over == Over::Panel && over_slot(ctx.mouse, place) {
                    hovered = Some(place);
                }
            }
        }
        for index in 5..45 {
            let Some(place) = player_slot(self.tab, index, at) else {
                continue;
            };
            let (x, y) = (place[0] as f32, place[1] as f32);
            match ctx.slots[index] {
                Some(item) => {
                    b.item(item, x, y);
                    b.item_overlay(item, x, y);
                }
                // SlotArmor.getBackgroundIconIndex: an empty armour slot shows its outline,
                // the last column of items.png.
                None if (5..=8).contains(&index) => {
                    let row = (index - 5) as f32 * 16.;
                    b.sprite([x, y, 16., 16.], [240., row, 16., 16.], 6.);
                }
                None => {}
            }
            if over == Over::Slot(index) {
                hovered = Some(place);
            }
        }
        // GuiContainer.drawScreen: the slot under the pointer whitens.
        if let Some([x, y]) = hovered {
            b.alpha([x as f32, y as f32, 16., 16.], [1.; 3], 128. / 255.);
        }
        self.tooltip(ctx, over)
    }

    /// The screen's background from flat colors, where the textures are not there: the panel,
    /// its slots, the search's box and the scroll bar's track.
    fn draw_plain_background(&self, b: &mut Builder<'_>, at: [i32; 2]) {
        let [left, top] = at;
        panel(b, [left, top, WIDTH, HEIGHT], PANEL);
        if self.tab == Tab::Inventory {
            let place = bin(at);
            slot(b, place);
            cross(b, place);
        } else {
            if self.tab == Tab::Search {
                let [x, y, w, h] = [left + 80, top + 4, 90, 12].map(|v| v as f32);
                b.solid([x - 1., y - 1., w + 2., h + 2.], SLOT_EDGE);
                b.solid([x, y, w, h], [0.; 3]);
            }
            for visible in 0..COLUMNS * ROWS {
                slot(b, list_slot(visible, at));
            }
            // The track the knob runs in: 12 wide, as the knob is.
            let [x, y, w, h] = [left + 175, top + 18, 12, 112].map(|v| v as f32);
            b.solid([x - 1., y - 1., w + 2., h + 2.], SLOT_EDGE);
            b.solid([x, y, w + 1., h + 1.], [1.; 3]);
            b.solid([x, y, w, h], SLOT);
        }
        for index in 5..45 {
            if let Some(place) = player_slot(self.tab, index, at) {
                slot(b, place);
            }
        }
    }

    /// What the pointer names (GuiContainerCreative.drawScreen): the item under it unless
    /// something is held, with its tab's name under it on the search; else a tab; else the
    /// "Destroy Item" slot.
    fn tooltip(&self, ctx: &Context<'_>, over: Over) -> Option<Tooltip> {
        let at = origin(ctx.size);
        let translated = |text: &str| crate::lang::shown(text).into_owned();
        let mut lines = Vec::new();
        let item = match over {
            Over::Item(index) => Some(self.items[index]),
            Over::Slot(index) => ctx.slots[index],
            _ => None,
        };
        if let Some(item) = item.filter(|_| ctx.cursor.is_none()) {
            let named = name(item);
            if !named.is_empty() {
                lines.push(translated(&named));
                lines.extend(crate::potions::notes(item));
                // drawItemStackTooltip on the search: the item's tab, in blue.
                if self.tab == Tab::Search
                    && let Some(tab) = tab_of(item.id)
                {
                    lines.push(format!("§9{}", translated(tab.name())));
                }
            }
        }
        if lines.is_empty()
            && let Some(tab) = Tab::ALL
                .into_iter()
                .find(|&tab| names_tab(ctx.mouse, tab, at))
        {
            lines.push(translated(tab.name()));
        }
        if lines.is_empty() && self.tab == Tab::Inventory && over == Over::Bin {
            lines.push(translated("Destroy Item"));
        }
        (!lines.is_empty()).then_some(Tooltip {
            lines,
            mouse: ctx.mouse,
        })
    }
}

/// A piece of one of 1.6.4's textures: `rect` on the screen from `[u, v]` on the layer's 256
/// pixels (Gui.drawTexturedModalRect).
fn sprite(b: &mut Builder<'_>, layer: u32, [x, y, w, h]: [i32; 4], [u, v]: [i32; 2]) {
    let (u0, v0) = (u as f32 / 256., v as f32 / 256.);
    let (u1, v1) = ((u + w) as f32 / 256., (v + h) as f32 / 256.);
    b.quad(
        [x as f32, y as f32, w as f32, h as f32],
        [[u0, v1], [u1, v1], [u1, v0], [u0, v0]],
        55.,
        layer,
        [1.; 3],
    );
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

/// A tab (GuiContainerCreative.renderCreativeTab). From tabs.png its picture is 28 across by
/// its column, in four rows of 32: the upper tabs behind and in front, then the lower ones.
/// From flat colors the open one runs into the panel and the others stand behind it, darker.
fn draw_tab(b: &mut Builder<'_>, tab: Tab, at: [i32; 2], current: bool, skin: Option<u32>) {
    let [x, y, w, h] = tab_rect(tab, at);
    let (upper, column) = tab.place();
    if let Some(first) = skin {
        let row = i32::from(current) * 32 + if upper { 0 } else { 64 };
        sprite(b, first + TABS, [x, y, w, h], [column * 28, row]);
        return;
    }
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

pub mod classic;
#[cfg(test)]
mod tests;
