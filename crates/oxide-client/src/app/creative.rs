//! Creative mode in the game: its inventory screen (`creative_inventory`), which stands in
//! for the player's own, and the middle button's pick block.

use super::*;
use creative_inventory::{Action, Key, Style};

/// What the Creative inventory reads of the session.
fn context<'a>(
    session: Option<&'a network::Session>,
    shift: bool,
    cursor: [f32; 2],
    size: (u32, u32),
) -> Option<creative_inventory::Context<'a>> {
    let inventory = &session?.inventory;
    let (scale, (w, h)) = hud::gui_size(size);
    Some(creative_inventory::Context {
        size: [w as i32, h as i32],
        mouse: [(cursor[0] / scale) as i32, (cursor[1] / scale) as i32],
        shift,
        slots: &inventory.slots,
        cursor: inventory.cursor,
    })
}

/// The Creative inventory's mesh and the tooltip to draw over the held item.
pub(super) fn build_screen(
    screen: &creative_inventory::Creative,
    session: Option<&network::Session>,
    shift: bool,
    cursor: [f32; 2],
    size: (u32, u32),
    glyph_widths: &[u8; 256],
) -> Option<(Mesh, Option<creative_inventory::Tooltip>)> {
    let ctx = context(session, shift, cursor, size)?;
    let mut b = hud::Builder {
        mesh: Mesh::default(),
        scale: hud::gui_size(size).0,
        glyph_widths,
    };
    let tooltip = screen.build(&ctx, &mut b);
    Some((b.mesh, tooltip))
}

/// Release 1.6.4's Block.idPicked and getDamageValue: the item the middle button takes for a
/// block, or none for what has no item (fluids, fire, a portal).
pub(super) fn picked_item(id: u8, meta: u8) -> Option<inventory::ItemStack> {
    let (item, damage) = match id {
        block::AIR | 8..=11 | block::FIRE | block::PORTAL | block::PISTON_MOVING => return None,
        // What stands for something else: a bed, doors, signs, crops and the like.
        block::BED => (355, 0),
        block::PISTON_EXT => (
            u16::from(if meta & 8 != 0 {
                block::STICKY_PISTON
            } else {
                block::PISTON
            }),
            0,
        ),
        55 => (331, 0),
        59 => (295, 0),
        60 => (u16::from(block::DIRT), 0),
        block::FURNACE_LIT => (u16::from(block::FURNACE), 0),
        block::SIGN | block::WALL_SIGN => (323, 0),
        block::WOOD_DOOR => (324, 0),
        block::IRON_DOOR => (330, 0),
        block::REDSTONE_ORE_LIT => (u16::from(block::REDSTONE_ORE), 0),
        75 => (76, 0),
        83 => (338, 0),
        92 => (354, 0),
        93 | 94 => (356, 0),
        // Blocks whose metadata is their kind.
        6 | 17 | 18 => (u16::from(id), u16::from(meta & 3)),
        31 | 35 => (u16::from(id), u16::from(meta)),
        43 | 44 => (44, u16::from(meta & 7)),
        _ => (u16::from(id), 0),
    };
    Some(inventory::ItemStack {
        id: item,
        count: 1,
        damage,
        enchants: Default::default(),
    })
}

impl App {
    /// The Creative inventory is open over the game.
    pub(super) fn creative_screen_active(&self) -> bool {
        self.creative.open
            && self.gui.screen == gui::Screen::Game
            && self
                .remote
                .as_ref()
                .is_some_and(|s| s.inventory.window.is_some())
    }

    /// The screen goes when its window does (a portal or a death shuts it), and when the
    /// world leaves Creative mode.
    pub(super) fn sync_creative_screen(&mut self) {
        if self.creative.open
            && !self
                .remote
                .as_ref()
                .is_some_and(|s| s.creative() && s.inventory.window.is_some())
        {
            self.creative.close();
        }
    }

    /// Shuts the screen. What is held goes with it, as in 1.6.4, rather than being thrown;
    /// 1.0's screen throws it, as its Container.onCraftGuiClosed does.
    pub(super) fn close_creative_screen(&mut self) {
        if self.creative.style() == Style::List {
            self.apply_creative(vec![Action::Click {
                slot: -999,
                button: 0,
                shift: false,
            }]);
        }
        self.creative.close();
        if let Some(s) = &mut self.remote {
            s.inventory.cursor = None;
            let _ = s.close_window();
        }
        self.capture(true);
    }

    /// A mouse button down on the screen: 0 left, 1 right, 2 middle.
    pub(super) fn creative_press(&mut self, button: u8) {
        let size = self.window_size();
        let Some(ctx) = context(self.remote.as_ref(), self.shift_held(), self.cursor, size) else {
            return;
        };
        let actions = self.creative.press(&ctx, button);
        self.apply_creative(actions);
    }

    /// The left button up: a tab under the pointer is chosen, the scroll bar let go.
    pub(super) fn creative_release(&mut self) {
        if !self.creative.open {
            return;
        }
        let size = self.window_size();
        if let Some(ctx) = context(self.remote.as_ref(), self.shift_held(), self.cursor, size) {
            self.creative.release(&ctx);
        }
    }

    /// Opens the screen the Creative Menu setting chooses, and the first time fetches that
    /// release's textures for it in the background; until they are there it is drawn from
    /// flat colors.
    pub(super) fn show_creative_screen(&mut self) {
        let style = if self.gui.options.classic_creative {
            Style::List
        } else {
            Style::Tabs
        };
        self.creative.set_style(style);
        self.creative.show();
        if creative_inventory::load_textures_for(style) {
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.creative_job.is_none()
            && !settings::offline()
            && match style {
                Style::Tabs => lang::fetch::creative_textures_missing(),
                Style::List => lang::fetch::classic_creative_texture_missing(),
            }
        {
            let (tx, rx) = std::sync::mpsc::channel();
            let wake = self.wake.clone();
            std::thread::spawn(move || {
                let _ = tx.send(match style {
                    Style::Tabs => lang::fetch::ensure_creative_textures(),
                    Style::List => lang::fetch::ensure_classic_creative_texture(),
                });
                let _ = wake.send_event(());
            });
            self.creative_job = Some(rx);
        }
    }

    /// Each frame: fetched textures are loaded, and go to the renderer with the font's
    /// pages when either changed.
    pub(super) fn poll_creative_textures(&mut self) {
        if let Some(result) = self
            .creative_job
            .as_ref()
            .and_then(|job| job.try_recv().ok())
        {
            self.creative_job = None;
            match result {
                Ok(()) => {
                    creative_inventory::load_textures();
                    creative_inventory::load_classic_texture();
                }
                Err(error) => eprintln!("Creative inventory textures: {error:#}"),
            }
        }
    }

    pub(super) fn creative_moved(&mut self) {
        let size = self.window_size();
        if let Some(ctx) = context(self.remote.as_ref(), self.shift_held(), self.cursor, size) {
            self.creative.moved(&ctx);
        }
    }

    /// The wheel over the screen: notches, as the hotbar counts them.
    pub(super) fn creative_wheel(&mut self, delta: MouseScrollDelta) {
        self.wheel += match delta {
            MouseScrollDelta::LineDelta(_, y) => f64::from(y),
            MouseScrollDelta::PixelDelta(pos) => pos.y / 40.,
        };
        let steps = self.wheel.trunc() as i32;
        self.wheel -= f64::from(steps);
        self.creative.wheel(steps);
    }

    /// A key with the screen open; true when the game's own keys must not get it.
    pub(super) fn creative_key(&mut self, key: KeyCode, text: Option<&str>) -> bool {
        let control =
            self.keys.contains(&KeyCode::ControlLeft) || self.keys.contains(&KeyCode::ControlRight);
        if control && key == KeyCode::KeyV {
            let pasted = self.clipboard.read().unwrap_or_default();
            self.creative.paste(&pasted);
            return true;
        }
        let command = self.gui.options.command_key(key);
        let number = [
            KeyCode::Digit1,
            KeyCode::Digit2,
            KeyCode::Digit3,
            KeyCode::Digit4,
            KeyCode::Digit5,
            KeyCode::Digit6,
            KeyCode::Digit7,
            KeyCode::Digit8,
            KeyCode::Digit9,
        ]
        .iter()
        .position(|&digit| command == Some(digit));
        let size = self.window_size();
        let Some(ctx) = context(self.remote.as_ref(), self.shift_held(), self.cursor, size) else {
            return false;
        };
        let (actions, result) = self.creative.key(
            &ctx,
            key,
            text,
            number,
            command == Some(KeyCode::KeyE),
            command == Some(KeyCode::KeyT),
        );
        self.apply_creative(actions);
        match result {
            Key::Used => true,
            Key::Close => {
                self.close_creative_screen();
                true
            }
            Key::Pass if key == KeyCode::Escape => {
                self.close_creative_screen();
                true
            }
            // The world's own keys do nothing behind the screen, but the function keys
            // (the HUD, screenshots, the debug screen) still work.
            Key::Pass => !matches!(
                command,
                Some(
                    KeyCode::F1
                        | KeyCode::F2
                        | KeyCode::F3
                        | KeyCode::F5
                        | KeyCode::F6
                        | KeyCode::F11
                )
            ),
        }
    }

    fn apply_creative(&mut self, actions: Vec<Action>) {
        let Some(s) = &mut self.remote else {
            return;
        };
        for action in actions {
            match action {
                Action::Cursor(cursor) => s.inventory.cursor = cursor,
                Action::Set(slot, stack) => {
                    let mut slots = s.inventory.slots;
                    slots[slot] = stack;
                    s.inventory.set_player_slots(slots);
                }
                Action::Click {
                    slot,
                    button,
                    shift,
                } => {
                    s.inventory.pointer_down(slot, button, shift);
                    if let Err(e) = s.send_inventory_clicks() {
                        eprintln!("Creative inventory click failed: {e:#}");
                    }
                }
                Action::Clear => s.inventory.set_player_slots([None; 45]),
            }
        }
    }

    /// The middle button in the game. Release 1.6.4's Minecraft.clickMiddleMouseButton in
    /// Creative mode: the block looked at goes to the hand, the hotbar slot that already
    /// holds it, else an empty one, else the one in hand (InventoryPlayer.setCurrentItem).
    pub(super) fn pick_block(&mut self) {
        let Some(targeting::Target::Block(hit)) = self.target else {
            return;
        };
        let Some(s) = self.remote.as_mut().filter(|s| s.creative()) else {
            return;
        };
        let Some(item) = picked_item(hit.state.0, hit.state.1) else {
            return;
        };
        let hotbar = &s.inventory.slots[36..45];
        let same = |slot: &Option<inventory::ItemStack>| {
            slot.is_some_and(|held| item_names::same_kind(held, item))
        };
        if let Some(held) = hotbar.iter().position(same) {
            let _ = s.select_slot(held as u8);
            return;
        }
        if let Some(empty) = hotbar.iter().position(Option::is_none) {
            let _ = s.select_slot(empty as u8);
        }
        let mut slots = s.inventory.slots;
        slots[36 + usize::from(s.inventory.selected)] = Some(item);
        s.inventory.set_player_slots(slots);
    }
}

#[cfg(test)]
mod tests;
