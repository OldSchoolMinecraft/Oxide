//! HowManyItems' overlay (GuiOverlay): every item beside an open container, to search and
//! page through, to spawn in cheat mode, to look up recipes for, or to hide.
use std::path::Path;
use web_time::{Duration, Instant};

use winit::keyboard::KeyCode;

use crate::{
    hud::Builder,
    inventory::ItemStack,
    item_names, key_names,
    recipe_viewer::{self, RecipeViewer, TabKind},
};

const BUTTON: i32 = 20;

/// The overlay's keys as the config and the keybinds screen name them, with their defaults.
pub const KEYS: [(&str, Option<KeyCode>); 7] = [
    ("Get Recipes", Some(KeyCode::KeyR)),
    ("Get Uses", Some(KeyCode::KeyU)),
    ("Previous Recipe", Some(KeyCode::Backspace)),
    ("Show All Recipes", None),
    ("Clear Search", Some(KeyCode::Delete)),
    ("Focus Search", Some(KeyCode::Enter)),
    ("Toggle HMI", Some(KeyCode::KeyO)),
];
const RECIPES: usize = 0;
const USES: usize = 1;
const PREVIOUS: usize = 2;
const ALL: usize = 3;
const CLEAR: usize = 4;
const FOCUS: usize = 5;
const TOGGLE: usize = 6;

/// Utils.hiddenItems: blocks without an item of their own, out of the list until Hide Items
/// Mode shows them.
const HIDDEN: [u16; 23] = [
    9, 11, 26, 31, 32, 34, 36, 43, 55, 59, 60, 62, 63, 64, 68, 71, 74, 75, 83, 92, 93, 94, 95,
];

fn stack(id: u16, damage: u16) -> ItemStack {
    ItemStack {
        id,
        count: 1,
        damage,
        enchants: Default::default(),
    }
}

/// HowManyItems.cfg (hmi.Config).
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub overlay: bool,
    pub cheats: bool,
    pub item_ids: bool,
    pub centred_search: bool,
    pub fast_search: bool,
    pub scroll_inverted: bool,
    /// Multiplayer commands: java.text.MessageFormat patterns, the give command's taking the
    /// username, item ID, count and damage.
    pub give_command: String,
    pub heal_command: String,
    pub day_command: String,
    pub night_command: String,
    pub rain_on_command: String,
    pub rain_off_command: String,
    pub draggable_viewer: bool,
    pub viewer_size: [i32; 2],
    pub keys: [Option<KeyCode>; 7],
    /// GuiOverlay.hiddenItems, in the order they were hidden.
    pub hidden: Vec<ItemStack>,
    /// Each tab's place in the recipe viewer, crafting then smelting; -1 turns it off.
    pub tabs: [i32; 2],
    /// Hide Items Mode (GuiOverlay.showHiddenItems), which is never saved.
    pub hide_mode: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            overlay: true,
            cheats: false,
            item_ids: false,
            centred_search: false,
            fast_search: false,
            scroll_inverted: false,
            give_command: "/give {0} {1} {2}".into(),
            heal_command: String::new(),
            day_command: "/time set 0".into(),
            night_command: "/time set 13000".into(),
            rain_on_command: String::new(),
            rain_off_command: String::new(),
            draggable_viewer: false,
            viewer_size: [251, 134],
            keys: KEYS.map(|(_, key)| key),
            hidden: HIDDEN.iter().map(|&id| stack(id, 0)).collect(),
            tabs: [0, 1],
            hide_mode: false,
        }
    }
}

impl Config {
    pub fn path() -> std::path::PathBuf {
        crate::settings::root().join("config/HowManyItems.cfg")
    }

    /// Config.init: the file, written first if there is none.
    pub fn load(path: &Path) -> Self {
        match crate::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(_) => {
                let config = Self::default();
                config.save(path);
                config
            }
        }
    }

    pub fn save(&self, path: &Path) {
        let result = path
            .parent()
            .map_or(Ok(()), crate::fs::create_dir_all)
            .and_then(|()| crate::fs::write(path, self.text()));
        if let Err(error) = result {
            eprintln!("HowManyItems config could not be saved: {error}");
        }
    }

    /// Config.readConfig. A bad value leaves its line's setting as it was.
    pub fn parse(text: &str) -> Self {
        let mut config = Self::default();
        let mut hidden_read = false;
        for line in text.lines() {
            let line = line.trim_end_matches('\r');
            if line.is_empty() || line.starts_with("//") {
                continue;
            }
            if let Some(rest) = line.strip_prefix("key_") {
                let mut parts = rest.split(':');
                let name = parts.next().unwrap_or("");
                if let (Some(index), Some(Ok(code))) = (
                    KEYS.iter().position(|(n, _)| *n == name),
                    parts.next().map(str::parse::<u16>),
                ) {
                    config.keys[index] = key_names::key(code);
                }
            } else if let Some(list) = line.strip_prefix("hiddenItems=") {
                if !hidden_read {
                    hidden_read = true;
                    config.hidden = parse_hidden(list);
                }
            } else if line.contains('=') {
                // String.split drops what follows a second "=".
                let mut parts = line.split('=');
                let name = parts.next().unwrap_or("").to_lowercase();
                let value = parts.next();
                config.set(&name, value);
            } else if line.contains(':') {
                let parts: Vec<&str> = line.split(':').collect();
                if parts.len() >= 3 && parts[0].eq_ignore_ascii_case("mod_HowManyItems") {
                    for (k, kind) in TabKind::ALL.into_iter().enumerate() {
                        if kind.name().eq_ignore_ascii_case(parts[1])
                            && let Ok(index) = parts[2].parse()
                        {
                            config.tabs[k] = index;
                        }
                    }
                }
            }
        }
        config.order_tabs();
        config
    }

    fn set(&mut self, name: &str, value: Option<&str>) {
        let flag = value.map(|v| v.eq_ignore_ascii_case("true"));
        let number = value.and_then(|v| v.parse::<i32>().ok());
        let text = value.unwrap_or("").to_owned();
        match name {
            "overlayenabled" => self.overlay = flag.unwrap_or(self.overlay),
            "cheatsenabled" => self.cheats = flag.unwrap_or(self.cheats),
            "showitemids" => self.item_ids = flag.unwrap_or(self.item_ids),
            "centredsearchbar" => self.centred_search = flag.unwrap_or(self.centred_search),
            "fastsearch" => self.fast_search = flag.unwrap_or(self.fast_search),
            "scrollinverted" => self.scroll_inverted = flag.unwrap_or(self.scroll_inverted),
            "mpgivecommand" => self.give_command = text,
            "mphealcommand" => self.heal_command = text,
            "mptimedaycommand" => self.day_command = text,
            "mptimenightcommand" => self.night_command = text,
            "mprainoncommand" => self.rain_on_command = text,
            "mprainoffcommand" => self.rain_off_command = text,
            "recipeviewerdraggablegui" => {
                self.draggable_viewer = flag.unwrap_or(self.draggable_viewer)
            }
            "recipeviewerguiwidth" => self.viewer_size[0] = number.unwrap_or(self.viewer_size[0]),
            "recipeviewerguiheight" => self.viewer_size[1] = number.unwrap_or(self.viewer_size[1]),
            _ => {}
        }
    }

    /// Config.writeConfig.
    pub fn text(&self) -> String {
        let mut lines = vec!["// Config file for HowManyItems".to_owned()];
        let flags = [
            ("overlayEnabled", self.overlay),
            ("cheatsEnabled", self.cheats),
            ("showItemIDs", self.item_ids),
            ("centredSearchBar", self.centred_search),
            ("fastSearch", self.fast_search),
            ("scrollInverted", self.scroll_inverted),
        ];
        lines.extend(flags.iter().map(|(name, value)| format!("{name}={value}")));
        let commands = [
            ("mpGiveCommand", &self.give_command),
            ("mpHealCommand", &self.heal_command),
            ("mpTimeDayCommand", &self.day_command),
            ("mpTimeNightCommand", &self.night_command),
            ("mpRainONCommand", &self.rain_on_command),
            ("mpRainOFFCommand", &self.rain_off_command),
        ];
        lines.extend(
            commands
                .iter()
                .map(|(name, value)| format!("{name}={value}")),
        );
        lines.push(format!(
            "recipeViewerDraggableGui={}",
            self.draggable_viewer
        ));
        lines.push(format!("recipeViewerGuiWidth={}", self.viewer_size[0]));
        lines.push(format!("recipeViewerGuiHeight={}", self.viewer_size[1]));
        // ModLoader keeps the toggle key in HowManyItems' place; it is written here as well.
        for ((name, _), key) in KEYS.iter().zip(self.keys) {
            lines.push(format!("key_{name}:{}", key.map_or(0, key_names::code)));
        }
        lines.push(format!("hiddenItems={}", hidden_text(&self.hidden)));
        lines.push("// Below are the index values for each tab".into());
        lines.push("// Use -1 to disable the tab".into());
        let line = |kind: TabKind, index: i32| format!("mod_HowManyItems:{}:{index}", kind.name());
        for kind in self.tab_order() {
            lines.push(line(kind, self.tab_index(kind)));
        }
        for (k, kind) in TabKind::ALL.into_iter().enumerate() {
            if self.tabs[k] < 0 {
                lines.push(line(kind, -1));
            }
        }
        lines.join("\n")
    }

    fn tab_index(&self, kind: TabKind) -> i32 {
        self.tabs[TabKind::ALL.iter().position(|&k| k == kind).unwrap_or(0)]
    }

    /// mod_HowManyItems.getTabs: the tabs that are on, in their order.
    pub fn tab_order(&self) -> Vec<TabKind> {
        let mut on: Vec<(i32, TabKind)> = TabKind::ALL
            .into_iter()
            .zip(self.tabs)
            .filter(|&(_, index)| index >= 0)
            .map(|(kind, index)| (index, kind))
            .collect();
        on.sort_by_key(|&(index, _)| index);
        on.into_iter().map(|(_, kind)| kind).collect()
    }

    /// Config.orderTabs: the tabs that are on numbered from 0, a tab the file doesn't know
    /// after them, and any other number off.
    fn order_tabs(&mut self) {
        let order = self.tab_order();
        let mut next = order.len() as i32;
        let before = self.tabs;
        for (k, kind) in TabKind::ALL.into_iter().enumerate() {
            self.tabs[k] = match order.iter().position(|&o| o == kind) {
                Some(place) => place as i32,
                None if before[k] == -2 => {
                    next += 1;
                    next - 1
                }
                None => -1,
            };
        }
    }

    /// GuiTabOrder's rows: the tabs that are on, in order, then those that are off.
    pub fn tab_rows(&self) -> [(TabKind, bool); 2] {
        let order = self.tab_order();
        let mut rows = order.iter().map(|&kind| (kind, true)).collect::<Vec<_>>();
        rows.extend(
            TabKind::ALL
                .into_iter()
                .filter(|kind| !order.contains(kind))
                .map(|kind| (kind, false)),
        );
        [rows[0], rows[1]]
    }

    /// Config.tabOrderChanged, when GuiTabOrder closes.
    pub fn set_tab_rows(&mut self, rows: [(TabKind, bool); 2]) {
        for (place, (kind, on)) in rows.into_iter().enumerate() {
            let k = TabKind::ALL.iter().position(|&k| k == kind).unwrap_or(0);
            self.tabs[k] = if on { place as i32 } else { -1 };
        }
        self.order_tabs();
    }

    pub fn key(&self, index: usize) -> Option<KeyCode> {
        self.keys[index]
    }
}

/// `id`, `id:damage` or `id:first-last` entries, as Config.readConfig reads them.
fn parse_hidden(list: &str) -> Vec<ItemStack> {
    let mut hidden = Vec::new();
    for entry in list.split(',').filter(|e| !e.is_empty()) {
        let Some((id, damage)) = entry.split_once(':') else {
            if let Ok(id) = entry.parse() {
                hidden.push(stack(id, 0));
            }
            continue;
        };
        let Ok(id) = id.parse() else {
            continue;
        };
        if let Some((first, last)) = damage.split_once('-') {
            let (Ok(first), Ok(last)) = (first.parse::<u16>(), last.parse::<u16>()) else {
                continue;
            };
            // The mod's loop takes the first damage even when the range is backwards.
            hidden.push(stack(id, first));
            hidden.extend((first.saturating_add(1)..=last).map(|d| stack(id, d)));
        } else if let Ok(damage) = damage.parse() {
            hidden.push(stack(id, damage));
        }
    }
    hidden
}

/// Config.writeConfig's hidden list: runs of damage values for an item with subtypes.
fn hidden_text(hidden: &[ItemStack]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < hidden.len() {
        if i > 0 {
            out.push(',');
        }
        let item = hidden[i];
        out += &item.id.to_string();
        if item_names::has_subtypes(item.id) {
            out += &format!(":{}", item.damage);
            let mut last = item.damage;
            let mut q = i + 1;
            while q < hidden.len() && hidden[q].id == item.id && hidden[q].damage == last + 1 {
                last += 1;
                i = q;
                q += 1;
            }
            if last > item.damage {
                out += &format!("-{last}");
            }
        }
        i += 1;
    }
    out
}

/// How many of an item's damage values are different items in Utils.itemList, which counts
/// them until a name and icon repeat.
fn variants(id: u16) -> u16 {
    match id {
        6 | 17 => 3,
        18 | 263 => 2,
        44 => 4,
        35 | 351 => 16,
        _ => 1,
    }
}

/// Utils.itemList: every item in ID order, and each kind of the items with subtypes; then
/// the mods' blocks and items, each named kind of them, worked out again when the mods'
/// content changes.
pub fn all_items() -> &'static [ItemStack] {
    static LIST: crate::content::Table<Vec<ItemStack>> = crate::content::Table::new();
    LIST.get(|| {
        item_names::ids()
            .flat_map(|id| {
                let mut kinds = own_variants(id)
                    .unwrap_or_else(|| (0..variants(id)).map(|d| (id, d)).collect());
                if id == 44 {
                    kinds.extend(crate::late::slabs().map(|kind| (id, kind)));
                }
                kinds
            })
            .map(|(id, damage)| stack(id, damage))
            .collect()
    })
}

/// The damage values a mod's block or item is listed by: its own, then each it names
/// differently when it has subtypes.
fn own_variants(id: u16) -> Option<Vec<(u16, u16)>> {
    let named: Vec<u16> = if let Some(kind) = u8::try_from(id).ok().and_then(crate::content::kind) {
        // A liquid's blocks have no item, as water's have none in the list.
        if kind.shape == crate::content::Shape::Liquid {
            return Some(Vec::new());
        }
        if !kind.subtypes {
            return Some(vec![(id, 0)]);
        }
        kind.names.iter().map(|(of, _)| u16::from(*of)).collect()
    } else {
        let item = crate::content::item(id)?;
        if !item.subtypes {
            return Some(vec![(id, 0)]);
        }
        (item.names.iter().map(|(of, _)| *of))
            .chain(item.icons.iter().map(|(of, _)| *of))
            .collect()
    };
    let mut damages: Vec<u16> = std::iter::once(0).chain(named).collect();
    damages.sort_unstable();
    damages.dedup();
    Some(damages.into_iter().map(|damage| (id, damage)).collect())
}

/// StringTranslate.translateNamedKey of the item's name: empty for the few without one.
fn translated(item: ItemStack) -> &'static str {
    item_names::name(item).unwrap_or("")
}

/// Utils.getNiceItemName: the name, the unlocalized name for an item without one, and the
/// ID when the config shows IDs.
pub fn nice_name(item: ItemStack, ids: bool) -> String {
    let mut name = match translated(item) {
        "" => match item.id {
            31 => "tile.tallgrass",
            32 => "tile.deadbush",
            93 | 94 => "tile.diode",
            _ => "null",
        },
        name => name,
    }
    .to_owned();
    if ids {
        name += &id_text(item);
    }
    name
}

fn id_text(item: ItemStack) -> String {
    if item_names::has_subtypes(item.id) {
        format!(" {}:{}", item.id, item.damage)
    } else {
        format!(" {}", item.id)
    }
}

/// java.text.MessageFormat with whole numbers and no grouping, as the multiplayer give
/// command is formatted: `{n}` is an argument, quotes make text literal, and `''` is a quote.
pub fn message_format(pattern: &str, args: &[String]) -> String {
    let mut out = String::new();
    let mut chars = pattern.chars().peekable();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        match c {
            '\'' if chars.peek() == Some(&'\'') => {
                chars.next();
                out.push('\'');
            }
            '\'' => quoted = !quoted,
            '{' if !quoted => {
                let mut index = String::new();
                for c in chars.by_ref() {
                    if c == '}' {
                        break;
                    }
                    index.push(c);
                }
                if let Some(arg) = index.trim().parse::<usize>().ok().and_then(|i| args.get(i)) {
                    out += arg;
                } else {
                    out += &format!("{{{index}}}");
                }
            }
            c => out.push(c),
        }
    }
    out
}

/// What the client does for the overlay or the recipe viewer.
#[derive(Debug, PartialEq)]
pub enum Effect {
    /// The click goes on to the container under the overlay.
    Pass,
    /// GuiScreen.mouseClicked's button sound.
    Sound,
    /// Singleplayer: InventoryPlayer.addItemStackToInventory.
    Give(ItemStack),
    /// Multiplayer: one of the config's commands, said in chat.
    Chat(String),
    /// Singleplayer: what the cursor holds now.
    Cursor(Option<ItemStack>),
    /// The trash's right click: random.click, and what the cursor holds now.
    TrashOne(Option<ItemStack>),
    Day,
    Night,
    Rain,
    Heal,
    /// Shift on the trash with nothing held: every slot of the container emptied.
    ClearWindow,
    /// Shift on the trash with an item held: every slot with that item emptied.
    ClearMatching(ItemStack),
    /// The settings button.
    Options,
    /// The recipe viewer opened over the game.
    Opened,
    /// The recipe viewer shut: back to its container, or to the game.
    CloseViewer,
    /// The inventory key in the recipe viewer: its container shuts too.
    CloseAll,
    /// The viewer's "+": back to the container, then this recipe set out in its grid.
    Setup(Vec<Option<ItemStack>>, bool),
}

/// The client's state the overlay reads.
pub struct Context<'a> {
    /// The GUI's size and the pointer, in its units.
    pub size: [i32; 2],
    pub mouse: [i32; 2],
    pub shift: bool,
    pub multiplayer: bool,
    pub raining: bool,
    pub username: &'a str,
    pub cursor: Option<ItemStack>,
    /// The open container: its ID, kind and slots.
    pub window: Option<(u8, u8, &'a [Option<ItemStack>])>,
    /// The player's own window 0 slots, for a recipe viewer opened over the game.
    pub player_slots: &'a [Option<ItemStack>],
    /// What the container's slot under the pointer holds.
    pub slot_item: Option<ItemStack>,
}

/// Where everything is (GuiOverlay.initGui and drawScreen).
struct Layout {
    w: i32,
    h: i32,
    /// The canvas: its left edge, width and height.
    left: i32,
    width: i32,
    height: i32,
    search: [i32; 4],
    options: [i32; 4],
    next: [i32; 4],
    prev: [i32; 4],
    /// Day, night, rain and heal.
    cheats: [Option<[i32; 4]>; 4],
    trash: Option<[i32; 4]>,
}

impl Layout {
    fn new(config: &Config, ctx: &Context<'_>, x_size: i32) -> Self {
        let [w, h] = ctx.size;
        let k = (w - x_size) / 2 + 1;
        let (mut search_x, mut search_w) = (k + x_size + 1, w - k - x_size - BUTTON - 2);
        if config.centred_search {
            search_x -= x_size;
            search_w = x_size - BUTTON - 3;
        }
        let third = (w - k - x_size) / 3;
        let sp = !ctx.multiplayer;
        let cheat =
            |shown: bool, x: i32| (config.cheats && shown).then_some([x, 0, BUTTON, BUTTON]);
        Self {
            w,
            h,
            left: (w - x_size) / 2 + x_size + 1,
            width: w - (w - x_size) / 2 - x_size - 1,
            height: h - BUTTON * 2 + if config.centred_search { BUTTON } else { 0 },
            search: [search_x, h - BUTTON + 1, search_w, BUTTON - 4],
            options: [search_x + search_w + 1, h - BUTTON - 1, BUTTON, BUTTON],
            next: [w - third, 0, third, BUTTON],
            prev: [k + x_size, 0, third, BUTTON],
            cheats: [
                cheat(sp || !config.day_command.is_empty(), 0),
                cheat(sp || !config.night_command.is_empty(), BUTTON),
                cheat(
                    sp || !config.rain_off_command.is_empty() || !config.rain_on_command.is_empty(),
                    BUTTON * 2,
                ),
                cheat(sp || !config.heal_command.is_empty(), BUTTON * 3),
            ],
            trash: (config.cheats && sp).then_some([0, h - BUTTON - 1, 60, BUTTON]),
        }
    }

    /// GuiTextField.setMaxStringLength: none at 0.
    fn max_search(&self) -> i32 {
        (self.search[2] - 10) / 6
    }

    /// The space the items take, where a held item is deleted in cheat mode.
    fn in_canvas(&self, [x, y]: [i32; 2]) -> bool {
        let (gap_x, gap_y) = ((self.width % 18) / 2, (self.height % 18) / 2);
        x > self.left + gap_x
            && y > self.h - BUTTON + gap_y - self.height
            && x < self.w - gap_x
            && y > BUTTON + gap_y
            && y < BUTTON + self.height
    }

    /// GuiOverlay's itemsPerPage: the whole list when none fit.
    fn per_page(&self, len: usize) -> usize {
        let fit = (self.height / 18) * ((self.width - self.width % 18) / 18);
        if fit <= 0 { len } else { fit as usize }
    }
}

/// The screen the overlay is drawn for: a different one starts it afresh, as GuiOverlay is
/// made again for each GuiContainer and size.
#[derive(Clone, Copy, PartialEq)]
struct Screen {
    window: Option<(u8, u8)>,
    viewer: Option<[i32; 2]>,
    size: [i32; 2],
}

pub struct ItemBrowser {
    /// GuiOverlay.currentItems: what the search left.
    items: Vec<ItemStack>,
    /// GuiOverlay.prevSearches.
    previous: Vec<Vec<ItemStack>>,
    pub search: String,
    last_search: String,
    pub focused: bool,
    index: usize,
    /// Hide Items Mode: the item a drag started on.
    dragging_from: Option<ItemStack>,
    pub viewer: Option<RecipeViewer>,
    /// The container the viewer was opened over: its ID and kind.
    viewer_window: Option<(u8, u8)>,
    screen: Option<Screen>,
    /// GuiOverlay.lastKeyTimeout: fast search lets the key that opened the screen go by.
    opened: Instant,
    focus_cooldown: Instant,
    delete_all_wait: Instant,
    /// The left button is down.
    pub left_down: bool,
    /// The config changed and wants saving.
    pub dirty: bool,
    /// The mods' content the list was made from (`content::epoch`): another remakes it.
    epoch: u64,
}

impl ItemBrowser {
    pub fn new(config: &Config) -> Self {
        let now = Instant::now();
        let mut browser = Self {
            items: Vec::new(),
            previous: Vec::new(),
            search: String::new(),
            last_search: String::new(),
            focused: false,
            index: 0,
            dragging_from: None,
            viewer: None,
            viewer_window: None,
            screen: None,
            opened: now,
            focus_cooldown: now,
            delete_all_wait: now,
            left_down: false,
            dirty: false,
            epoch: 0,
        };
        browser.reset(config);
        browser
    }

    /// GuiOverlay.getCurrentList.
    fn current_list(&mut self, source: &[ItemStack], config: &Config) -> Vec<ItemStack> {
        self.index = 0;
        let shown = |item: &&ItemStack| config.hide_mode || !config.hidden.contains(item);
        if !self.search.is_empty() {
            let search = self.search.to_lowercase();
            source
                .iter()
                .filter(|item| translated(**item).trim().to_lowercase().contains(&search))
                .filter(shown)
                .copied()
                .collect()
        } else {
            all_items().iter().filter(shown).copied().collect()
        }
    }

    /// GuiOverlay.resetItems.
    pub fn reset(&mut self, config: &Config) {
        self.epoch = crate::content::epoch();
        self.items = self.current_list(all_items(), config);
        self.previous.clear();
    }

    /// GuiOverlay.clearSearchBox.
    fn clear_search(&mut self, config: &Config) {
        self.search.clear();
        self.reset(config);
    }

    /// GuiOverlay.keyTyped after the search changed: a longer search narrows the list, a
    /// shorter one goes back to the list it narrowed.
    fn searched(&mut self, config: &Config) {
        let (now, before) = (
            self.search.chars().count(),
            self.last_search.chars().count(),
        );
        if now > before {
            let items = std::mem::take(&mut self.items);
            self.items = self.current_list(&items, config);
            self.previous.push(items);
        } else if now == 0 {
            self.reset(config);
        } else if now < before {
            self.items = match self.previous.pop() {
                Some(items) => items,
                None => self.current_list(all_items(), config),
            };
        }
        self.last_search.clone_from(&self.search);
    }

    /// GuiTextField.textboxKeyTyped.
    fn type_key(&mut self, key: KeyCode, text: Option<&str>, max: i32) {
        if key == KeyCode::Backspace {
            self.search.pop();
        }
        for c in text.unwrap_or("").chars() {
            let len = self.search.chars().count() as i32;
            if crate::gui::beta_character(c) && (len < max || max == 0) {
                self.search.push(c);
            }
        }
    }

    /// GuiTextField's Ctrl+V: what fits of 32 characters, whatever the box's own limit.
    pub fn paste(&mut self, config: &Config, text: &str) {
        if !self.focused {
            return;
        }
        let room = 32usize.saturating_sub(self.search.chars().count());
        self.search.extend(text.chars().take(room));
        self.searched(config);
    }

    fn x_size(&self) -> i32 {
        self.viewer.as_ref().map_or(176, |v| v.size[0])
    }

    pub fn active(&self, ctx: &Context<'_>) -> bool {
        ctx.window.is_some() || self.viewer.is_some()
    }

    fn shown(&self, config: &Config, ctx: &Context<'_>) -> bool {
        config.overlay && self.active(ctx)
    }

    /// The screen changed: the search lets go, as a new GuiOverlay starts unfocused. The
    /// viewer shuts when the container it was opened over has gone.
    fn sync(&mut self, ctx: &Context<'_>) {
        let window = ctx.window.map(|(id, kind, _)| (id, kind));
        if self.viewer.is_some() && self.viewer_window != window {
            self.viewer = None;
        }
        let screen = Screen {
            window,
            viewer: self.viewer.as_ref().map(|v| v.size),
            size: ctx.size,
        };
        if self.screen != Some(screen) {
            self.opened = Instant::now() + Duration::from_millis(200);
            self.screen = Some(screen);
            self.focused = false;
            self.dragging_from = None;
        }
        if !self.active(ctx) {
            self.screen = None;
        }
    }

    /// Fast search waits until a fresh screen has been up 200 ms.
    fn fresh(&self) -> bool {
        Instant::now() < self.opened
    }

    fn settle(&mut self, layout: &Layout) {
        // GuiOverlay.drawScreen: once everything fits, the list starts from the top.
        let fits = (layout.height / 18) * (layout.width / 18);
        if !self.items.is_empty()
            && fits > self.items.len() as i32
            && self
                .slots(layout)
                .last()
                .is_some_and(|s| s.0 == self.items.len() - 1)
        {
            self.index = 0;
        }
    }

    /// The items on this page: index, and slot position.
    fn slots(&self, layout: &Layout) -> Vec<(usize, i32, i32, i32, i32)> {
        let (mut x, mut y) = (0, 0);
        let mut slots = Vec::new();
        for i in self.index..self.items.len() {
            if (x + 1) * 18 > layout.width {
                y += 1;
                x = 0;
            }
            if (y + 1) * 18 > layout.height {
                break;
            }
            let slot_x = (layout.width % 18) / 2 + layout.left + x * 18 - 1;
            let slot_y = y * 18 - 1 + (layout.height % 18) / 2 + BUTTON;
            slots.push((i, slot_x, slot_y, x, y));
            x += 1;
        }
        slots
    }

    /// GuiOverlay.hoverItem: the list's item under the pointer.
    fn hovered(&self, layout: &Layout, [px, py]: [i32; 2]) -> Option<usize> {
        let (gap_x, gap_y) = ((layout.width % 18) / 2, (layout.height % 18) / 2);
        let column = (px - gap_x - layout.left + 1) / 18;
        let row = (py - gap_y - BUTTON) / 18;
        if px + 2 <= layout.left + gap_x || py < BUTTON + gap_y - 1 {
            return None;
        }
        self.slots(layout)
            .into_iter()
            .find(|&(_, _, _, x, y)| x == column && y == row)
            .map(|s| s.0)
    }

    fn next_page(&mut self, layout: &Layout) {
        self.index += layout.per_page(self.items.len());
        if self.index > self.items.len() {
            self.index = 0;
        }
    }

    fn previous_page(&mut self, layout: &Layout) {
        let per_page = layout.per_page(self.items.len()).max(1);
        if self.index > 0 {
            self.index = self.index.saturating_sub(per_page);
        } else {
            self.index = self.items.len() - self.items.len() % per_page;
        }
    }

    /// The buttons that are there and can be pressed, with what each does.
    fn buttons(&self, layout: &Layout) -> Vec<([i32; 4], Button)> {
        let mut buttons = vec![(layout.options, Button::Options)];
        if layout.per_page(self.items.len()) < self.items.len() {
            buttons.push((layout.next, Button::Next));
            buttons.push((layout.prev, Button::Prev));
        }
        let cheats = [Button::Day, Button::Night, Button::Rain, Button::Heal];
        for (rect, button) in layout.cheats.iter().zip(cheats) {
            if let Some(rect) = rect {
                buttons.push((*rect, button));
            }
        }
        if let Some(rect) = layout.trash {
            buttons.push((rect, Button::Trash));
        }
        buttons
    }

    /// GuiOverlay.mouseOverUI.
    fn over_ui(&self, layout: &Layout, ctx: &Context<'_>) -> bool {
        self.buttons(layout)
            .iter()
            .any(|(rect, _)| inside(ctx.mouse, *rect))
            || inside(ctx.mouse, layout.search)
            || ctx.mouse[0] > (self.x_size() + ctx.size[0]) / 2
    }

    /// The block whose recipes Shift on the settings button shows (TabUtils.getItemFromGui).
    fn station(&self, config: &Config, ctx: &Context<'_>) -> Option<ItemStack> {
        if self.viewer.is_some() || config.tab_order().is_empty() {
            return None;
        }
        match ctx.window.map(|w| w.1) {
            Some(1) => Some(stack(crate::block::CRAFTING_TABLE.into(), 0)),
            Some(2) => Some(stack(crate::block::FURNACE.into(), 0)),
            _ => None,
        }
    }

    /// mod_HowManyItems.pushRecipe: into the open viewer, or a new one.
    fn push_recipe(
        &mut self,
        config: &Config,
        ctx: &Context<'_>,
        item: Option<ItemStack>,
        uses: bool,
    ) -> Vec<Effect> {
        if ctx.cursor.is_some() {
            return Vec::new();
        }
        if let Some(viewer) = &mut self.viewer {
            viewer.push(item, uses);
            return Vec::new();
        }
        if self.focused {
            return Vec::new();
        }
        let parent = ctx.window.map(|w| w.1);
        self.open(RecipeViewer::open(item, uses, parent, config), ctx)
    }

    fn open(&mut self, viewer: Option<RecipeViewer>, ctx: &Context<'_>) -> Vec<Effect> {
        let Some(viewer) = viewer else {
            return Vec::new();
        };
        self.viewer = Some(viewer);
        self.viewer_window = ctx.window.map(|(id, kind, _)| (id, kind));
        if ctx.window.is_none() {
            vec![Effect::Opened]
        } else {
            Vec::new()
        }
    }

    /// The "Show All Recipes" key over the game (mod_HowManyItems.OnTickInGame).
    pub fn open_all(&mut self, config: &Config, ctx: &Context<'_>) -> Vec<Effect> {
        if self.viewer.is_some() || config.tab_order().is_empty() {
            return Vec::new();
        }
        self.open(RecipeViewer::open(None, false, None, config), ctx)
    }

    /// A mouse button went down while a container or the viewer is open.
    pub fn press(&mut self, config: &mut Config, ctx: &Context<'_>, button: u8) -> Vec<Effect> {
        self.sync(ctx);
        if button == 0 {
            self.left_down = true;
        }
        if self.shown(config, ctx) {
            let layout = Layout::new(config, ctx, self.x_size());
            self.settle(&layout);
            if self.over_ui(&layout, ctx) {
                return self.click_overlay(config, ctx, &layout, button);
            }
            // GuiOverlay.onTick: a click elsewhere takes the search box's focus.
            self.focused = false;
        }
        self.click_screen(ctx, button)
    }

    /// The click on the screen under the overlay: the viewer, or the container.
    fn click_screen(&mut self, ctx: &Context<'_>, button: u8) -> Vec<Effect> {
        let Some(viewer) = &mut self.viewer else {
            return vec![Effect::Pass];
        };
        let slots = ctx.window.map_or(ctx.player_slots, |w| w.2);
        match viewer.click(ctx.mouse, button, ctx.size[0], ctx.size[1], slots) {
            recipe_viewer::Outcome::Setup(cells) => {
                vec![Effect::Sound, Effect::Setup(cells, ctx.shift)]
            }
            _ => Vec::new(),
        }
    }

    /// GuiOverlay.mouseClicked.
    fn click_overlay(
        &mut self,
        config: &mut Config,
        ctx: &Context<'_>,
        layout: &Layout,
        button: u8,
    ) -> Vec<Effect> {
        let had_viewer = self.viewer.is_some();
        self.focused = inside(ctx.mouse, layout.search);
        let hovered = self.hovered(layout, ctx.mouse);
        let item = hovered.map(|i| self.items[i]);
        let mut effects = Vec::new();
        if let Some(item) = item
            && ctx.cursor.is_none()
        {
            if config.hide_mode {
                if ctx.shift {
                    self.toggle_following(config, hovered.unwrap_or(0));
                } else {
                    self.dragging_from = Some(item);
                    if button != 0 {
                        // The drag only waits for the left button.
                        self.end_drag(config, Some(item));
                    }
                }
            } else if config.cheats {
                if button <= 1 {
                    let count = if button == 0 {
                        crate::registry::max_stack(item.id)
                    } else {
                        1
                    };
                    if !ctx.multiplayer {
                        effects.push(Effect::Give(ItemStack { count, ..item }));
                    } else if !config.give_command.is_empty() {
                        // HowManyItems' default command has no damage, so every log,
                        // wool and dye came as the first kind; the kind goes with the ID
                        // unless the command places `{3}` itself.
                        let id = if item.damage != 0 && !config.give_command.contains("{3}") {
                            format!("{}:{}", item.id, item.damage)
                        } else {
                            item.id.to_string()
                        };
                        let args = [
                            ctx.username.to_owned(),
                            id,
                            count.to_string(),
                            item.damage.to_string(),
                        ];
                        effects.push(Effect::Chat(message_format(&config.give_command, &args)));
                    }
                }
            } else {
                effects.extend(self.push_recipe(config, ctx, Some(item), button == 1));
            }
        }
        let held = ctx.cursor;
        if let Some(held) = held
            && !ctx.multiplayer
            && config.cheats
            && (item.is_some() || layout.in_canvas(ctx.mouse))
        {
            if button == 0 {
                effects.push(Effect::Cursor(None));
            } else if button == 1 {
                effects.push(Effect::Cursor(less_one(held)));
            }
        } else if let Some(held) = held
            && config.cheats
            && !ctx.multiplayer
            && button == 1
            && layout.trash.is_some_and(|t| inside(ctx.mouse, t))
        {
            effects.push(Effect::TrashOne(less_one(held)));
        } else {
            let pressed = self
                .buttons(layout)
                .into_iter()
                .find(|(rect, _)| inside(ctx.mouse, *rect));
            if let Some((_, pressed)) = pressed {
                if button == 0 {
                    effects.push(Effect::Sound);
                    effects.extend(self.button(config, ctx, layout, pressed));
                }
                return effects;
            }
            if !inside(ctx.mouse, layout.search) {
                if had_viewer {
                    effects.extend(self.click_screen(ctx, button));
                } else {
                    effects.push(Effect::Pass);
                }
            }
        }
        effects
    }

    /// GuiOverlay.actionPerformed.
    fn button(
        &mut self,
        config: &Config,
        ctx: &Context<'_>,
        layout: &Layout,
        button: Button,
    ) -> Vec<Effect> {
        let mp = ctx.multiplayer;
        let chat = |command: &str| vec![Effect::Chat(command.to_owned())];
        match button {
            Button::Next => self.next_page(layout),
            Button::Prev => self.previous_page(layout),
            Button::Options if ctx.shift && !config.tab_order().is_empty() => {
                return match self.station(config, ctx) {
                    Some(station) => {
                        let parent = ctx.window.map(|w| w.1);
                        let viewer = RecipeViewer::open_station(station, parent, config);
                        self.open(viewer, ctx)
                    }
                    None => self.push_recipe(config, ctx, None, true),
                };
            }
            Button::Options => return vec![Effect::Options],
            Button::Day if mp => return chat(&config.day_command),
            Button::Night if mp => return chat(&config.night_command),
            Button::Rain if mp => {
                return chat(if ctx.raining {
                    &config.rain_off_command
                } else {
                    &config.rain_on_command
                });
            }
            // HowManyItems never sends its heal command; it is sent here.
            Button::Heal if mp => return chat(&config.heal_command),
            Button::Day => return vec![Effect::Day],
            Button::Night => return vec![Effect::Night],
            Button::Rain => return vec![Effect::Rain],
            Button::Heal => return vec![Effect::Heal],
            Button::Trash => {
                let now = Instant::now();
                match ctx.cursor {
                    None if ctx.shift && self.viewer.is_none() && now > self.delete_all_wait => {
                        return vec![Effect::ClearWindow];
                    }
                    None => {}
                    Some(held) => {
                        let mut effects = Vec::new();
                        if ctx.shift {
                            effects.push(Effect::ClearMatching(held));
                            self.delete_all_wait = now + Duration::from_secs(1);
                        }
                        effects.push(Effect::Cursor(None));
                        return effects;
                    }
                }
            }
        }
        Vec::new()
    }

    /// Shift in Hide Items Mode: this item and those after it with its ID, hidden or shown
    /// as this one wasn't.
    fn toggle_following(&mut self, config: &mut Config, from: usize) {
        let first = self.items[from];
        let hide = !config.hidden.contains(&first);
        for &item in self.items[from..].iter().take_while(|i| i.id == first.id) {
            set_hidden(config, item, hide);
        }
        self.dirty = true;
    }

    /// GuiOverlay.drawScreen once the button is up: everything from the drag's first item to
    /// this one hidden or shown, as the first was not. Let go away from the items, the drag
    /// takes in its first item alone.
    fn end_drag(&mut self, config: &mut Config, to: Option<ItemStack>) {
        let Some(from) = self.dragging_from.take() else {
            return;
        };
        let position = |item: ItemStack| self.items.iter().position(|&i| i == item);
        let (Some(a), Some(b)) = (position(from), position(to.unwrap_or(from))) else {
            return;
        };
        let hide = !config.hidden.contains(&from);
        for &item in &self.items[a.min(b)..=a.max(b)] {
            set_hidden(config, item, hide);
        }
        self.dirty = true;
    }

    /// A mouse button came up.
    pub fn release(&mut self, config: &mut Config, ctx: &Context<'_>, button: u8) {
        self.sync(ctx);
        if button != 0 {
            return;
        }
        self.left_down = false;
        if self.dragging_from.is_some() {
            let layout = Layout::new(config, ctx, self.x_size());
            let to = self.hovered(&layout, ctx.mouse).map(|i| self.items[i]);
            self.end_drag(config, to);
        }
        if let Some(size) = self.viewer.as_mut().and_then(RecipeViewer::release)
            && config.draggable_viewer
        {
            config.viewer_size = size;
            self.dirty = true;
        }
    }

    /// The pointer moved: the viewer's corner follows a drag.
    pub fn moved(&mut self, ctx: &Context<'_>) {
        if let Some(viewer) = &mut self.viewer {
            viewer.drag(ctx.mouse, ctx.size[0], ctx.size[1]);
        }
    }

    /// GuiOverlay and GuiRecipeViewer.handleMouseInput: a notch of the wheel turns a page.
    pub fn wheel(&mut self, config: &Config, ctx: &Context<'_>, steps: i32) {
        self.sync(ctx);
        let forward = |up: bool| up != config.scroll_inverted;
        if self.shown(config, ctx) {
            let layout = Layout::new(config, ctx, self.x_size());
            if self.over_ui(&layout, ctx) {
                if ctx.mouse[0] > layout.left {
                    for _ in 0..steps.unsigned_abs() {
                        if forward(steps > 0) {
                            self.next_page(&layout);
                        } else {
                            self.previous_page(&layout);
                        }
                    }
                }
                return;
            }
        }
        if let Some(viewer) = &mut self.viewer {
            for _ in 0..steps.unsigned_abs() {
                viewer.scroll(forward(steps > 0));
            }
        }
    }

    /// A key went down while a container or the viewer is open. False when the client's own
    /// keys should have it too.
    pub fn key(
        &mut self,
        config: &mut Config,
        ctx: &Context<'_>,
        key: KeyCode,
        text: Option<&str>,
        repeat: bool,
        inventory: bool,
    ) -> (Vec<Effect>, bool) {
        self.sync(ctx);
        let shown = self.shown(config, ctx);
        let layout = Layout::new(config, ctx, self.x_size());
        if shown {
            self.settle(&layout);
        }
        // GuiOverlay.keyTyped: the focused search box takes every key.
        if self.focused && shown {
            if key == KeyCode::Escape {
                self.focused = false;
            } else {
                self.type_key(key, text, layout.max_search());
            }
            self.searched(config);
            return (Vec::new(), true);
        }
        if repeat {
            return (Vec::new(), false);
        }
        let k = Some(key);
        let slot_item = match &self.viewer {
            Some(viewer) => viewer.slot_item(ctx.mouse, ctx.size[0], ctx.size[1]),
            None => ctx.slot_item,
        };
        let list_item = shown
            .then(|| self.hovered(&layout, ctx.mouse))
            .flatten()
            .map(|i| self.items[i]);
        // Fast search: a key that types something focuses the box first.
        let allowed = text
            .and_then(|t| t.chars().next())
            .is_some_and(crate::gui::beta_character)
            || (key == KeyCode::Backspace && !self.search.is_empty());
        if shown
            && config.fast_search
            && !self.fresh()
            && !inventory
            && k != config.keys[ALL]
            && k != config.keys[TOGGLE]
            && allowed
            && ((slot_item.is_none() && list_item.is_none())
                || (k != config.keys[RECIPES] && k != config.keys[USES]))
            && (self.viewer.is_none() || k != config.keys[PREVIOUS])
        {
            self.focused = true;
            self.type_key(key, text, layout.max_search());
            self.searched(config);
            return (Vec::new(), true);
        }
        let mut effects = Vec::new();
        let now = Instant::now();
        let fast_focus = shown && config.fast_search;
        // mod_HowManyItems.OnTickInGUI, one key at a time.
        if k == config.keys[RECIPES] || k == config.keys[USES] {
            let uses = k == config.keys[USES];
            let tab = self
                .viewer
                .as_ref()
                .and_then(|v| v.hovered(ctx.mouse, ctx.size[0], ctx.size[1]));
            match slot_item.or(list_item).or(tab) {
                Some(item) => effects.extend(self.push_recipe(config, ctx, Some(item), uses)),
                None if fast_focus => self.focused = !self.focused,
                None => {}
            }
        } else if k == config.keys[PREVIOUS] {
            if let Some(viewer) = &mut self.viewer {
                if viewer.pop() {
                    self.viewer = None;
                    effects.push(Effect::CloseViewer);
                }
            } else if fast_focus && !self.search.is_empty() {
                self.focused = !self.focused;
            }
        } else if config.keys[CLEAR] == config.keys[FOCUS] && k == config.keys[CLEAR] {
            if shown && now > self.focus_cooldown {
                self.focus_cooldown = now + Duration::from_millis(800);
                if !self.focused {
                    self.clear_search(config);
                }
                self.focused = !self.focused;
            }
        } else if k == config.keys[CLEAR] {
            self.clear_search(config);
        } else if k == config.keys[FOCUS] {
            if shown && now > self.focus_cooldown {
                self.focus_cooldown = now + Duration::from_millis(800);
                self.focused = !self.focused;
            }
        } else if k == config.keys[ALL] && k.is_some() {
            effects.extend(self.push_recipe(config, ctx, None, false));
        }
        // mod_HowManyItems.KeyboardEvent.
        if k == config.keys[TOGGLE] && k.is_some() && !self.focused {
            config.overlay = !config.overlay;
            self.dirty = true;
        }
        // GuiRecipeViewer.keyTyped.
        if let Some(viewer) = &mut self.viewer {
            match viewer.key(key, inventory) {
                recipe_viewer::Outcome::Close => {
                    self.viewer = None;
                    effects.push(Effect::CloseViewer);
                    return (effects, true);
                }
                recipe_viewer::Outcome::CloseAll => {
                    self.viewer = None;
                    effects.push(Effect::CloseAll);
                    return (effects, true);
                }
                _ => {}
            }
            if matches!(key, KeyCode::ArrowLeft | KeyCode::ArrowRight) {
                return (effects, true);
            }
        }
        (effects, false)
    }

    /// The overlay and the viewer, drawn over the container; then the tooltip, which goes
    /// over the held item.
    pub fn build(
        &mut self,
        config: &mut Config,
        ctx: &Context<'_>,
        b: &mut Builder<'_>,
    ) -> Option<(String, [i32; 2])> {
        self.sync(ctx);
        // A mod added or took away blocks or items: the search starts again from them all.
        if self.epoch != crate::content::epoch() {
            self.reset(config);
        }
        let mut tooltip = None;
        if let Some(viewer) = &self.viewer {
            let slots = ctx.window.map_or(ctx.player_slots, |w| w.2);
            viewer.build(b, ctx.size[0], ctx.size[1], ctx.mouse, slots, &mut tooltip);
            // GuiContainer.drawScreen: the name of the item under the pointer.
            if let Some(item) = viewer.slot_item(ctx.mouse, ctx.size[0], ctx.size[1]) {
                // An item's name is in the chosen language.
                let _translating = crate::lang::translating();
                crate::tooltip::name(b, translated(item), ctx.mouse, ctx.size);
            }
        }
        if !self.shown(config, ctx) {
            return tooltip;
        }
        let layout = Layout::new(config, ctx, self.x_size());
        self.settle(&layout);
        let tooltip = self.draw_overlay(config, ctx, &layout, b).or(tooltip);
        tooltip.map(|(text, mouse)| {
            let at = place_tooltip(b, &text, mouse, layout.w);
            (text, at)
        })
    }

    fn draw_overlay(
        &mut self,
        config: &Config,
        ctx: &Context<'_>,
        layout: &Layout,
        b: &mut Builder<'_>,
    ) -> Option<(String, [i32; 2])> {
        let mouse = ctx.mouse;
        let shift = ctx.shift && !config.tab_order().is_empty();
        let station = self.station(config, ctx);
        let paging = layout.per_page(self.items.len()) < self.items.len();
        // The settings button: a gear, red in cheat mode; with Shift, what it would show.
        draw_button(b, layout.options, "", true, mouse);
        let [ox, oy, ..] = layout.options;
        match (shift, station) {
            (true, Some(station)) => b.item(station, (ox + 2) as f32, (oy + 2) as f32),
            (true, None) => b.item(stack(340, 0), (ox + 2) as f32, (oy + 2) as f32),
            _ => icon(
                b,
                [ox, oy],
                &GEAR,
                if config.cheats {
                    [0.86, 0.2, 0.2]
                } else {
                    [0.75; 3]
                },
            ),
        }
        draw_button(b, layout.next, "Next", paging, mouse);
        draw_button(b, layout.prev, "Prev", paging, mouse);
        let arts = [&SUN, &MOON, &CLOUD, &HEART];
        let colors = [
            [1., 0.86, 0.25],
            [0.88, 0.88, 0.75],
            [0.8; 3],
            [0.85, 0.1, 0.1],
        ];
        for ((rect, art), color) in layout.cheats.iter().zip(arts).zip(colors) {
            if let Some(rect) = *rect {
                draw_button(b, rect, "", true, mouse);
                icon(b, [rect[0], rect[1]], art, color);
                if std::ptr::eq(art, &CLOUD) {
                    icon(b, [rect[0], rect[1]], &DROPS, [0.3, 0.45, 1.]);
                }
            }
        }
        if let Some(trash) = layout.trash {
            draw_button(
                b,
                trash,
                if shift { "Delete ALL" } else { "Trash" },
                true,
                mouse,
            );
        }
        self.draw_search(b, layout);
        let hovered = self.hovered(layout, mouse);
        let hover = hovered.map(|i| self.items[i]);
        let hidden = |item: ItemStack| config.hidden.contains(&item);
        let white = ([1.; 3], 64. / 255.);
        let green = ([0.4, 205. / 255., 0.], 170. / 255.);
        let light_red = ([229. / 255., 0., 0.], 170. / 255.);
        let dark_red = ([229. / 255., 0., 0.], 128. / 255.);
        let position = |item: ItemStack| self.items.iter().position(|&i| i == item);
        for (i, x, y, ..) in self.slots(layout) {
            let item = self.items[i];
            let from = self.dragging_from;
            let color = if hovered == Some(i) {
                Some(if !hidden(item) {
                    if !config.hide_mode {
                        white
                    } else if from.is_none_or(|f| !hidden(f)) {
                        light_red
                    } else {
                        green
                    }
                } else if from.is_none_or(hidden) {
                    green
                } else {
                    light_red
                })
            } else if let Some(h) = hover
                && config.hide_mode
                && position(h).is_some_and(|p| p < i)
                && h.id == item.id
                && ctx.shift
                && !self.left_down
            {
                Some(if hidden(h) { green } else { light_red })
            } else if hidden(item) && from.is_none() {
                Some(dark_red)
            } else if let (true, Some(f), Some(h)) = (config.hide_mode, from, hover) {
                let (a, z) = (position(f).unwrap_or(0), position(h).unwrap_or(0));
                if (a <= i && i < z) || (a >= i && i > z) {
                    Some(if hidden(f) { green } else { light_red })
                } else {
                    hidden(item).then_some(dark_red)
                }
            } else {
                None
            };
            if let Some((rgb, alpha)) = color {
                b.alpha([x as f32, y as f32, 18., 18.], rgb, alpha);
            }
            b.item(item, (x + 1) as f32, (y + 1) as f32);
            b.item_overlay(item, (x + 1) as f32, (y + 1) as f32);
        }
        let per_page = layout.per_page(self.items.len()).max(1);
        let page = if per_page < self.items.len() || self.index + per_page <= self.items.len() {
            self.index / per_page
        } else {
            0
        };
        let label = format!("{}/{}", page + 1, self.items.len() / per_page + 1);
        let x = layout.w - layout.width / 2 - b.width(&label) as i32 / 2;
        b.text(&label, x as f32, 6., [1.; 3]);
        self.tooltip(config, ctx, layout, b, hover)
    }

    /// GuiTextField.drawTextBox; GuiOverlay never ticks it, so the cursor doesn't blink.
    fn draw_search(&self, b: &mut Builder<'_>, layout: &Layout) {
        let [x, y, w, h] = layout.search.map(|v| v as f32);
        b.solid([x - 1., y - 1., w + 2., h + 2.], [160. / 255.; 3]);
        b.solid([x, y, w, h], [0.; 3]);
        let text = format!("{}{}", self.search, if self.focused { "_" } else { "" });
        b.text(&text, x + 4., y + ((h - 8.) / 2.).floor(), [224. / 255.; 3]);
    }

    /// GuiOverlay.drawScreen's tooltip: what the item, button or held item would do.
    fn tooltip(
        &self,
        config: &Config,
        ctx: &Context<'_>,
        layout: &Layout,
        b: &mut Builder<'_>,
        hover: Option<ItemStack>,
    ) -> Option<(String, [i32; 2])> {
        let mouse = ctx.mouse;
        let held = ctx.cursor;
        let hidden = |item: ItemStack| config.hidden.contains(&item);
        let over = |rect: Option<[i32; 4]>| rect.is_some_and(|r| inside(mouse, r));
        let sp_cheats = config.cheats && !ctx.multiplayer;
        let tabs = !config.tab_order().is_empty();
        let text = if let (None, Some(item)) = (held, hover) {
            if !config.hide_mode {
                nice_name(item, config.item_ids)
            } else if self.dragging_from.is_some_and(|f| f != item) {
                if hidden(item) {
                    "Unhide selected items".into()
                } else {
                    "Hide selected items".into()
                }
            } else if ctx.shift && item_names::has_subtypes(item.id) {
                if hidden(item) {
                    "Unhide all items with same ID and higher dmg".into()
                } else {
                    "Hide all items with same ID and higher dmg".into()
                }
            } else if hidden(item) {
                format!("Unhide {}", nice_name(item, config.item_ids))
            } else {
                format!("Hide {}", nice_name(item, config.item_ids))
            }
        } else if let Some(held) = held
            && config.cheats
            && (hover.is_some() || layout.in_canvas(mouse))
        {
            format!("Delete {}", nice_name(held, config.item_ids))
        } else if inside(mouse, layout.options) {
            match (ctx.shift && tabs, self.station(config, ctx)) {
                (false, _) => "Settings".into(),
                (true, Some(station)) => format!("View {} Recipes", nice_name(station, false)),
                (true, None) => "View All Recipes".into(),
            }
        } else if sp_cheats && over(layout.cheats[0]) {
            "Set time to day".into()
        } else if sp_cheats && over(layout.cheats[1]) {
            "Set time to night".into()
        } else if sp_cheats && over(layout.cheats[2]) {
            "Toggle rain".into()
        } else if sp_cheats && over(layout.cheats[3]) {
            "Heal".into()
        } else if sp_cheats && over(layout.trash) {
            match (held, ctx.shift) {
                (None, true) => "Delete ALL Items".into(),
                (None, false) => "Drag item here to delete".into(),
                (Some(held), true) => format!("Delete ALL {}", nice_name(held, config.item_ids)),
                (Some(held), false) => format!("Delete {}", nice_name(held, config.item_ids)),
            }
        } else {
            String::new()
        };
        if !text.is_empty() {
            return Some((text, mouse));
        }
        // The container's own tooltip again where the overlay's items covered it, then the
        // ID after it.
        let item = match &self.viewer {
            Some(viewer) => viewer.slot_item(mouse, ctx.size[0], ctx.size[1]),
            None => ctx.slot_item,
        };
        let (None, Some(item)) = (held, item) else {
            return None;
        };
        // Measure and redraw the same localized name as the container underneath.
        let _translating = crate::lang::translating();
        let name = translated(item);
        if crate::tooltip::style() == crate::tooltip::Style::Modern {
            // Release 1.6.4's box is drawn whole over the overlay, the ID on a line under the
            // name.
            if name.is_empty() {
                return Some((nice_name(item, config.item_ids), mouse));
            }
            let mut lines = vec![name.to_owned()];
            if config.item_ids {
                lines.push(format!("\u{a7}7{}", id_text(item).trim_start()));
            }
            crate::tooltip::draw(b, &lines, mouse, ctx.size);
            return None;
        }
        let [px, py] = mouse;
        let width = b.width(name) as i32;
        if px + 9 <= layout.left && px + width + 15 > layout.left {
            let right = px + width + 15;
            b.alpha(
                [
                    layout.left as f32,
                    (py - 15) as f32,
                    (right - layout.left) as f32,
                    14.,
                ],
                [0.; 3],
                192. / 255.,
            );
            b.text(name, (px + 12) as f32, (py - 12) as f32, [1.; 3]);
        }
        if name.is_empty() {
            return Some((nice_name(item, config.item_ids), mouse));
        }
        if config.item_ids {
            let id = id_text(item);
            let id_width = b.width(&id) as i32;
            b.alpha(
                [
                    (px + width + 15) as f32,
                    (py - 15) as f32,
                    id_width as f32,
                    14.,
                ],
                [0.; 3],
                192. / 255.,
            );
            b.text(&id, (px + width + 12) as f32, (py - 12) as f32, [1.; 3]);
        }
        None
    }
}

fn set_hidden(config: &mut Config, item: ItemStack, hide: bool) {
    let position = config.hidden.iter().position(|&h| h == item);
    match (hide, position) {
        (true, None) => config.hidden.push(item),
        (false, Some(p)) => {
            config.hidden.remove(p);
        }
        _ => {}
    }
}

/// One fewer of the held stack; none rather than an empty stack.
fn less_one(held: ItemStack) -> Option<ItemStack> {
    (held.count > 1).then_some(ItemStack {
        count: held.count - 1,
        ..held
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Button {
    Options,
    Next,
    Prev,
    Day,
    Night,
    Rain,
    Heal,
    Trash,
}

fn inside(mouse: [i32; 2], [x, y, w, h]: [i32; 4]) -> bool {
    mouse[0] >= x && mouse[1] >= y && mouse[0] < x + w && mouse[1] < y + h
}

/// GuiOverlay's tooltip placement: kept inside the screen's right edge and below its top.
fn place_tooltip(b: &Builder<'_>, text: &str, [mut x, mut y]: [i32; 2], w: i32) -> [i32; 2] {
    let width = b.width(text) as i32;
    if x + width + 12 > w - 3 {
        x -= x + width + 12 - w + 2;
    }
    if y - 15 < 0 {
        y = 15;
    }
    [x, y]
}

/// Utils.drawStoredToolTip, at a place `place_tooltip` gave on a screen `size`: in the style
/// every tooltip is drawn in (`tooltip`).
pub fn draw_tooltip(b: &mut Builder<'_>, text: &str, at: [i32; 2], size: [i32; 2]) {
    // An item's name is in the chosen language.
    let _translating = crate::lang::translating();
    crate::tooltip::name(b, text, at, size);
}

/// GuiButtonHMI: gui.png's button in four corners, so it can be smaller than 20 high.
pub fn draw_button(
    b: &mut Builder<'_>,
    rect: [i32; 4],
    label: &str,
    enabled: bool,
    mouse: [i32; 2],
) {
    let [x, y, w, h] = rect.map(|v| v as f32);
    let hovered = inside(mouse, rect);
    let v = 46.
        + 20.
            * if !enabled {
                0.
            } else if hovered {
                2.
            } else {
                1.
            };
    let (half_w, half_h) = ((w / 2.).floor(), (h / 2.).floor());
    b.sprite([x, y, half_w, h], [0., v, half_w, h], 4.);
    b.sprite(
        [x + half_w, y, half_w, half_h],
        [200. - half_w, v, half_w, half_h],
        4.,
    );
    b.sprite(
        [x, y + half_h, half_w, half_h],
        [0., v + 20. - half_h, half_w, half_h],
        4.,
    );
    b.sprite(
        [x + half_w, y + half_h, half_w, half_h],
        [200. - half_w, v + 20. - half_h, half_w, half_h],
        4.,
    );
    if !label.is_empty() {
        let color = if !enabled {
            [160. / 255.; 3]
        } else if hovered {
            [1., 1., 160. / 255.]
        } else {
            [224. / 255.; 3]
        };
        b.center(label, x + half_w, y + ((h - 8.) / 2.).floor(), color);
    }
}

/// The viewer's "+": HowManyItems' button, 12 square.
pub fn button(b: &mut Builder<'_>, rect: [i32; 4], label: &str, enabled: bool, mouse: [i32; 2]) {
    draw_button(b, rect, label, enabled, mouse);
}

/// Icons for HowManyItems' buttons, drawn here as its icons.png is the mod's own: twelve
/// rows of twelve, centred in a 20 square button, with a shadow.
type Art = [&'static str; 12];
const GEAR: Art = [
    ".....##.....",
    "..#..##..#..",
    ".##########.",
    "..########..",
    "..###..###..",
    "####....####",
    "####....####",
    "..###..###..",
    "..########..",
    ".##########.",
    "..#..##..#..",
    ".....##.....",
];
const SUN: Art = [
    ".....##.....",
    ".#...##...#.",
    "..#......#..",
    "....####....",
    "...######...",
    "##.######.##",
    "##.######.##",
    "...######...",
    "....####....",
    "..#......#..",
    ".#...##...#.",
    ".....##.....",
];
const MOON: Art = [
    "....#####...",
    "...###......",
    "..###.......",
    "..##........",
    ".###........",
    ".###........",
    ".###........",
    ".###........",
    "..##........",
    "..###.......",
    "...###......",
    "....#####...",
];
const CLOUD: Art = [
    "....####....",
    "..########..",
    ".##########.",
    "############",
    "############",
    ".##########.",
    "............",
    "............",
    "............",
    "............",
    "............",
    "............",
];
const DROPS: Art = [
    "............",
    "............",
    "............",
    "............",
    "............",
    "............",
    "............",
    ".#..#..#..#.",
    "#..#..#..#..",
    "............",
    "..#..#..#..#",
    ".#..#..#..#.",
];
const HEART: Art = [
    "............",
    "............",
    "..##....##..",
    ".####..####.",
    "############",
    "############",
    ".##########.",
    "..########..",
    "...######...",
    "....####....",
    ".....##.....",
    "............",
];
pub const UP: Art = [
    "............",
    "............",
    "............",
    ".....##.....",
    "....####....",
    "...######...",
    "..########..",
    ".##########.",
    "............",
    "............",
    "............",
    "............",
];
pub const DOWN: Art = [
    "............",
    "............",
    "............",
    "............",
    ".##########.",
    "..########..",
    "...######...",
    "....####....",
    ".....##.....",
    "............",
    "............",
    "............",
];

pub fn icon(b: &mut Builder<'_>, [x, y]: [i32; 2], art: &Art, color: [f32; 3]) {
    let shadow = color.map(|c| c / 4.);
    for (offset, tint) in [(1., shadow), (0., color)] {
        for (row, line) in art.iter().enumerate() {
            for (column, c) in line.chars().enumerate() {
                if c == '#' {
                    b.solid(
                        [
                            (x + 4 + column as i32) as f32 + offset,
                            (y + 4 + row as i32) as f32 + offset,
                            1.,
                            1.,
                        ],
                        tint,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
