//! Controllers on Windows and Linux, through gilrs.

use std::collections::HashMap;

use ::gilrs::{Axis, Button, EventType, GamepadId, Gilrs, GilrsBuilder, MappingSource};

use super::*;

pub(super) struct Source {
    gilrs: Option<Gilrs>,
    /// The controller last used, when several are connected.
    active: Option<GamepadId>,
    /// Every device heard from, and whether its layout is known.
    known: HashMap<GamepadId, bool>,
}

impl Default for Source {
    fn default() -> Self {
        Self {
            // Unfiltered: the dead zones in `gamepad` are the only ones.
            gilrs: GilrsBuilder::new()
                .with_default_filters(false)
                .build()
                .map_err(|error| eprintln!("Controllers are unavailable: {error}"))
                .ok(),
            active: None,
            known: HashMap::new(),
        }
    }
}

impl Source {
    /// Reads the controller last used into `state`; true when it went away.
    pub fn poll(&mut self, state: &mut State) -> bool {
        let Some(gilrs) = &mut self.gilrs else {
            return false;
        };
        let mut gone = false;
        while let Some(event) = gilrs.next_event() {
            let known = *self.known.entry(event.id).or_insert_with(|| {
                let pad = gilrs.gamepad(event.id);
                let known = layout_known(cfg!(windows), pad.uuid(), pad.mapping_source());
                eprintln!(
                    "Controller {:?} ({:04x}:{:04x}) {}",
                    pad.os_name(),
                    pad.vendor_id().unwrap_or(0),
                    pad.product_id().unwrap_or(0),
                    if known {
                        "found"
                    } else {
                        "ignored: unknown layout"
                    }
                );
                known
            });
            if !known {
                continue;
            }
            let pressed =
                matches!(event.event, EventType::ButtonChanged(_, v, _) if v > TRIGGER_THRESHOLD);
            if self.active != Some(event.id) {
                // Another controller takes over with a button, not with a drifting stick.
                let first =
                    self.active.is_none() && matches!(event.event, EventType::AxisChanged(..));
                if !pressed && !first {
                    continue;
                }
                self.active = Some(event.id);
                *state = State::default();
            }
            match event.event {
                EventType::ButtonChanged(button, ..) => state.set(button_bit(button), pressed),
                EventType::AxisChanged(axis, value, _) => match axis {
                    Axis::LeftStickX => state.left[0] = value,
                    Axis::LeftStickY => state.left[1] = value,
                    Axis::RightStickX => state.right[0] = value,
                    Axis::RightStickY => state.right[1] = value,
                    // Many controllers report the d-pad as two axes.
                    Axis::DPadX => {
                        state.set(LEFT, value < -0.5);
                        state.set(RIGHT, value > 0.5);
                    }
                    Axis::DPadY => {
                        state.set(DOWN, value < -0.5);
                        state.set(UP, value > 0.5);
                    }
                    _ => {}
                },
                EventType::Disconnected => {
                    self.active = None;
                    gone = true;
                }
                _ => {}
            }
        }
        gone
    }
}

/// Windows lists every device with a joystick interface, some keyboards and mice among them.
/// For one that is neither a gamepad to Windows (gilrs gives those a nil UUID) nor in SDL's
/// list, gilrs takes the axes for sticks and triggers by their number alone: an axis at rest in
/// its middle is then a trigger held halfway, until the device is unplugged. Linux's drivers
/// name their axes.
fn layout_known(windows: bool, uuid: [u8; 16], mapping: MappingSource) -> bool {
    !windows || uuid == [0; 16] || mapping == MappingSource::SdlMappings
}

fn button_bit(button: Button) -> u32 {
    match button {
        Button::South => A,
        Button::East => B,
        Button::West => X,
        Button::North => Y,
        Button::LeftTrigger => LB,
        Button::RightTrigger => RB,
        Button::LeftTrigger2 => LT,
        Button::RightTrigger2 => RT,
        Button::Select => BACK,
        Button::Start => START,
        Button::LeftThumb => LEFT_STICK,
        Button::RightThumb => RIGHT_STICK,
        Button::DPadUp => UP,
        Button::DPadDown => DOWN,
        Button::DPadLeft => LEFT,
        Button::DPadRight => RIGHT,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_keyboards_joystick_interface_is_no_controller() {
        let keyboard = [3, 0, 0, 0, 0x34, 0x12, 0, 0, 0x78, 0x56, 0, 0, 0, 0, 0, 0];
        assert!(!layout_known(true, keyboard, MappingSource::Driver));
        // One in SDL's list, one that is a gamepad to Windows, and one of Linux's.
        assert!(layout_known(true, keyboard, MappingSource::SdlMappings));
        assert!(layout_known(true, [0; 16], MappingSource::Driver));
        assert!(layout_known(false, keyboard, MappingSource::Driver));
    }
}
