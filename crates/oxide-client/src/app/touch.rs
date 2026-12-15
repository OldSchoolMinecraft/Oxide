//! Touch play in the browser (DocOps docs/WEB.md). In the game a stick on the left half moves, a
//! finger dragged on the right half looks, and buttons jump, sneak, mine (held), use, open
//! the inventory and pause; a tap on the hotbar chooses its slot. In menus and containers a
//! finger is the mouse. The controls appear with the first touch and go when the mouse is
//! used, so a desktop browser keeps the mouse and keyboard.

use std::collections::HashMap;

use winit::event::{Touch, TouchPhase};

use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Button {
    Jump,
    Sneak,
    Mine,
    Use,
    Inventory,
    Pause,
}

enum Finger {
    /// Moves the player; where it went down is the stick's centre.
    Stick {
        origin: [f32; 2],
        at: [f32; 2],
    },
    Look {
        last: [f32; 2],
    },
    Button(Button),
    /// Stands in for the mouse in a menu or container.
    Pointer,
    /// Chose a hotbar slot.
    Hotbar,
}

#[derive(Default)]
pub(crate) struct Controls {
    /// A touch has been seen since the mouse was last used.
    pub active: bool,
    fingers: HashMap<u64, Finger>,
}

/// Where the controls are, in physical pixels. `unit` is one CSS pixel.
struct Layout {
    unit: f32,
    width: f32,
    buttons: Vec<(Button, [f32; 4])>,
    /// GuiIngame's hotbar.
    hotbar: [f32; 4],
    stick_home: [f32; 2],
}

/// How far the stick's knob travels, in CSS pixels; a quarter of it does nothing.
const STICK_RADIUS: f32 = 48.;

impl Layout {
    fn new(size: (u32, u32), unit: f32, container: bool) -> Self {
        let (width, height) = (size.0 as f32, size.1 as f32);
        let (scale, (gui_width, gui_height)) = hud::gui_size(size);
        let hotbar = [
            ((gui_width / 2.).floor() - 91.) * scale,
            (gui_height - 22.) * scale,
            182. * scale,
            22. * scale,
        ];
        // Above the hotbar and the hearts and armour over it.
        let floor = height - 42. * scale - 8. * unit;
        let (size, gap, edge) = (64. * unit, 12. * unit, 16. * unit);
        let (right, inner) = (width - edge - size, width - edge - 2. * size - gap);
        // Top left, clear of the minimap and HowManyItems' panel on the right.
        let top = [104. * unit, 36. * unit];
        let mut buttons = vec![(Button::Pause, [edge, edge, top[0], top[1]])];
        if !container {
            buttons.extend([
                (Button::Jump, [right, floor - size, size, size]),
                (Button::Sneak, [inner, floor - size, size, size]),
                (Button::Use, [right, floor - 2. * size - gap, size, size]),
                (Button::Mine, [inner, floor - 2. * size - gap, size, size]),
                (
                    Button::Inventory,
                    [edge + top[0] + gap, edge, top[0], top[1]],
                ),
            ]);
        }
        Self {
            unit,
            width,
            buttons,
            hotbar,
            stick_home: [edge + (STICK_RADIUS + 16.) * unit, floor - 64. * unit],
        }
    }

    fn button(&self, at: [f32; 2]) -> Option<Button> {
        self.buttons
            .iter()
            .find(|(_, rect)| inside(at, *rect))
            .map(|(button, _)| *button)
    }
}

fn inside(at: [f32; 2], [x, y, w, h]: [f32; 4]) -> bool {
    (x..x + w).contains(&at[0]) && (y..y + h).contains(&at[1])
}

impl App {
    fn touch_layout(&self) -> Layout {
        let size = self.window_size;
        let container = self
            .remote
            .as_ref()
            .is_some_and(|s| s.inventory.window.is_some());
        Layout::new(size, crate::web::canvas_pixels_per_css(), container)
    }

    /// In the game itself, not a menu, a container or the recipe viewer.
    fn touch_in_game(&self) -> bool {
        self.gui.screen == gui::Screen::Game && !self.item_browser_active()
    }

    /// The mouse was used: hide the touch controls and let go of what they hold.
    pub(super) fn mouse_used(&mut self) {
        if self.touch.active {
            self.touch.active = false;
            self.touch.fingers.clear();
            self.keys.clear();
            self.attacking = false;
            self.using_item = false;
        }
    }

    pub(super) fn touch_event(&mut self, touch: Touch, event_loop: &ActiveEventLoop) {
        if !self.touch.active {
            self.touch.active = true;
            // A pointer locked by the mouse is let go; touch play locks nothing.
            if let Some(window) = &self.window {
                let _ = window.set_cursor_grab(CursorGrabMode::None);
            }
        }
        // winit scales by the device pixel ratio; the game draws in the canvas's own pixels.
        let factor = crate::web::canvas_pixels_per_css()
            / self.window.as_ref().map_or(1., |w| w.scale_factor() as f32);
        let at = [
            touch.location.x as f32 * factor,
            touch.location.y as f32 * factor,
        ];
        match touch.phase {
            TouchPhase::Started => self.touch_start(touch.id, at, event_loop),
            TouchPhase::Moved => self.touch_move(touch.id, at),
            TouchPhase::Ended | TouchPhase::Cancelled => self.touch_end(touch.id, event_loop),
        }
    }

    fn touch_start(&mut self, id: u64, at: [f32; 2], event_loop: &ActiveEventLoop) {
        let layout = self.touch_layout();
        let game = self.gui.screen == gui::Screen::Game;
        if game && let Some(button) = layout.button(at) {
            self.touch.fingers.insert(id, Finger::Button(button));
            self.touch_press(button, event_loop);
            return;
        }
        if !self.touch_in_game() {
            if self
                .touch
                .fingers
                .values()
                .any(|f| matches!(f, Finger::Pointer))
            {
                return;
            }
            self.touch.fingers.insert(id, Finger::Pointer);
            self.cursor_moved(at.map(f64::from).into());
            self.left_pressed(event_loop);
            return;
        }
        if !self.captured {
            self.capture(true);
        }
        if inside(at, layout.hotbar) {
            let slot = ((at[0] - layout.hotbar[0]) / (layout.hotbar[2] / 9.)).floor();
            self.select_slot(slot.clamp(0., 8.) as u8);
            self.touch.fingers.insert(id, Finger::Hotbar);
            return;
        }
        let stick = self
            .touch
            .fingers
            .values()
            .any(|f| matches!(f, Finger::Stick { .. }));
        let finger = if at[0] < layout.width / 2. && !stick {
            Finger::Stick { origin: at, at }
        } else {
            Finger::Look { last: at }
        };
        self.touch.fingers.insert(id, finger);
    }

    fn touch_move(&mut self, id: u64, to: [f32; 2]) {
        let unit = crate::web::canvas_pixels_per_css();
        match self.touch.fingers.get_mut(&id) {
            Some(Finger::Stick { origin, at }) => {
                *at = to;
                let (dx, dy) = ((to[0] - origin[0]) / unit, (to[1] - origin[1]) / unit);
                self.set_stick(dx, dy);
            }
            Some(Finger::Look { last }) => {
                let (dx, dy) = ((to[0] - last[0]) / unit, (to[1] - last[1]) / unit);
                *last = to;
                if self.touch_in_game() && self.captured {
                    let factor = self.gui.options.mouse_factor();
                    let invert = if self.gui.options.invert_mouse {
                        -1.
                    } else {
                        1.
                    };
                    self.camera
                        .look(f64::from(dx) * factor, f64::from(dy) * factor * invert);
                }
            }
            Some(Finger::Pointer) => self.cursor_moved(to.map(f64::from).into()),
            _ => {}
        }
    }

    fn touch_end(&mut self, id: u64, event_loop: &ActiveEventLoop) {
        match self.touch.fingers.remove(&id) {
            Some(Finger::Stick { .. }) => self.set_stick(0., 0.),
            Some(Finger::Button(button)) => self.touch_release(button, event_loop),
            Some(Finger::Pointer) => {
                self.left_released();
                // No hover is left behind where the finger lifted.
                self.cursor_moved(winit::dpi::PhysicalPosition::new(-1., -1.));
            }
            _ => {}
        }
    }

    /// The movement keys the stick stands for, eight ways.
    fn set_stick(&mut self, dx: f32, dy: f32) {
        let bindings = self.gui.options.bindings.clone();
        let length = dx.hypot(dy);
        let live = length > STICK_RADIUS / 4. && self.touch_in_game() && self.captured;
        let (x, y) = (dx / length.max(1.), dy / length.max(1.));
        for (binding, held) in [
            (bindings[0], y < -0.38),
            (bindings[1], y > 0.38),
            (bindings[2], x < -0.38),
            (bindings[3], x > 0.38),
        ] {
            if live && held {
                self.keys.insert(binding);
            } else {
                self.keys.remove(&binding);
            }
        }
    }

    fn touch_press(&mut self, button: Button, event_loop: &ActiveEventLoop) {
        let bindings = self.gui.options.bindings.clone();
        if matches!(
            button,
            Button::Jump | Button::Sneak | Button::Mine | Button::Use
        ) && !self.captured
        {
            self.capture(true);
        }
        match button {
            Button::Jump => {
                self.keys.insert(bindings[4]);
            }
            Button::Sneak => {
                if !self.keys.remove(&bindings[5]) {
                    self.keys.insert(bindings[5]);
                }
            }
            Button::Mine => self.left_pressed(event_loop),
            Button::Use => self.right_button(ElementState::Pressed),
            Button::Inventory => self.game_key(KeyCode::KeyE, KeyCode::KeyE, event_loop),
            Button::Pause => self.game_key(KeyCode::Escape, KeyCode::Escape, event_loop),
        }
    }

    fn touch_release(&mut self, button: Button, _event_loop: &ActiveEventLoop) {
        match button {
            Button::Jump => {
                self.keys.remove(&self.gui.options.bindings[4]);
            }
            Button::Mine => self.left_released(),
            Button::Use => self.right_button(ElementState::Released),
            Button::Sneak | Button::Inventory | Button::Pause => {}
        }
    }

    /// The controls, drawn over the HUD with the game's font.
    pub(super) fn touch_mesh(&self, size: (u32, u32)) -> Mesh {
        let mut b = hud::Builder {
            mesh: Mesh::default(),
            scale: hud::gui_size(size).0,
            glyph_widths: &self.atlas.ui.glyph_widths,
        };
        if !self.touch.active || self.gui.screen != gui::Screen::Game || self.window.is_none() {
            return b.mesh;
        }
        let layout = self.touch_layout();
        let scale = b.scale;
        let gui = |rect: [f32; 4]| rect.map(|v| (v / scale).round());
        let held = |button| {
            self.touch
                .fingers
                .values()
                .any(|f| matches!(f, Finger::Button(b) if *b == button))
        };
        let sneaking = self.keys.contains(&self.gui.options.bindings[5]);
        for &(button, rect) in &layout.buttons {
            let lit = held(button) || (button == Button::Sneak && sneaking);
            let label = match button {
                Button::Jump => "Jump",
                Button::Sneak => "Sneak",
                Button::Mine => "Mine",
                Button::Use => "Use",
                Button::Inventory => "Inventory",
                Button::Pause if self.item_browser_active() => "Close",
                Button::Pause => "Pause",
            };
            panel(&mut b, gui(rect), lit, label);
        }
        if self.touch_in_game() {
            let stick = self.touch.fingers.values().find_map(|f| match f {
                Finger::Stick { origin, at } => Some((*origin, *at)),
                _ => None,
            });
            let (origin, at) = stick.unwrap_or((layout.stick_home, layout.stick_home));
            let reach = STICK_RADIUS * layout.unit;
            let (dx, dy) = (at[0] - origin[0], at[1] - origin[1]);
            let pull = (reach / dx.hypot(dy).max(reach)).min(1.);
            let knob = [origin[0] + dx * pull, origin[1] + dy * pull];
            let base = reach + 16. * layout.unit;
            let alpha = if stick.is_some() { 0.35 } else { 0.18 };
            b.alpha(
                gui([origin[0] - base, origin[1] - base, base * 2., base * 2.]),
                [0.; 3],
                alpha,
            );
            let size = 22. * layout.unit;
            b.alpha(
                gui([knob[0] - size, knob[1] - size, size * 2., size * 2.]),
                [1.; 3],
                alpha + 0.15,
            );
        }
        b.mesh
    }
}

/// A translucent button: dark, lighter while held, with a pale edge and its name.
fn panel(b: &mut hud::Builder<'_>, [x, y, w, h]: [f32; 4], lit: bool, label: &str) {
    b.alpha(
        [x, y, w, h],
        if lit { [0.55; 3] } else { [0.; 3] },
        if lit { 0.55 } else { 0.35 },
    );
    for edge in [
        [x, y, w, 1.],
        [x, y + h - 1., w, 1.],
        [x, y, 1., h],
        [x + w - 1., y, 1., h],
    ] {
        b.alpha(edge, [1.; 3], 0.45);
    }
    b.center(
        label,
        x + (w / 2.).floor(),
        y + ((h - 8.) / 2.).floor(),
        [1.; 3],
    );
}
