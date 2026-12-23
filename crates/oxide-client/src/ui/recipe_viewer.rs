//! HowManyItems' recipe viewer (GuiRecipeViewer): the crafting and furnace recipes that make an
//! item, or the ones it is used in, a page at a time in place of the open container.
use crate::{biome::JavaRandom, hud::Builder, inventory::ItemStack, item_browser, item_names};

const EDGE: i32 = 4;
const TAB_WIDTH: i32 = 27;
const PLUS: i32 = 12;
/// The panel and the chosen tab's grey, and an unchosen tab's.
const PANEL_GREY: [f32; 3] = [198. / 255.; 3];
const TAB_GREY: [f32; 3] = [139. / 255.; 3];
/// Under each recipe background. In a container screen, crafting.png and furnace.png sit on
/// the world as drawWorldBackground dims it, and packs such as Legacypack leave their slots
/// transparent to show it. Over the light panel those slots would wash out, so they get
/// about the dimmed world's grey instead. Opaque backgrounds cover it entirely.
const RECIPE_BACKDROP: [f32; 3] = [32. / 255.; 3];

fn stack(id: u16, damage: u16) -> ItemStack {
    ItemStack {
        id,
        count: 1,
        damage,
        enchants: Default::default(),
    }
}

/// HowManyItems' two vanilla tabs (TabCrafting and TabSmelting).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabKind {
    Crafting,
    Smelting,
}

impl TabKind {
    pub const ALL: [Self; 2] = [Self::Crafting, Self::Smelting];

    /// Tab.getTabItem: the block the tab is named and drawn after.
    pub fn item(self) -> ItemStack {
        match self {
            Self::Crafting => stack(crate::block::CRAFTING_TABLE.into(), 0),
            Self::Smelting => stack(crate::block::FURNACE.into(), 0),
        }
    }
    pub fn name(self) -> &'static str {
        item_names::name(self.item()).unwrap_or("")
    }
    /// Tab.WIDTH and HEIGHT, then MIN_PADDING_X and Y.
    fn size(self) -> [i32; 4] {
        match self {
            Self::Crafting => [118, 56, 3, 4],
            Self::Smelting => [84, 56, 3, 3],
        }
    }
    /// The slots of one recipe, output first.
    fn slots(self) -> &'static [[i32; 2]] {
        match self {
            Self::Crafting => &[
                [96, 23],
                [2, 5],
                [20, 5],
                [38, 5],
                [2, 23],
                [20, 23],
                [38, 23],
                [2, 41],
                [20, 41],
                [38, 41],
            ],
            Self::Smelting => &[[62, 23], [2, 5], [2, 41]],
        }
    }
    /// Tab.equivalentCraftingStations: the furnace counts lit as well.
    fn stations(self) -> &'static [(u16, u16)] {
        match self {
            Self::Crafting => &[(crate::block::CRAFTING_TABLE as u16, 0)],
            Self::Smelting => &[
                (crate::block::FURNACE as u16, 0),
                (crate::block::FURNACE_LIT as u16, 0),
            ],
        }
    }
    /// The texture (a UI layer) and where in it the recipe's background is.
    fn texture(self) -> (f32, [f32; 2]) {
        match self {
            Self::Crafting => (28., [28., 15.]),
            Self::Smelting => (29., [54., 15.]),
        }
    }
}

/// TabSmelting's fuels: a stick, coal, a lava bucket, a sapling and the wooden blocks other
/// than signs, doors and the locked chest, one of them drawn at random under each recipe.
const FUELS: [u16; 15] = [280, 263, 327, 6, 5, 17, 25, 47, 53, 54, 58, 72, 84, 85, 96];

/// Beta's furnace recipes, then the mods'.
fn smelting_list() -> &'static [(u16, ItemStack)] {
    static LIST: crate::content::Table<Vec<(u16, ItemStack)>> = crate::content::Table::new();
    LIST.get(|| {
        let own = crate::content::current().into_iter().flat_map(|content| {
            content
                .smelting
                .iter()
                .map(|(&input, &output)| (input, output))
        });
        crate::registry::smelting_list()
            .iter()
            .copied()
            .chain(own)
            .collect()
    })
}

enum Entry {
    /// An index into crafting::shown_recipes.
    Crafting(usize),
    /// A furnace result and its input, which takes the filter's damage as TabSmelting's does.
    Smelting(ItemStack, ItemStack),
}

struct Tab {
    kind: TabKind,
    recipes: Vec<Entry>,
    /// Tab.size: none shows no tab.
    size: usize,
    last_index: usize,
}

impl Tab {
    fn new(kind: TabKind) -> Self {
        Self {
            kind,
            recipes: Vec::new(),
            size: 0,
            last_index: 0,
        }
    }

    /// Tab.updateRecipes: what makes `filter`, or what uses it; everything without one. A
    /// crafting station's uses are every recipe of its tab.
    fn update(&mut self, filter: Option<ItemStack>, uses: bool) {
        self.select(filter, uses);
        if self.size == 0
            && uses
            && let Some(f) = filter
            && self.kind.stations().contains(&(f.id, f.damage))
        {
            self.select(None, uses);
        }
    }

    fn select(&mut self, filter: Option<ItemStack>, uses: bool) {
        let subtypes = item_names::has_subtypes;
        self.recipes = match self.kind {
            TabKind::Crafting => crate::crafting::shown_recipes()
                .iter()
                .enumerate()
                .filter(|(_, r)| {
                    let Some(f) = filter else {
                        return true;
                    };
                    let out = r.output;
                    if !uses && f.id == out.id && (out.damage == f.damage || !subtypes(out.id)) {
                        return true;
                    }
                    uses && r.ingredients.iter().flatten().any(|&(id, damage)| {
                        f.id == id
                            && if r.shaped {
                                !(subtypes(id) && damage != i32::from(f.damage) && damage >= 0)
                            } else {
                                damage == i32::from(f.damage) || damage < 0 || !subtypes(id)
                            }
                    })
                })
                .map(|(i, _)| Entry::Crafting(i))
                .collect(),
            TabKind::Smelting => {
                self.last_index = 0;
                let damage = filter.map_or(0, |f| f.damage);
                smelting_list()
                    .iter()
                    .filter_map(|&(input, output)| {
                        let input = stack(input, damage);
                        let shown = match filter {
                            None => true,
                            Some(f) if uses => input.id == f.id,
                            Some(f) => {
                                output.id == f.id
                                    && (output.damage == f.damage || !subtypes(output.id))
                            }
                        };
                        shown.then_some(Entry::Smelting(output, input))
                    })
                    .collect()
            }
        };
        self.size = self.recipes.len();
    }

    /// Tab.getItems: the stacks of each recipe on the page starting at `index`.
    fn items(
        &self,
        index: usize,
        per_page: usize,
        filter: Option<ItemStack>,
        random: &mut JavaRandom,
    ) -> Vec<Vec<Option<ItemStack>>> {
        // A recipe's "any damage" shows the filter's damage when it is the filter's item.
        let shown = |(id, damage): (u16, i32)| {
            if damage >= 0 {
                stack(id, damage as u16)
            } else {
                stack(id, filter.filter(|f| f.id == id).map_or(0, |f| f.damage))
            }
        };
        self.recipes
            .iter()
            .skip(index)
            .take(per_page)
            .map(|entry| match *entry {
                Entry::Crafting(i) => {
                    let recipe = &crate::crafting::shown_recipes()[i];
                    let mut cells = vec![None; 10];
                    cells[0] = Some(recipe.output);
                    for (k, ingredient) in recipe.ingredients.iter().enumerate() {
                        let cell = if recipe.shaped {
                            k % recipe.width + k / recipe.width * 3
                        } else {
                            k
                        };
                        cells[cell + 1] = ingredient.map(shown);
                    }
                    cells
                }
                Entry::Smelting(output, input) => vec![
                    Some(output),
                    Some(input),
                    Some(stack(FUELS[random.int(FUELS.len() as u32)], 0)),
                ],
            })
            .collect()
    }
}

/// What the viewer asks of the client after a click or key.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Nothing,
    /// GuiRecipeViewer.displayParent: back to the container or the game.
    Close,
    /// The inventory key: the container shuts as well.
    CloseAll,
    /// The "+" button: back to the container, then lay out this recipe in its grid.
    Setup(Vec<Option<ItemStack>>),
}

pub struct RecipeViewer {
    tabs: Vec<Tab>,
    current: usize,
    filter: Vec<Option<ItemStack>>,
    previous_tabs: Vec<usize>,
    previous_pages: Vec<usize>,
    previous_uses: Vec<bool>,
    index: usize,
    new_list: bool,
    page: Vec<Vec<Option<ItemStack>>>,
    /// xSize and ySize.
    pub size: [i32; 2],
    /// The open container's window kind; none when the viewer opened from the game.
    pub parent: Option<u8>,
    dragging: bool,
    draggable: bool,
    random: JavaRandom,
}

impl RecipeViewer {
    fn new(parent: Option<u8>, config: &item_browser::Config) -> Option<Self> {
        let tabs: Vec<Tab> = config.tab_order().into_iter().map(Tab::new).collect();
        if tabs.is_empty() {
            return None;
        }
        let size = if config.draggable_viewer {
            config.viewer_size
        } else if parent.is_some() {
            // GuiContainer's xSize, and its default ySize less 80.
            [176, 86]
        } else {
            [254, 136]
        };
        let seed = web_time::SystemTime::now()
            .duration_since(web_time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as i64);
        Some(Self {
            tabs,
            current: 0,
            filter: Vec::new(),
            previous_tabs: Vec::new(),
            previous_pages: Vec::new(),
            previous_uses: Vec::new(),
            index: 0,
            new_list: true,
            page: Vec::new(),
            size,
            parent,
            dragging: false,
            draggable: config.draggable_viewer,
            random: JavaRandom::new(seed),
        })
    }

    /// The recipes for `item` (its uses with `uses`), or all of them without one. None when
    /// there are none, as the viewer shuts again at once.
    pub fn open(
        item: Option<ItemStack>,
        uses: bool,
        parent: Option<u8>,
        config: &item_browser::Config,
    ) -> Option<Self> {
        let mut viewer = Self::new(parent, config)?;
        viewer.push(item, uses);
        (!viewer.filter.is_empty()).then_some(viewer)
    }

    /// Shift on the settings button over a crafting table or furnace: that block's recipes.
    pub fn open_station(
        station: ItemStack,
        parent: Option<u8>,
        config: &item_browser::Config,
    ) -> Option<Self> {
        let mut viewer = Self::new(parent, config)?;
        viewer.push_station(station);
        (!viewer.filter.is_empty()).then_some(viewer)
    }

    fn per_page(&self) -> usize {
        let [no_x, no_y, ..] = self.grid(self.current);
        (no_x * no_y) as usize
    }

    /// How many recipes fit across and down, and the space left over each way.
    fn grid(&self, tab: usize) -> [i32; 4] {
        let [width, height, pad_x, pad_y] = self.tabs[tab].kind.size();
        let inner = [self.size[0] - 2 * EDGE, self.size[1] - 2 * EDGE];
        [
            (inner[0] / (width + pad_x)).max(1),
            (inner[1] / (height + pad_y)).max(1),
            inner[0] % (width + pad_x),
            inner[1] % (height + pad_y),
        ]
    }

    /// InventoryRecipeViewer.setIndex: an index past either end wraps round to the other.
    fn set_index(&mut self, i: i64) -> usize {
        if self.index as i64 == i && !self.new_list {
            return i as usize;
        }
        let per_page = self.per_page();
        let size = self.tabs[self.current].size;
        let mut i = if size as f64 / per_page as f64 > 1. {
            i
        } else {
            0
        };
        self.new_list = false;
        if i < 0 {
            i = if !size.is_multiple_of(per_page) {
                (size - size % per_page) as i64
            } else {
                (size - per_page) as i64
            };
        } else if i >= size as i64 {
            i = 0;
        }
        let i = i.max(0) as usize;
        if let Some(&filter) = self.filter.last() {
            self.page = self.tabs[self.current].items(i, per_page, filter, &mut self.random);
        }
        self.tabs[self.current].last_index = i;
        i
    }

    fn turn(&mut self, forward: bool) {
        let per_page = self.per_page() as i64;
        let next = self.index as i64 + if forward { per_page } else { -per_page };
        self.index = self.set_index(next);
    }

    fn new_tab(&mut self, tab: usize) {
        self.current = tab;
        self.new_list = true;
        self.index = self.set_index(self.tabs[tab].last_index as i64);
    }

    fn remember(&mut self, filter: Option<ItemStack>, uses: bool) {
        self.filter.push(filter);
        self.previous_tabs.push(self.current);
        self.previous_pages
            .push(self.index / self.per_page() * self.per_page());
        self.previous_uses.push(uses);
        self.new_list = true;
    }

    /// GuiRecipeViewer.push: a new filter, unless it is the one already shown.
    pub fn push(&mut self, item: Option<ItemStack>, uses: bool) {
        let top = self.filter.last().copied();
        if top.is_some_and(|f| f.is_none()) && item.is_none() {
            return;
        }
        let changed = match (top, item) {
            (None, _) => true,
            _ if self.previous_uses.last() != Some(&uses) => true,
            (Some(None), Some(_)) | (Some(Some(_)), None) => true,
            (Some(Some(f)), Some(i)) => {
                i.id != f.id || (i.damage != f.damage && item_names::has_subtypes(i.id))
            }
            (Some(None), None) => false,
        };
        if !changed {
            return;
        }
        let filter = item.map(|i| stack(i.id, i.damage));
        self.remember(filter, uses);
        for tab in &mut self.tabs {
            tab.update(filter, uses);
        }
        self.after_push();
    }

    /// GuiRecipeViewer.pushTabBlock: only the tabs that block works.
    fn push_station(&mut self, station: ItemStack) {
        self.remember(None, true);
        for tab in &mut self.tabs {
            if tab.kind.stations().contains(&(station.id, station.damage)) {
                tab.update(None, false);
            } else {
                tab.size = 0;
            }
        }
        self.after_push();
    }

    /// GuiRecipeViewer.postPush: move to the first tab with recipes, or forget a filter with
    /// none and show the last one again.
    fn after_push(&mut self) {
        if self.tabs[self.current].size == 0 {
            if let Some(tab) = self.tabs.iter().position(|t| t.size > 0) {
                self.new_tab(tab);
            } else {
                self.filter.pop();
                self.previous_tabs.pop();
                self.previous_pages.pop();
                self.previous_uses.pop();
                if let (Some(&filter), Some(&uses)) =
                    (self.filter.last(), self.previous_uses.last())
                {
                    for tab in &mut self.tabs {
                        tab.update(filter, uses);
                    }
                    self.new_list = true;
                    self.index = self.set_index(self.index as i64);
                } else {
                    self.new_list = false;
                }
                return;
            }
        }
        self.index = self.set_index(0);
    }

    /// GuiRecipeViewer.pop: back to the last filter. True when there is none left.
    pub fn pop(&mut self) -> bool {
        self.filter.pop();
        self.previous_uses.pop();
        let (Some(&filter), Some(&uses)) = (self.filter.last(), self.previous_uses.last()) else {
            return true;
        };
        for tab in &mut self.tabs {
            tab.update(filter, uses);
        }
        let tab = self.previous_tabs.pop().unwrap_or(0);
        self.new_tab(tab);
        self.new_list = true;
        let page = self.previous_pages.pop().unwrap_or(0);
        self.index = self.set_index(page as i64);
        false
    }

    /// The panel's top left corner.
    fn origin(&self, w: i32, h: i32) -> [i32; 2] {
        [(w - self.size[0]) / 2, (h - self.size[1]) / 2]
    }

    /// The tabs that have recipes, as drawn: index and left edge.
    fn shown_tabs(&self, x: i32) -> Vec<(usize, i32)> {
        let mut count = 0;
        let mut shown = Vec::new();
        for (z, tab) in self.tabs.iter().enumerate() {
            if tab.size > 0 {
                if (count + 1) * TAB_WIDTH < self.size[0] {
                    shown.push((z, x + count * TAB_WIDTH));
                }
                count += 1;
            }
        }
        shown
    }

    /// Where each recipe on the page goes, relative to the panel.
    fn recipe_positions(&self) -> Vec<[i32; 2]> {
        let tab = &self.tabs[self.current];
        let [width, height, ..] = tab.kind.size();
        let [mut no_x, mut no_y, gap_x, gap_y] = self.grid(self.current);
        if tab.size == 1 {
            (no_x, no_y) = (1, 1);
        }
        let mut positions = Vec::new();
        for column in 0..no_x {
            for row in 0..no_y {
                if positions.len() >= self.page.len() {
                    return positions;
                }
                let mut x = EDGE + gap_x / 4 + column * (self.size[0] - gap_x / 2) / no_x;
                let mut y = EDGE + gap_y / 4 + row * (self.size[1] - gap_y / 2) / no_y;
                if no_x == 1 {
                    x = (self.size[0] - width) / 2;
                }
                if no_y == 1 {
                    y = (self.size[1] - height) / 2;
                }
                positions.push([x, y]);
            }
        }
        positions
    }

    /// TabCrafting.drawSetupRecipeButton: at a crafting table, or for a recipe that fits the
    /// inventory's two by two grid.
    fn can_setup(&self, cells: &[Option<ItemStack>]) -> bool {
        if self.tabs[self.current].kind != TabKind::Crafting {
            return false;
        }
        match self.parent {
            Some(1) => true,
            Some(4) | None => (3..10).all(|i| i == 4 || i == 5 || cells[i].is_none()),
            _ => false,
        }
    }

    /// The slot under the pointer: recipe and cell.
    fn slot_at(&self, mouse: [i32; 2], w: i32, h: i32) -> Option<(usize, usize, [i32; 2])> {
        let [x, y] = self.origin(w, h);
        let slots = self.tabs[self.current].kind.slots();
        for (recipe, [px, py]) in self.recipe_positions().into_iter().enumerate() {
            for (cell, [sx, sy]) in slots.iter().enumerate() {
                let [sx, sy] = [x + px + sx, y + py + sy];
                if mouse[0] >= sx - 1
                    && mouse[0] < sx + 17
                    && mouse[1] >= sy - 1
                    && mouse[1] < sy + 17
                {
                    return Some((recipe, cell, [sx, sy]));
                }
            }
        }
        None
    }

    /// The stack under the pointer, then a tab's block (GuiRecipeViewer.getHoverItem).
    pub fn hovered(&self, mouse: [i32; 2], w: i32, h: i32) -> Option<ItemStack> {
        if let Some((recipe, cell, _)) = self.slot_at(mouse, w, h) {
            return self.page[recipe][cell];
        }
        let [x, y] = self.origin(w, h);
        let mut count = 0;
        for tab in &self.tabs {
            if tab.size > 0 {
                if mouse[0] > x + count * TAB_WIDTH + 6
                    && mouse[0] < x + (count + 1) * TAB_WIDTH - 6
                    && mouse[1] > y - 16
                    && mouse[1] < y
                {
                    return Some(tab.kind.item());
                }
                count += 1;
            }
        }
        None
    }

    /// A slot's stack, for the item tooltip.
    pub fn slot_item(&self, mouse: [i32; 2], w: i32, h: i32) -> Option<ItemStack> {
        self.slot_at(mouse, w, h)
            .and_then(|(recipe, cell, _)| self.page[recipe][cell])
    }

    fn plus_button(&self, x: i32, y: i32, position: [i32; 2]) -> [i32; 4] {
        let _ = self;
        [x + position[0] + 56, y + position[1] + 46, PLUS, PLUS]
    }

    /// GuiRecipeViewer.mouseClicked.
    pub fn click(
        &mut self,
        mouse: [i32; 2],
        button: u8,
        w: i32,
        h: i32,
        slots: &[Option<ItemStack>],
    ) -> Outcome {
        let [x, y] = self.origin(w, h);
        if button == 0 {
            for (recipe, position) in self.recipe_positions().into_iter().enumerate() {
                let cells = &self.page[recipe];
                if self.can_setup(cells)
                    && inside(mouse, self.plus_button(x, y, position))
                    && missing(cells, slots).iter().all(|m| !m)
                {
                    return Outcome::Setup(cells.clone());
                }
            }
        }
        if let Some(item) = self.slot_item(mouse, w, h) {
            self.push(Some(item), button == 1);
            return Outcome::Nothing;
        }
        let [xs, ys] = self.size;
        if self.draggable
            && button == 0
            && mouse[0] - xs + 10 > x
            && mouse[0] - xs - 4 < x
            && mouse[1] - ys + 10 > y
            && mouse[1] - ys - 4 < y
        {
            self.dragging = true;
        } else if mouse[0] > x && mouse[0] < x + xs && mouse[1] > y + 4 && mouse[1] < y + ys + 4 {
            self.turn(button == 0);
        } else if button == 0 {
            for (tab, left) in self.shown_tabs(x) {
                if mouse[0] + 1 > left
                    && mouse[0] - TAB_WIDTH < left
                    && mouse[1] + 21 > y
                    && mouse[1] - 3 < y
                    && tab != self.current
                {
                    self.new_tab(tab);
                    break;
                }
            }
        }
        Outcome::Nothing
    }

    /// GuiRecipeViewer.mouseMovedOrUp while resizing: the corner follows the pointer.
    pub fn drag(&mut self, mouse: [i32; 2], w: i32, h: i32) -> bool {
        if !self.dragging {
            return false;
        }
        let [x, y] = self.origin(w, h);
        let [width, height, ..] = self.tabs[self.current].kind.size();
        if mouse[0] - x > width + 2 * EDGE {
            self.size[0] = mouse[0] - x;
        }
        if mouse[1] - y > height + 2 * EDGE {
            self.size[1] = mouse[1] - y;
        }
        self.new_list = true;
        self.index = self.set_index(self.index as i64);
        true
    }

    /// The button came up: the size it was dragged to, to keep.
    pub fn release(&mut self) -> Option<[i32; 2]> {
        std::mem::take(&mut self.dragging).then_some(self.size)
    }

    /// The wheel, a notch at a time.
    pub fn scroll(&mut self, forward: bool) {
        self.turn(forward);
    }

    /// GuiRecipeViewer.keyTyped: the arrows turn pages; Escape or the inventory key leave.
    pub fn key(&mut self, key: winit::keyboard::KeyCode, inventory: bool) -> Outcome {
        use winit::keyboard::KeyCode;
        match key {
            KeyCode::ArrowRight => self.turn(true),
            KeyCode::ArrowLeft => self.turn(false),
            KeyCode::Escape => return Outcome::Close,
            _ if inventory => return Outcome::CloseAll,
            _ => {}
        }
        Outcome::Nothing
    }

    pub fn build(
        &self,
        b: &mut Builder<'_>,
        w: i32,
        h: i32,
        mouse: [i32; 2],
        slots: &[Option<ItemStack>],
        tooltip: &mut Option<(String, [i32; 2])>,
    ) {
        crate::menus::world_background(b, w as f32, h as f32);
        let [x, y] = self.origin(w, h);
        // The background is drawn three below the slots, as GuiRecipeViewer draws it.
        let top = y + 3;
        let [xs, ys] = self.size;
        let shown = self.shown_tabs(x);
        for &(tab, left) in &shown {
            if tab != self.current {
                tab_background(b, [left, top - 25], false);
                b.item(
                    self.tabs[tab].kind.item(),
                    (left + 6) as f32,
                    (top - 18) as f32,
                );
            }
        }
        panel(b, [x, top, xs, ys]);
        for &(tab, left) in &shown {
            if tab == self.current {
                tab_background(b, [left, top - 25], true);
                if left == x {
                    // GuiRecipeViewer: the first tab's left side runs straight into the panel's.
                    frame_art(b, [x, top], &["kwwf"; 5], PANEL_GREY);
                }
                b.item(
                    self.tabs[tab].kind.item(),
                    (left + 6) as f32,
                    (top - 18) as f32,
                );
            }
        }
        if self.draggable {
            grip(b, [x + xs - 29, top + ys - 29]);
        }
        let kind = self.tabs[self.current].kind;
        let (mode, [u, v]) = kind.texture();
        let [width, height, ..] = kind.size();
        let positions = self.recipe_positions();
        for (recipe, &[px, py]) in positions.iter().enumerate() {
            let rect = [
                (x + px) as f32,
                (top + py) as f32,
                width as f32,
                height as f32,
            ];
            b.solid(rect, RECIPE_BACKDROP);
            b.sprite(rect, [u, v, width as f32, height as f32], mode);
            for (cell, [sx, sy]) in kind.slots().iter().enumerate() {
                if let Some(stack) = self.page[recipe][cell] {
                    let (ix, iy) = ((x + px + sx) as f32, (y + py + sy) as f32);
                    b.item(stack, ix, iy);
                    b.item_overlay(stack, ix, iy);
                }
            }
        }
        // GuiContainer.drawScreen: the slot under the pointer lightens.
        if let Some((_, _, [sx, sy])) = self.slot_at(mouse, w, h) {
            b.alpha([sx as f32, sy as f32, 16., 16.], [1.; 3], 128. / 255.);
        }
        for (recipe, &position) in positions.iter().enumerate() {
            let cells = &self.page[recipe];
            if !self.can_setup(cells) {
                continue;
            }
            let rect = self.plus_button(x, y, position);
            let missing = missing(cells, slots);
            let hovered = inside(mouse, rect);
            item_browser::button(b, rect, "+", missing.iter().all(|m| !m), mouse);
            if hovered {
                for (i, &absent) in missing.iter().enumerate() {
                    let [sx, sy] = kind.slots()[i + 1];
                    if absent {
                        b.alpha(
                            [
                                (x + position[0] + sx) as f32,
                                (y + position[1] + sy) as f32,
                                16.,
                                16.,
                            ],
                            [236. / 255., 28. / 255., 18. / 255.],
                            128. / 255.,
                        );
                    }
                }
            }
        }
        let per_page = self.per_page();
        let size = self.tabs[self.current].size;
        if size as f64 / per_page as f64 > 1. {
            let label = format!(
                "{} / {}",
                self.index / per_page + 1,
                (size.max(1) - 1) / per_page + 1
            );
            let lx = x + xs - 4 - b.width(&label) as i32;
            b.text_plain(&label, lx as f32, (y + 10) as f32, [64. / 255.; 3]);
        }
        for &(tab, left) in &shown {
            if mouse[0] > left + 6
                && mouse[0] < left + TAB_WIDTH - 6
                && mouse[1] > y - 16
                && mouse[1] < y
            {
                *tooltip = Some((self.tabs[tab].kind.name().into(), mouse));
            }
        }
    }
}

/// TabCrafting.itemsInInventory: which ingredients the container's slots (the output aside)
/// can't supply, one item each.
pub fn missing(cells: &[Option<ItemStack>], slots: &[Option<ItemStack>]) -> Vec<bool> {
    let mut have: Vec<Option<ItemStack>> = slots.to_vec();
    if let Some(output) = have.first_mut() {
        *output = None;
    }
    cells[1..]
        .iter()
        .map(|cell| {
            let Some(item) = cell else {
                return false;
            };
            match have
                .iter_mut()
                .flatten()
                .find(|s| s.count > 0 && matches(**s, *item))
            {
                Some(s) => {
                    s.count -= 1;
                    false
                }
                None => true,
            }
        })
        .collect()
}

/// An ingredient as TabCrafting matches it: the same item, and the same damage when the
/// damage names a different item.
fn matches(slot: ItemStack, item: ItemStack) -> bool {
    slot.id == item.id && (slot.damage == item.damage || !item_names::has_subtypes(item.id))
}

/// Container slots a recipe's grid uses, by cell: the crafting table's nine, or the
/// inventory's two by two.
fn grid_slot(cell: usize, inventory: bool) -> Option<i16> {
    if !inventory {
        return Some(cell as i16 + 1);
    }
    let (row, column) = (cell / 3, cell % 3);
    (row < 2 && column < 2).then_some((1 + row * 2 + column) as i16)
}

/// Clicking a container, as TabCrafting.setupRecipe does it.
pub trait Clicker {
    fn slots(&self) -> Vec<Option<ItemStack>>;
    fn cursor(&self) -> Option<ItemStack>;
    /// One window click, predicted at once. False when it could not be made.
    fn click(&mut self, slot: i16, button: u8, shift: bool) -> bool;
}

/// TabCrafting.recipeStackSize: with shift, as many of the recipe as the slots have for every
/// stackable ingredient.
fn stack_target(cells: &[Option<ItemStack>], slots: &[Option<ItemStack>]) -> u8 {
    let mut target: Option<u32> = None;
    for cell in cells.iter().skip(1) {
        let Some(item) = cell else {
            continue;
        };
        if crate::registry::max_stack(item.id) == 1 {
            continue;
        }
        let total: u32 = slots
            .iter()
            .skip(1)
            .flatten()
            .filter(|s| matches(**s, *item))
            .map(|s| u32::from(s.count))
            .sum();
        let same = cells[1..]
            .iter()
            .flatten()
            .filter(|c| c.id == item.id && c.damage == item.damage)
            .count() as u32;
        let each = total / same.max(1);
        target = Some(target.map_or(each, |t| t.min(each)));
    }
    target.filter(|&t| t > 0).map_or(1, |t| t.min(64) as u8)
}

/// TabCrafting.setupRecipe: empty the grid into the inventory, then move one of each
/// ingredient (with shift, a stack's worth) into its cell. The inventory's grid takes the
/// recipe's top left two by two; unlike the mod, the armour slots are left alone.
pub fn setup_recipe(
    cells: &[Option<ItemStack>],
    inventory: bool,
    shift: bool,
    clicker: &mut dyn Clicker,
) {
    let target = if shift {
        stack_target(cells, &clicker.slots())
    } else {
        1
    };
    // The slots after this one, as the mod looks through them; never the inventory's armour.
    let later = |index: usize, len: usize| {
        (index + 1..len).filter(move |&j| !(inventory && (5..9).contains(&j)))
    };
    for cell in 0..9 {
        let Some(slot) = grid_slot(cell, inventory) else {
            continue;
        };
        let index = slot as usize;
        if clicker.slots()[index].is_some() {
            clicker.click(slot, 0, true);
            if clicker.slots()[index].is_some() {
                clicker.click(slot, 0, false);
                if clicker.cursor().is_some() {
                    let slots = clicker.slots();
                    if let Some(free) = later(index, slots.len()).find(|&j| slots[j].is_none()) {
                        clicker.click(free as i16, 0, false);
                    }
                    if clicker.cursor().is_some() {
                        clicker.click(-999, 0, false);
                    }
                }
            }
        }
        let Some(item) = cells[cell + 1] else {
            continue;
        };
        // The mod waits for the cell to fill; this stops once a placement adds nothing, as
        // when no slot has the item or the cell is full.
        loop {
            let current = clicker.slots()[index];
            let done = current.is_some_and(|s| {
                let most = crate::registry::max_stack(s.id);
                most <= 1 || s.count >= target.min(most)
            });
            if done {
                break;
            }
            let slots = clicker.slots();
            let Some(source) =
                later(index, slots.len()).find(|&j| slots[j].is_some_and(|s| matches(s, item)))
            else {
                break;
            };
            let placed = clicker.click(source as i16, 0, false)
                && clicker.click(slot, 1, false)
                && clicker.click(source as i16, 0, false);
            let count = |s: Option<ItemStack>| s.map_or(0, |s| s.count);
            if !placed || count(clicker.slots()[index]) == count(current) {
                break;
            }
        }
    }
}

fn inside(mouse: [i32; 2], [x, y, w, h]: [i32; 4]) -> bool {
    mouse[0] >= x && mouse[1] >= y && mouse[0] < x + w && mouse[1] < y + h
}

/// GuiRecipeViewer's panel. HowManyItems draws it, its tabs and its resize corner from the
/// mod's own icons.png, which texture packs leave alone; that art is the Beta window border,
/// drawn here pixel for pixel. Packs that rearrange container.png can't misplace it.
pub fn panel(b: &mut Builder<'_>, [x, y, w, h]: [i32; 4]) {
    frame_top(b, [x, y], w, PANEL_GREY);
    frame_sides(b, [x, y + EDGE], w, h - 2 * EDGE, PANEL_GREY);
    frame_bottom(b, [x, y + h - EDGE], w);
}

/// A tab above the panel, 28 square. The chosen one is drawn after the panel and opens
/// into it; the others start three lower, darker, behind it.
fn tab_background(b: &mut Builder<'_>, [x, y]: [i32; 2], chosen: bool) {
    const SIZE: i32 = 28;
    if chosen {
        frame_top(b, [x, y], SIZE, PANEL_GREY);
        frame_sides(b, [x, y + EDGE], SIZE, SIZE - EDGE - 2, PANEL_GREY);
        // Over the panel's top border, its highlight runs on under the tab's sides.
        let open = "wwwffffffffffffffffffffffwww";
        frame_art(b, [x, y + SIZE - 2], &[open; 2], PANEL_GREY);
    } else {
        frame_top(b, [x, y + 3], SIZE, TAB_GREY);
        frame_sides(b, [x, y + 3 + EDGE], SIZE, SIZE - 3 - EDGE, TAB_GREY);
    }
}

const SHADOW: [f32; 3] = [85. / 255.; 3];
const TOP_LEFT: [&str; 4] = ["..kk", ".kww", "kwww", "kwww"];
const TOP_RIGHT: [&str; 4] = ["k...", "wk..", "wgk.", "fssk"];
const BOTTOM_LEFT: [&str; 4] = ["kwwf", ".kgs", "..ks", "...k"];
const BOTTOM_RIGHT: [&str; 4] = ["sssk", "sssk", "ssk.", "kk.."];

/// A frame's rounded top corners and four-pixel top border, `w` wide.
fn frame_top(b: &mut Builder<'_>, [x, y]: [i32; 2], w: i32, face: [f32; 3]) {
    frame_art(b, [x, y], &TOP_LEFT, face);
    frame_art(b, [x + w - EDGE, y], &TOP_RIGHT, face);
    let (left, width) = ((x + EDGE) as f32, (w - 2 * EDGE) as f32);
    for (row, color) in [[0.; 3], [1.; 3], [1.; 3], face].into_iter().enumerate() {
        b.solid([left, (y + row as i32) as f32, width, 1.], color);
    }
}

/// The panel's rounded bottom corners and four-pixel bottom border, `w` wide.
fn frame_bottom(b: &mut Builder<'_>, [x, y]: [i32; 2], w: i32) {
    frame_art(b, [x, y], &BOTTOM_LEFT, PANEL_GREY);
    frame_art(b, [x + w - EDGE, y], &BOTTOM_RIGHT, PANEL_GREY);
    let (left, width) = ((x + EDGE) as f32, (w - 2 * EDGE) as f32);
    let rows = [PANEL_GREY, SHADOW, SHADOW, [0.; 3]];
    for (row, color) in rows.into_iter().enumerate() {
        b.solid([left, (y + row as i32) as f32, width, 1.], color);
    }
}

/// A frame's left and right borders and its face between them, `h` high.
fn frame_sides(b: &mut Builder<'_>, [x, y]: [i32; 2], w: i32, h: i32, face: [f32; 3]) {
    let (top, height) = (y as f32, h as f32);
    let columns = [
        (0, [0.; 3]),
        (1, [1.; 3]),
        (2, [1.; 3]),
        (w - 3, SHADOW),
        (w - 2, SHADOW),
        (w - 1, [0.; 3]),
    ];
    for (column, color) in columns {
        b.solid([(x + column) as f32, top, 1., height], color);
    }
    b.solid([(x + 3) as f32, top, (w - 6) as f32, height], face);
}

/// Window art one pixel per character: '.' clear, 'k' outline, 'w' highlight, 's' shadow,
/// 'g' the panel grey and 'f' the face. A row's runs of one colour are drawn together.
fn frame_art(b: &mut Builder<'_>, [x, y]: [i32; 2], rows: &[&str], face: [f32; 3]) {
    for (dy, row) in rows.iter().enumerate() {
        let row = row.as_bytes();
        let mut start = 0;
        while start < row.len() {
            let end = row[start..]
                .iter()
                .position(|&c| c != row[start])
                .map_or(row.len(), |n| start + n);
            let color = match row[start] {
                b'k' => Some([0.; 3]),
                b'w' => Some([1.; 3]),
                b's' => Some(SHADOW),
                b'g' => Some(PANEL_GREY),
                b'f' => Some(face),
                _ => None,
            };
            if let Some(color) = color {
                let [px, py] = [x + start as i32, y + dy as i32].map(|v| v as f32);
                b.solid([px, py, (end - start) as f32, 1.], color);
            }
            start = end;
        }
    }
}

/// The resize corner of a draggable viewer: three diagonal ridges.
fn grip(b: &mut Builder<'_>, [x, y]: [i32; 2]) {
    for ridge in 0..3 {
        for step in 0..=(ridge * 4 + 4) {
            let (px, py) = (
                (x + 24 - ridge * 4 - 4 + step) as f32,
                (y + 24 - step) as f32,
            );
            b.solid([px, py, 1., 1.], [1.; 3]);
            b.solid([px + 1., py, 1., 1.], [85. / 255.; 3]);
        }
    }
}

#[cfg(test)]
mod tests;
