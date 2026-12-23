//! HowManyItems: the item browser over containers, and its recipe viewer.

use super::*;
use item_browser::Effect;

/// What the item browser reads of the session, or none without a world.
pub(crate) fn context<'a>(
    session: Option<&'a network::Session>,
    username: &'a str,
    shift: bool,
    cursor: [f32; 2],
    size: (u32, u32),
) -> Option<item_browser::Context<'a>> {
    let session = session?;
    // `mechanics.recipe_book`: a singleplayer world's rules may leave the browser and its
    // recipe viewer out. A server's never do, and the browser's own settings are not touched.
    if !session.rules().mechanics.recipe_book {
        return None;
    }
    let inventory = &session.inventory;
    let (scale, (w, h)) = hud::gui_size(size);
    let window = inventory.window.as_ref();
    let slot_item = window.and_then(|w| {
        usize::try_from(hud::window_slot(w, cursor, size))
            .ok()
            .and_then(|slot| w.slots.get(slot).copied().flatten())
    });
    Some(item_browser::Context {
        size: [w as i32, h as i32],
        mouse: [(cursor[0] / scale) as i32, (cursor[1] / scale) as i32],
        shift,
        multiplayer: !session.is_local(),
        raining: session.raining,
        username,
        cursor: inventory.cursor,
        window: window.map(|w| (w.id, w.kind, &w.slots[..])),
        player_slots: &inventory.slots,
        slot_item,
    })
}

/// TabCrafting.setupRecipe's clicks, made through the session's container; singleplayer's
/// are settled as they go, as its container acts on each at once.
struct Clicks<'a>(&'a mut network::Session);

impl recipe_viewer::Clicker for Clicks<'_> {
    fn slots(&self) -> Vec<Option<inventory::ItemStack>> {
        self.0
            .inventory
            .window
            .as_ref()
            .map_or_else(Vec::new, |w| w.slots.clone())
    }
    fn cursor(&self) -> Option<inventory::ItemStack> {
        self.0.inventory.cursor
    }
    fn click(&mut self, slot: i16, button: u8, shift: bool) -> bool {
        if !self.0.inventory.click_now(slot, button, shift) {
            return false;
        }
        if self.0.is_local()
            && let Err(e) = self.0.send_inventory_clicks()
        {
            eprintln!("Recipe setup failed: {e:#}");
        }
        true
    }
}

impl App {
    /// The window's inner size in physical pixels, kept from its `Resized` events. Asking the
    /// window instead is a round trip to the X server on X11 (`XGetGeometry`), which held
    /// frames up by 1 to 4 ms whenever the server was busy.
    pub(super) fn window_size(&self) -> (u32, u32) {
        self.window_size
    }

    /// The world's rules leave the item browser and recipe viewer out (`mechanics.recipe_book`).
    pub(super) fn recipe_book_off(&self) -> bool {
        (self.remote.as_ref()).is_some_and(|s| !s.rules().mechanics.recipe_book)
    }

    /// A container or the recipe viewer is open over the game.
    pub(super) fn item_browser_active(&self) -> bool {
        // The Creative inventory has the screen to itself.
        self.gui.screen == gui::Screen::Game
            && !self.creative.open
            && (self.items.viewer.is_some()
                || self
                    .remote
                    .as_ref()
                    .is_some_and(|s| s.inventory.window.is_some()))
    }

    /// A mouse button down over a container or the viewer.
    pub(super) fn item_press(&mut self, button: u8) {
        let size = self.window_size();
        let Some(ctx) = context(
            self.remote.as_ref(),
            &self.options.username,
            self.shift_held(),
            self.cursor,
            size,
        ) else {
            // Without the browser the click is the container's.
            if self.recipe_book_off() {
                self.window_click(button);
            }
            return;
        };
        let effects = self.items.press(&mut self.gui.items, &ctx, button);
        self.apply_item_effects(effects, button);
    }

    pub(super) fn item_release(&mut self, button: u8) {
        let size = self.window_size();
        if let Some(ctx) = context(
            self.remote.as_ref(),
            &self.options.username,
            self.shift_held(),
            self.cursor,
            size,
        ) {
            self.items.release(&mut self.gui.items, &ctx, button);
        }
        self.save_item_config();
    }

    pub(super) fn item_moved(&mut self) {
        let size = self.window_size();
        if let Some(ctx) = context(
            self.remote.as_ref(),
            &self.options.username,
            self.shift_held(),
            self.cursor,
            size,
        ) {
            self.items.moved(&ctx);
        }
    }

    /// The wheel over a container or the viewer: notches, as the hotbar counts them.
    pub(super) fn item_wheel(&mut self, delta: MouseScrollDelta) {
        self.wheel += match delta {
            MouseScrollDelta::LineDelta(_, y) => f64::from(y),
            MouseScrollDelta::PixelDelta(pos) => pos.y / 40.,
        };
        let steps = self.wheel.trunc() as i32;
        self.wheel -= f64::from(steps);
        if steps == 0 {
            return;
        }
        let size = self.window_size();
        if let Some(ctx) = context(
            self.remote.as_ref(),
            &self.options.username,
            self.shift_held(),
            self.cursor,
            size,
        ) {
            self.items.wheel(&self.gui.items, &ctx, steps);
        }
    }

    /// A key over a container or the viewer; true when the browser kept it from the game.
    pub(super) fn item_key(&mut self, key: KeyCode, text: Option<&str>, repeat: bool) -> bool {
        let size = self.window_size();
        let control =
            self.keys.contains(&KeyCode::ControlLeft) || self.keys.contains(&KeyCode::ControlRight);
        if control && key == KeyCode::KeyV && self.items.focused {
            let pasted = self.clipboard.read().unwrap_or_default();
            self.items.paste(&self.gui.items, &pasted);
            return true;
        }
        let inventory = self.gui.options.command_key(key) == Some(KeyCode::KeyE);
        let Some(ctx) = context(
            self.remote.as_ref(),
            &self.options.username,
            self.shift_held(),
            self.cursor,
            size,
        ) else {
            return false;
        };
        let (effects, used) =
            self.items
                .key(&mut self.gui.items, &ctx, key, text, repeat, inventory);
        self.apply_item_effects(effects, 0);
        self.save_item_config();
        used
    }

    /// The "Show All Recipes" key in the game.
    pub(super) fn item_show_all(&mut self, key: KeyCode) -> bool {
        if self.gui.items.key(3).is_none_or(|k| k != key) || !self.captured {
            return false;
        }
        let size = self.window_size();
        let Some(ctx) = context(
            self.remote.as_ref(),
            &self.options.username,
            self.shift_held(),
            self.cursor,
            size,
        ) else {
            return false;
        };
        let effects = self.items.open_all(&self.gui.items, &ctx);
        let opened = !effects.is_empty();
        self.apply_item_effects(effects, 0);
        opened
    }

    fn save_item_config(&mut self) {
        if std::mem::take(&mut self.items.dirty) {
            self.gui.items.save(&item_browser::Config::path());
        }
    }

    fn apply_item_effects(&mut self, effects: Vec<Effect>, button: u8) {
        for effect in effects {
            self.apply_item_effect(effect, button);
        }
        self.save_item_config();
    }

    fn apply_item_effect(&mut self, effect: Effect, button: u8) {
        let local = self.remote.as_ref().is_some_and(|s| s.is_local());
        match effect {
            Effect::Pass => self.window_click(button),
            Effect::Sound => self.effects.ui_click(),
            Effect::Options => {
                self.gui.items_parent = gui::Screen::Game;
                self.gui.screen = gui::Screen::ItemsOptions;
            }
            Effect::Opened => self.capture(false),
            Effect::CloseViewer => {
                if !self
                    .remote
                    .as_ref()
                    .is_some_and(|s| s.inventory.window.is_some())
                {
                    self.capture(true);
                }
            }
            Effect::CloseAll => {
                if let Some(s) = &mut self.remote {
                    let _ = s.close_window();
                }
                self.capture(true);
            }
            Effect::Heal if local => {
                if let Some(s) = &mut self.remote {
                    s.heal_local();
                }
                self.player.air = 300;
            }
            Effect::TrashOne(cursor) if local => {
                self.effects.trash_click();
                if let Some(s) = &mut self.remote {
                    s.inventory.cursor = cursor;
                }
            }
            effect => {
                let Some(s) = &mut self.remote else {
                    return;
                };
                match effect {
                    Effect::Chat(message) if !local => {
                        if let Err(e) = s.say(&message) {
                            eprintln!("HowManyItems command failed: {e:#}");
                        }
                    }
                    Effect::Give(stack) if local => s.give_local(stack),
                    Effect::Cursor(cursor) if local => s.inventory.cursor = cursor,
                    Effect::Day if local => s.set_local_time(false),
                    Effect::Night if local => s.set_local_time(true),
                    Effect::Rain if local => s.toggle_local_rain(),
                    Effect::ClearWindow if local => s.edit_local_window(|slot| *slot = None),
                    Effect::ClearMatching(held) if local => s.edit_local_window(|slot| {
                        if slot.is_some_and(|s| s.id == held.id && s.damage == held.damage) {
                            *slot = None;
                        }
                    }),
                    Effect::Setup(cells, shift) => {
                        // GuiRecipeViewer.displayParent: back to the container, or the
                        // player's inventory when the viewer was opened over the game.
                        self.items.viewer = None;
                        if s.inventory.window.is_none() {
                            s.inventory.open_player();
                        }
                        let player = s.inventory.window.as_ref().is_some_and(|w| w.id == 0);
                        recipe_viewer::setup_recipe(&cells, player, shift, &mut Clicks(s));
                        if let Err(e) = s.send_inventory_clicks() {
                            eprintln!("Recipe setup failed: {e:#}");
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

impl App {
    /// HowManyItems' own screens' buttons.
    pub(super) fn item_settings_action(&mut self, action: gui::Action) {
        use gui::{Action, Screen};
        let gui = &mut self.gui;
        match action {
            Action::ItemsSettings => {
                gui.items_parent = gui.screen;
                gui.screen = Screen::ItemsOptions;
            }
            Action::ItemsToggle(i) => {
                let items = &mut gui.items;
                match i {
                    0 => items.cheats = !items.cheats,
                    1 => items.item_ids = !items.item_ids,
                    2 => items.centred_search = !items.centred_search,
                    3 => items.fast_search = !items.fast_search,
                    4 => {
                        items.hide_mode = !items.hide_mode;
                        self.items.reset(items);
                    }
                    _ => items.scroll_inverted = !items.scroll_inverted,
                }
                self.items.dirty = true;
            }
            Action::ItemsControls => {
                gui.item_binding = None;
                gui.screen = Screen::ItemsControls;
            }
            Action::ItemsRebind(i) => gui.item_binding = Some(i),
            Action::ItemsTabs => {
                gui.item_tabs = gui.items.tab_rows();
                gui.screen = Screen::ItemsTabs;
            }
            Action::ItemsTabMove(i, down) => {
                let other = if down {
                    i.checked_add(1)
                } else {
                    i.checked_sub(1)
                };
                if let Some(other) = other.filter(|&j| j < gui.item_tabs.len()) {
                    gui.item_tabs.swap(i, other);
                }
            }
            Action::ItemsTabToggle(i) => gui.item_tabs[i].1 = !gui.item_tabs[i].1,
            Action::ItemsViewerSize => {
                gui.items.draggable_viewer = !gui.items.draggable_viewer;
                self.items.dirty = true;
            }
            Action::ItemsDone => self.close_item_screen(false),
            _ => {}
        }
        self.save_item_config();
    }

    /// Done goes back a screen; Escape (GuiScreen.keyTyped) shuts them all, and the
    /// container or recipe viewer under them, which the caller finishes for Oxide Settings.
    pub(super) fn close_item_screen(&mut self, escape: bool) {
        use gui::Screen;
        let gui = &mut self.gui;
        gui.item_binding = None;
        // GuiTabOrder.onGuiClosed.
        if gui.screen == Screen::ItemsTabs {
            gui.items.set_tab_rows(gui.item_tabs);
            self.items.dirty = true;
        }
        if !escape {
            gui.screen = match gui.screen {
                Screen::ItemsControls | Screen::ItemsTabs => Screen::ItemsOptions,
                _ => gui.items_parent,
            };
        } else if gui.items_parent == Screen::Game {
            gui.screen = Screen::Game;
            self.items.viewer = None;
            if let Some(s) = &mut self.remote {
                let _ = s.close_window();
            }
            self.capture(true);
        }
        self.save_item_config();
    }

    /// GuiControlsHMI.keyTyped while a key waits to be bound: Escape binds none, and a key
    /// Beta has no number for is passed over.
    pub(super) fn item_bind_key(&mut self, key: KeyCode) -> bool {
        let Some(i) = self.gui.item_binding else {
            return false;
        };
        let bound = if key == KeyCode::Escape {
            Some(None)
        } else {
            (key_names::code(key) != 0).then_some(Some(key))
        };
        if let Some(bound) = bound {
            self.gui.items.keys[i] = bound;
            self.gui.item_binding = None;
            self.items.dirty = true;
            self.save_item_config();
        }
        true
    }
}

#[cfg(test)]
mod tests;
