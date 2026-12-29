//! Persistent, click-to-move arrangement and shortcut controls, separate from quick selection.
use super::*;
use crate::settings::{Settings, parse_key};
use winit::keyboard::KeyCode;

#[derive(Default)]
pub(super) struct Organizer {
    pub selected: Option<usize>,
    pub binding: Option<String>,
    undo: Vec<(Layout, usize)>,
    pub(super) status: String,
}

#[derive(Clone, Copy)]
enum Action {
    Previous,
    Next,
    Earlier,
    Later,
    First,
    Slot(usize),
    Bind(usize),
    Undo,
    Cancel,
    Done,
}
struct Button {
    rect: [f32; 4],
    label: String,
    action: Action,
    enabled: bool,
    selected: bool,
}
fn inside(point: Vec2, [x, y, w, h]: [f32; 4]) -> bool {
    point.x >= x && point.x < x + w && point.y >= y && point.y < y + h
}

impl Wheel {
    pub fn organizing(&self) -> bool {
        self.organizer.is_some()
    }

    pub fn organize(&mut self) {
        self.grabbed = None;
        self.pointer = Vec2::ZERO;
        self.organizer = Some(Organizer::default());
    }

    fn organizer_buttons(
        &self,
        layout: &Layout,
        library: &Library,
        settings: &Settings,
    ) -> Vec<Button> {
        let Some(editor) = &self.organizer else {
            return Vec::new();
        };
        let page = self.page(layout);
        let mut buttons = Vec::new();
        let mut add = |rect, label: String, action, enabled, selected| {
            buttons.push(Button {
                rect,
                label,
                action,
                enabled,
                selected,
            });
        };
        add(
            [-148., -88., 44., 18.],
            "< Prev".into(),
            Action::Previous,
            self.pages(layout) > 1,
            false,
        );
        add(
            [104., -88., 44., 18.],
            "Next >".into(),
            Action::Next,
            self.pages(layout) > 1,
            false,
        );
        let moving = editor.selected.is_some();
        add(
            [-148., -66., 96., 18.],
            "Move page <".into(),
            Action::Earlier,
            !moving && page > 0 && page < layout.pages(),
            false,
        );
        add(
            [-48., -66., 96., 18.],
            "Make first".into(),
            Action::First,
            !moving && page > 0 && page < layout.pages(),
            false,
        );
        add(
            [52., -66., 96., 18.],
            "Move page >".into(),
            Action::Later,
            !moving && page + 1 < layout.pages(),
            false,
        );
        for slot in 0..SLOTS {
            let index = page * SLOTS + slot;
            let id = layout.get(index);
            let name = id
                .map(|id| library.find(id).map_or(id, |clip| clip.name.as_str()))
                .unwrap_or("Empty slot");
            let y = -44. + slot as f32 * 15.;
            add(
                [-148., y, 202., 15.],
                format!("{}. {name}", slot + 1),
                Action::Slot(index),
                id.is_some() || moving,
                editor.selected == Some(index),
            );
            let binding = id
                .and_then(|id| settings.emote_keys.get(id))
                .and_then(|name| parse_key(name));
            let waiting = id.is_some() && editor.binding.as_deref() == id;
            let label = if waiting {
                "Press key...".into()
            } else {
                binding
                    .map(crate::gui::key_name)
                    .unwrap_or_else(|| "Bind key".into())
            };
            add(
                [58., y, 90., 15.],
                label,
                Action::Bind(index),
                id.is_some() && !moving,
                waiting,
            );
        }
        add(
            [-148., 92., 66., 18.],
            "Undo move".into(),
            Action::Undo,
            !editor.undo.is_empty(),
            false,
        );
        add(
            [-78., 92., 152., 18.],
            "Cancel selection".into(),
            Action::Cancel,
            moving || editor.binding.is_some(),
            false,
        );
        add(
            [78., 92., 70., 18.],
            "Done".into(),
            Action::Done,
            true,
            false,
        );
        buttons
    }

    /// True when a layout change needs saving. Clicking a binding never plays an emote.
    pub fn organizer_press(
        &mut self,
        layout: &mut Layout,
        library: &Library,
        settings: &Settings,
    ) -> bool {
        let action = self
            .organizer_buttons(layout, library, settings)
            .into_iter()
            .find(|button| button.enabled && inside(self.pointer, button.rect))
            .map(|button| button.action);
        let Some(action) = action else {
            return false;
        };
        let page = self.page(layout);
        let Some(editor) = &mut self.organizer else {
            return false;
        };
        editor.binding = None;
        editor.status.clear();
        match action {
            Action::Previous => self.scroll(1, layout),
            Action::Next => self.scroll(-1, layout),
            Action::Done => self.close(),
            Action::Cancel => {
                editor.selected = None;
                self.page = page.min(layout.pages() - 1);
            }
            Action::Bind(slot) => editor.binding = layout.get(slot).map(str::to_owned),
            Action::Undo => {
                if let Some((previous, previous_page)) = editor.undo.pop() {
                    *layout = previous;
                    editor.selected = None;
                    self.page = previous_page.min(layout.pages() - 1);
                    editor.status = "Move undone".into();
                    return true;
                }
            }
            Action::Slot(to) => {
                if let Some(from) = editor.selected.take() {
                    if from != to {
                        editor.checkpoint(layout, page);
                        layout.swap(from, to);
                        self.page = page.min(layout.pages() - 1);
                        editor.status = "Emotes moved - saved".into();
                        return true;
                    }
                } else {
                    editor.selected = Some(to);
                }
            }
            Action::Earlier | Action::Later | Action::First => {
                let to = match action {
                    Action::Earlier => page - 1,
                    Action::Later => page + 1,
                    _ => 0,
                };
                editor.checkpoint(layout, page);
                layout.move_page(page, to);
                self.page = to;
                editor.status = "Page moved - saved".into();
                return true;
            }
        }
        false
    }

    /// Returns true if a binding changed. Escape cancels capture before closing the organizer.
    pub fn organizer_key(
        &mut self,
        key: KeyCode,
        layout: &Layout,
        settings: &mut Settings,
        external_conflict: Option<String>,
    ) -> bool {
        let Some(editor) = &mut self.organizer else {
            return false;
        };
        if let Some(id) = editor.binding.clone() {
            if key == KeyCode::Escape {
                editor.binding = None;
                editor.status.clear();
                return false;
            }
            if matches!(key, KeyCode::Delete | KeyCode::Backspace) {
                editor.binding = None;
                editor.status = "Shortcut cleared".into();
                return settings.emote_keys.remove(&id).is_some();
            }
            let name = format!("{key:?}");
            let conflict = settings
                .emote_key_conflict(key)
                .or(external_conflict)
                .or_else(|| {
                    settings
                        .emote_keys
                        .iter()
                        .find(|(other, bound)| **other != id && **bound == name)
                        .map(|(other, _)| format!("Used by emote: {other}"))
                });
            if let Some(conflict) = conflict {
                editor.status = conflict;
            } else if parse_key(&name).is_some() {
                settings.emote_keys.insert(id, name);
                editor.binding = None;
                editor.status = "Shortcut saved".into();
                return true;
            } else {
                editor.status = "Choose a letter, number or function key".into();
            }
            return false;
        }
        match key {
            KeyCode::Escape => {
                if editor.selected.take().is_none() {
                    self.close();
                }
            }
            KeyCode::ArrowLeft | KeyCode::PageUp => self.scroll(1, layout),
            KeyCode::ArrowRight | KeyCode::PageDown => self.scroll(-1, layout),
            _ => {}
        }
        false
    }

    pub fn build_organizer(
        &self,
        b: &mut Builder<'_>,
        (w, h): (f32, f32),
        layout: &Layout,
        library: &Library,
        settings: &Settings,
    ) {
        let Some(editor) = &self.organizer else {
            return;
        };
        let center = Vec2::new((w / 2.).floor(), (h / 2.).floor());
        b.alpha([center.x - 154., center.y - 118., 308., 236.], [0.; 3], 0.9);
        let title = if editor.binding.is_some() {
            "Press a key; Esc cancels; Delete clears"
        } else if editor.selected.is_some() {
            "Choose a destination slot (any page)"
        } else {
            "Organize emotes & shortcuts"
        };
        b.center(title, center.x, center.y - 108., [1., 1., 0.63]);
        let page = self.page(layout);
        let label = if page >= layout.pages() {
            "New page".into()
        } else {
            format!("Page {} / {}", page + 1, layout.pages())
        };
        b.center(&label, center.x, center.y - 82., [1.; 3]);
        for button in self.organizer_buttons(layout, library, settings) {
            let [x, y, width, height] = button.rect;
            let hot = button.enabled && inside(self.pointer, button.rect);
            let shade = if hot {
                0.4
            } else if button.selected {
                0.3
            } else {
                0.16
            };
            b.solid([center.x + x, center.y + y, width, height], [shade; 3]);
            let color = if !button.enabled {
                [0.4; 3]
            } else if button.selected {
                [1., 1., 0.63]
            } else {
                [1.; 3]
            };
            let label = crate::hud::fit(&button.label, b, width - 8.);
            b.text(
                &label,
                center.x + x + 4.,
                center.y + y + (height - 8.) / 2.,
                color,
            );
        }
        let hint = if !editor.status.is_empty() {
            editor.status.as_str()
        } else if editor.selected.is_some() {
            "Click another emote to swap, or an empty slot"
        } else {
            "Click a slot to move it. Changes save automatically."
        };
        b.center(
            &crate::hud::fit(hint, b, 300.),
            center.x,
            center.y + 81.,
            [1., 1., 0.63],
        );
        let pointer = center + self.pointer;
        b.solid([pointer.x - 2., pointer.y - 2., 5., 5.], [0.; 3]);
        b.solid([pointer.x - 1., pointer.y - 1., 3., 3.], [1.; 3]);
    }
}
impl Organizer {
    fn checkpoint(&mut self, layout: &Layout, page: usize) {
        if self.undo.len() == 32 {
            self.undo.remove(0);
        }
        self.undo.push((layout.clone(), page));
    }
}
