//! Game controllers. In the world the left stick walks, the right one looks, RT mines and LT
//! uses, A jumps, the right stick's click turns sneaking on or off, B drops, X and Y open the
//! inventory, LB and RB turn the hotbar, the left stick's click is F5, Start pauses, Back opens
//! chat, and the d-pad is F3 (up), F1 (down), F2 (left) and zoom (right, held). In a screen
//! either stick moves the pointer and the d-pad steps it between buttons or slots; A and X
//! click, Y shift-clicks, B and Start are Escape. In chat Y sends the line, the triggers page
//! and a stick scrolls. The actions are the player's own keys, whatever they are bound to.

use super::*;

#[cfg(target_os = "macos")]
mod apple;
#[cfg(target_os = "macos")]
use apple::Source;
#[cfg(not(any(target_os = "macos", target_arch = "wasm32")))]
mod gilrs;
#[cfg(not(any(target_os = "macos", target_arch = "wasm32")))]
use self::gilrs::Source;

/// The browser build has no controllers.
#[cfg(target_arch = "wasm32")]
#[derive(Default)]
struct Source;
#[cfg(target_arch = "wasm32")]
impl Source {
    fn poll(&mut self, _state: &mut State) -> bool {
        false
    }
}

const A: u32 = 1;
const B: u32 = 1 << 1;
const X: u32 = 1 << 2;
const Y: u32 = 1 << 3;
const LB: u32 = 1 << 4;
const RB: u32 = 1 << 5;
const LT: u32 = 1 << 6;
const RT: u32 = 1 << 7;
const BACK: u32 = 1 << 8;
const START: u32 = 1 << 9;
const LEFT_STICK: u32 = 1 << 10;
const RIGHT_STICK: u32 = 1 << 11;
const UP: u32 = 1 << 12;
const DOWN: u32 = 1 << 13;
const LEFT: u32 = 1 << 14;
const RIGHT: u32 = 1 << 15;

/// XInput's dead zones and trigger threshold.
const LEFT_DEAD_ZONE: f32 = 7849. / 32767.;
const RIGHT_DEAD_ZONE: f32 = 8689. / 32767.;
#[cfg(not(target_arch = "wasm32"))]
const TRIGGER_THRESHOLD: f32 = 30. / 255.;
/// A stick at full travel: mouse pixels a second, and pointer pixels in a 1280-wide window.
const LOOK_SPEED: f32 = 1500.;
const POINTER_SPEED: f32 = 700.;
/// How far a stick goes before it scrolls the chat.
const CHAT_STICK: f32 = 0.5;

const ARROWS: [(u32, KeyCode, [f32; 2]); 4] = [
    (UP, KeyCode::ArrowUp, [0., -1.]),
    (DOWN, KeyCode::ArrowDown, [0., 1.]),
    (LEFT, KeyCode::ArrowLeft, [-1., 0.]),
    (RIGHT, KeyCode::ArrowRight, [1., 0.]),
];

/// The controller as it reports itself: sticks -1 to 1, right and up positive.
#[derive(Default)]
struct State {
    left: [f32; 2],
    right: [f32; 2],
    buttons: u32,
    /// Pressed since the last update, so a tap between two frames counts.
    tapped: u32,
}

impl State {
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    fn set(&mut self, button: u32, down: bool) {
        if down {
            // A held trigger reports every change of its travel.
            self.tapped |= button & !self.buttons;
            self.buttons |= button;
        } else {
            self.buttons &= !button;
        }
    }

    fn take_held(&mut self) -> u32 {
        self.buttons | std::mem::take(&mut self.tapped)
    }
}

/// Something held in a screen: acts at once, after 400 ms, then every 150 ms.
struct Repeat<T> {
    held: Option<(T, Instant)>,
}

impl<T: Copy + PartialEq> Repeat<T> {
    fn update(&mut self, value: Option<T>, now: Instant) -> Option<T> {
        let Some(value) = value else {
            self.held = None;
            return None;
        };
        let wait = match self.held {
            Some((held, due)) if held == value => {
                if now < due {
                    return None;
                }
                150
            }
            _ => 400,
        };
        self.held = Some((value, now + Duration::from_millis(wait)));
        Some(value)
    }
}

pub(crate) struct Pad {
    source: Source,
    state: State,
    last_held: u32,
    last_update: Instant,
    /// `App::captured` at the last update.
    captured: bool,
    /// The pointer is the controller's until the mouse moves.
    pub used: bool,
    placed: bool,
    pub forward: f32,
    pub strafe: f32,
    pub jump: bool,
    pub sneaking: bool,
    pub zoom: bool,
    /// What holds the mouse's left and right buttons.
    mouse: [u32; 2],
    /// Parts of a pixel the pointer has still to move.
    pointer: [f32; 2],
    arrow: Repeat<usize>,
    chat_scroll: Repeat<i8>,
}

impl Default for Pad {
    fn default() -> Self {
        Self {
            source: Source::default(),
            state: State::default(),
            last_held: 0,
            last_update: Instant::now(),
            captured: false,
            used: false,
            placed: false,
            forward: 0.,
            strafe: 0.,
            jump: false,
            sneaking: false,
            zoom: false,
            mouse: [0; 2],
            pointer: [0.; 2],
            arrow: Repeat { held: None },
            chat_scroll: Repeat { held: None },
        }
    }
}

/// A stick past its dead zone, as -1 to 1 of the travel left on each axis.
fn past_dead_zone(stick: [f32; 2], dead_zone: f32) -> [f32; 2] {
    stick.map(|v| ((v.abs() - dead_zone) / (1. - dead_zone)).clamp(0., 1.) * v.signum())
}

/// The target the d-pad steps to: the nearest one ahead, no further aside than ahead.
fn step(from: [f32; 2], direction: [f32; 2], targets: &[[f32; 2]]) -> Option<[f32; 2]> {
    targets
        .iter()
        .filter_map(|&to| {
            let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
            let along = dx * direction[0] + dy * direction[1];
            let across = (dx * direction[1]).abs() + (dy * direction[0]).abs();
            // Past a few pixels, so the target under the pointer is not taken again.
            (along > 4. && across <= along).then_some((along + 2. * across, to))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, to)| to)
}

impl App {
    pub(super) fn update_pad(&mut self, event_loop: &ActiveEventLoop) {
        let Some(window) = &self.window else {
            return;
        };
        if self.benchmark.is_some() {
            return;
        }
        let (focused, size) = (window.has_focus(), self.window_size);
        let now = Instant::now();
        if self.pad.source.poll(&mut self.pad.state) {
            self.pad.state = State::default();
            self.pad.sneaking = false;
            self.pad.used = false;
        }
        // After a stall, do not fling the view.
        let seconds = now
            .duration_since(self.pad.last_update)
            .as_secs_f32()
            .min(0.1);
        self.pad.last_update = now;
        let held = self.pad.state.take_held();
        let pressed = held & !self.pad.last_held;
        self.pad.last_held = held;
        if !focused {
            self.release_pad();
            return;
        }
        let left = past_dead_zone(self.pad.state.left, LEFT_DEAD_ZONE);
        let right = past_dead_zone(self.pad.state.right, RIGHT_DEAD_ZONE);
        self.pad.used |= pressed != 0 || left != [0.; 2] || right != [0.; 2];
        let captured = self.captured;
        let switched = std::mem::replace(&mut self.pad.captured, captured) != captured;
        if switched {
            // A held button must not carry over between the world and a screen.
            self.release_pad();
        }
        if !captured && self.pad.used && (switched || !self.pad.placed) {
            self.pad.placed = true;
            self.move_pointer([size.0 as f32 / 2., size.1 as f32 / 2.]);
        }
        self.pad.jump &= held & A != 0;
        if self.pad.zoom && held & RIGHT == 0 {
            self.release_pad_zoom();
        }
        for button in 0..2 {
            if held & self.pad.mouse[button] == 0 {
                self.release_pad_mouse(button);
            }
        }
        if pressed & START != 0 {
            self.pad_key(KeyCode::Escape, event_loop);
        }
        for (button, notch) in [(LB, 1.), (RB, -1.)] {
            if pressed & button != 0 {
                self.mouse_wheel(MouseScrollDelta::LineDelta(0., notch));
            }
        }
        // Start may have opened or closed a screen; the next update is in the new one.
        if self.captured != captured {
            return;
        }
        if captured {
            self.pad_world(pressed, left, right, seconds, event_loop);
        } else if self.gui.screen == gui::Screen::Chat {
            self.pad_chat(pressed, held, [left[1], right[1]], now, event_loop);
        } else {
            let stick = [0, 1].map(|i| if left[i] != 0. { left[i] } else { right[i] });
            self.pad_screen(pressed, held, stick, seconds, now, event_loop);
        }
    }

    fn pad_world(
        &mut self,
        pressed: u32,
        left: [f32; 2],
        right: [f32; 2],
        seconds: f32,
        event_loop: &ActiveEventLoop,
    ) {
        self.pad.forward = left[1];
        self.pad.strafe = -left[0];
        self.pad.jump |= pressed & A != 0;
        self.pad.sneaking ^= pressed & RIGHT_STICK != 0;
        if pressed & RIGHT != 0 {
            self.wheel = 0.;
            self.pad.zoom = true;
        }
        if right != [0.; 2] {
            let turn = f64::from(LOOK_SPEED * seconds);
            self.turn_view(f64::from(right[0]) * turn, -f64::from(right[1]) * turn);
        }
        if pressed & RT != 0 {
            self.pad.mouse[0] = RT;
            self.left_pressed(event_loop);
        }
        if pressed & LT != 0 {
            self.pad.mouse[1] = LT;
            self.right_button(ElementState::Pressed);
        }
        let bindings = &self.gui.options.bindings;
        let keys = [
            (B, bindings[7]),
            (X | Y, bindings[6]),
            (BACK, bindings[8]),
            (LEFT_STICK, bindings[settings::CAMERA_BINDING]),
            (UP, bindings[settings::DEBUG_BINDING]),
            (DOWN, bindings[settings::HIDE_HUD_BINDING]),
            (LEFT, bindings[settings::SCREENSHOT_BINDING]),
        ];
        for (button, key) in keys {
            if pressed & button != 0 {
                self.pad_key(key, event_loop);
            }
        }
    }

    fn pad_screen(
        &mut self,
        pressed: u32,
        held: u32,
        stick: [f32; 2],
        seconds: f32,
        now: Instant,
        event_loop: &ActiveEventLoop,
    ) {
        if let Some(arrow) = self.pad_arrow(pressed, held, now) {
            self.step_pointer(ARROWS[arrow].2);
        }
        let speed = POINTER_SPEED * self.window_size().0 as f32 / 1280. * seconds;
        self.pad.pointer[0] += stick[0] * speed;
        self.pad.pointer[1] -= stick[1] * speed;
        // Whole pixels, which is what the system's cursor keeps.
        let moved = self.pad.pointer.map(f32::trunc);
        if moved != [0.; 2] {
            self.pad.pointer = self.pad.pointer.map(f32::fract);
            self.move_pointer([self.cursor[0] + moved[0], self.cursor[1] + moved[1]]);
        }
        if pressed & B != 0 {
            self.pad_key(KeyCode::Escape, event_loop);
        }
        if pressed & A != 0 {
            self.pad.mouse[0] = A;
            self.left_pressed(event_loop);
        }
        if pressed & X != 0 {
            self.pad.mouse[1] = X;
            self.right_button(ElementState::Pressed);
        }
        if pressed & Y != 0 {
            if self.item_browser_active() && self.items.viewer.is_none() {
                self.shift_click();
            } else if !self.gui.screen.accepts_text() {
                self.pad_key(self.gui.options.bindings[6], event_loop);
            }
        }
    }

    fn pad_chat(
        &mut self,
        pressed: u32,
        held: u32,
        sticks: [f32; 2],
        now: Instant,
        event_loop: &ActiveEventLoop,
    ) {
        if let Some(arrow) = self.pad_arrow(pressed, held, now) {
            self.pad_key(ARROWS[arrow].1, event_loop);
        }
        let scroll = if sticks.iter().any(|&y| y > CHAT_STICK) {
            Some(1)
        } else if sticks.iter().any(|&y| y < -CHAT_STICK) {
            Some(-1)
        } else {
            None
        };
        if let Some(notch) = self.pad.chat_scroll.update(scroll, now) {
            self.mouse_wheel(MouseScrollDelta::LineDelta(0., f32::from(notch)));
        }
        for (button, key) in [
            (LT, KeyCode::PageUp),
            (RT, KeyCode::PageDown),
            (Y, KeyCode::Enter),
            (B, KeyCode::Escape),
        ] {
            if pressed & button != 0 {
                self.pad_key(key, event_loop);
            }
        }
    }

    /// The d-pad's direction in `ARROWS`, when it steps. One held over from the world does not.
    fn pad_arrow(&mut self, pressed: u32, held: u32, now: Instant) -> Option<usize> {
        let current = self.pad.arrow.held.map(|(arrow, _)| arrow);
        let arrow = ARROWS
            .iter()
            .position(|a| pressed & a.0 != 0)
            .or(current.filter(|&arrow| held & ARROWS[arrow].0 != 0));
        self.pad.arrow.update(arrow, now)
    }

    fn pad_key(&mut self, key: KeyCode, event_loop: &ActiveEventLoop) {
        if self.gui.screen == gui::Screen::Game {
            self.game_press(key, None, false, event_loop);
        } else {
            self.menu_key(key, None, event_loop);
        }
    }

    fn step_pointer(&mut self, direction: [f32; 2]) {
        let size = self.window_size();
        let (scale, logical) = hud::gui_size(size);
        let window = self
            .remote
            .as_ref()
            .and_then(|s| s.inventory.window.as_ref());
        let targets = if self.gui.screen != gui::Screen::Game {
            self.gui.button_centers(logical)
        } else if let Some(window) = window
            && self.items.viewer.is_none()
        {
            hud::slot_centers(window, logical)
        } else {
            return;
        };
        if let Some(to) = step(self.cursor.map(|v| v / scale), direction, &targets) {
            self.move_pointer(to.map(|v| (v * scale).round()));
        }
    }

    fn move_pointer(&mut self, to: [f32; 2]) {
        let Some(window) = &self.window else {
            return;
        };
        let size = self.window_size;
        let position = winit::dpi::PhysicalPosition::new(
            f64::from(to[0].clamp(0., size.0.max(1) as f32 - 1.)),
            f64::from(to[1].clamp(0., size.1.max(1) as f32 - 1.)),
        );
        // Wayland keeps its cursor where it is; the buttons still light up under the pointer.
        let _ = window.set_cursor_position(position);
        self.cursor_moved(position);
    }

    fn release_pad(&mut self) {
        self.pad.forward = 0.;
        self.pad.strafe = 0.;
        self.pad.jump = false;
        self.pad.pointer = [0.; 2];
        self.pad.arrow.held = None;
        self.pad.chat_scroll.held = None;
        if self.pad.zoom {
            self.release_pad_zoom();
        }
        for button in 0..2 {
            self.release_pad_mouse(button);
        }
    }

    fn release_pad_zoom(&mut self) {
        self.pad.zoom = false;
        self.wheel = 0.;
        self.reset_zoom();
    }

    fn release_pad_mouse(&mut self, button: usize) {
        if std::mem::take(&mut self.pad.mouse[button]) == 0 {
            return;
        }
        if button == 0 {
            self.left_released();
        } else {
            self.right_button(ElementState::Released);
        }
    }
}

#[cfg(test)]
mod tests;
