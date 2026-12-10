//! The emote editor: the player in the world under an orbiting camera, with the clip's bones
//! on the left, the chosen bone's values on the right and its keys along the bottom.
//!
//! A value is changed by dragging its field sideways (Shift for a tenth of the speed), by the
//! mouse wheel over it, or put back to rest with a right click; each change keys the bone at
//! the playhead. Keys are dragged along the timeline, the playhead by dragging anywhere else on
//! it. A click on the player picks the bone under the pointer; a drag turns the camera.
//!
//! This module is the editor's state, drawing and input. What needs the rest of the client
//! (saving, loading a model's file, finding the bone under the pointer, closing) it asks for
//! with a [`Request`].

use crate::{
    emote::{Bone, Channel, Clip, Ease, Library, Model, Socket, Target},
    hud::{Builder, fit},
};
use std::sync::Arc;
use winit::keyboard::KeyCode;

const TOP: f32 = 14.;
const LEFT: f32 = 78.;
const RIGHT: f32 = 118.;
const TIMELINE: f32 = 66.;
const ROW: f32 = 9.;
/// Where the timeline's tracks begin, after their names.
const TRACKS: f32 = 36.;
const UNDO_STEPS: usize = 200;
const YELLOW: [f32; 3] = [1., 1., 0.63];
const GREY: [f32; 3] = [0.63; 3];

/// What the editor shows the values of: the clip's own settings, or one of its bones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selection {
    Clip,
    Target(Target),
}

/// What the editor needs done that it cannot do itself.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    None,
    /// Write the clip to the emotes folder.
    Save,
    /// Leave the editor.
    Close,
    /// Find the bone drawn under this point of the screen (GUI pixels) and `select` it.
    Pick([f32; 2]),
    /// Read this model from the models folder and `attach` it.
    AttachModel(String),
    /// Convert this animation file of the emotes folder and `load` it.
    Import(String),
    /// Show the folder the open list reads in the file manager: the models folder, or the
    /// emotes folder that animations to import go in.
    OpenFolder {
        models: bool,
    },
}

/// The keys held with the mouse or a key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub control: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Field {
    Value(Channel, usize),
    /// All three of a scale at once.
    ScaleAll,
    Length,
    LoopStart,
    FadeIn,
    FadeOut,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    Save,
    Close,
    Undo,
    Redo,
    Name,
    Select(Selection),
    Play,
    Start,
    End,
    PreviousKey,
    NextKey,
    ToggleKey(Channel),
    CycleEase(Channel),
    Loop,
    CancelOnMove,
    HeadLook,
    ModelMenu,
    Attach(usize),
    ImportMenu,
    Import(usize),
    OpenFolder,
    CloseLoop,
    NextSocket,
    RemoveModel,
    Copy,
    Paste,
    DeleteKeys,
}

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    Text([f32; 3]),
    Button {
        act: Act,
        /// Drawn as chosen or switched on.
        lit: bool,
        /// A list's row: its text starts at the left, with a dot when it has keys.
        row: Option<bool>,
    },
    Field {
        field: Field,
        value: f32,
    },
}

#[derive(Clone, Debug, PartialEq)]
struct Widget {
    rect: [f32; 4],
    label: String,
    kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    /// A field being dragged from where the pointer and its value were.
    Field {
        field: Field,
        from: f32,
        value: f32,
    },
    /// The left button on the view: a click picks a bone unless the pointer moves.
    View {
        from: [f32; 2],
        last: [f32; 2],
        turned: bool,
    },
    /// The right button on the view.
    Orbit {
        last: [f32; 2],
    },
    Scrub,
    Key {
        channel: Channel,
        tick: f32,
    },
}

fn inside(p: [f32; 2], r: [f32; 4]) -> bool {
    p[0] >= r[0] && p[0] < r[0] + r[2] && p[1] >= r[1] && p[1] < r[1] + r[3]
}

fn bone_label(bone: Bone) -> &'static str {
    match bone {
        Bone::Root => "Whole body",
        Bone::Head => "Head",
        Bone::Torso => "Torso",
        Bone::RightArm => "Right arm",
        Bone::LeftArm => "Left arm",
        Bone::RightLeg => "Right leg",
        Bone::LeftLeg => "Left leg",
    }
}

fn channel_label(channel: Channel) -> &'static str {
    match channel {
        Channel::Rot => "Turn",
        Channel::Pos => "Move",
        Channel::Bend => "Bend",
        Channel::Scale => "Scale",
    }
}

fn axis_label(channel: Channel, axis: usize) -> &'static str {
    match channel {
        Channel::Rot => ["Pitch", "Yaw", "Roll"][axis],
        Channel::Bend => ["Angle", "Hinge", "Twist"][axis],
        Channel::Pos | Channel::Scale => ["X", "Y", "Z"][axis],
    }
}

fn ease_label(ease: Ease) -> &'static str {
    match ease {
        Ease::Linear => "Line",
        Ease::In => "In",
        Ease::Out => "Out",
        Ease::InOut => "Both",
        Ease::Step => "Step",
    }
}

impl Field {
    /// The least and most a field takes, how far a pixel of dragging and a notch of the wheel
    /// move it, and the step it is rounded to.
    fn range(self, model: bool) -> (f32, f32, f32, f32, f32) {
        match self {
            Self::Value(Channel::Rot | Channel::Bend, _) => (-360., 360., 1., 5., 0.1),
            Self::Value(Channel::Pos, _) => (-64., 64., 0.1, 0.5, 0.01),
            Self::Value(Channel::Scale, _) | Self::ScaleAll => {
                (if model { 0. } else { 0.05 }, 8., 0.01, 0.1, 0.01)
            }
            Self::Length => (1., 2400., 0.25, 1., 1.),
            Self::LoopStart | Self::FadeIn | Self::FadeOut => (0., 2400., 0.25, 1., 1.),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Value(channel, axis) => axis_label(channel, axis),
            Self::ScaleAll => "All",
            Self::Length => "Length",
            Self::LoopStart => "Loop from",
            Self::FadeIn => "Fade in",
            Self::FadeOut => "Fade out",
        }
    }
}

/// A number as a field shows it.
fn value_text(value: f32) -> String {
    let rounded = (value * 100.).round() / 100.;
    if rounded.fract() == 0. {
        format!("{rounded:.0}")
    } else {
        format!("{rounded}")
    }
}

pub struct Editor {
    clip: Clip,
    /// The clip as it is played, made again after each change.
    shown: Option<Arc<Clip>>,
    /// The playhead, in ticks: whole while it stands still.
    tick: f32,
    playing: bool,
    selected: Selection,
    undo: Vec<Clip>,
    redo: Vec<Clip>,
    /// Changed since it was opened or saved.
    changed: bool,
    /// The file the clip is saved to, once it has one.
    pub id: Option<String>,
    /// The camera: its turn about the player, its tilt and how far off it is.
    yaw: f32,
    pitch: f32,
    distance: f32,
    drag: Option<Drag>,
    cursor: [f32; 2],
    naming: bool,
    /// The list of models to add is open in place of the bones.
    model_menu: bool,
    /// The list of animation files to convert is open there instead.
    import_menu: bool,
    scroll: usize,
    status: String,
    /// Escape was pressed with changes unsaved: again leaves without them.
    leaving: bool,
    /// A copied pose: each channel's values.
    copied: Vec<(Channel, [f32; 3])>,
}

impl Editor {
    /// Opens `clip`, which is saved to `id` if it already has a file. The camera starts in
    /// front of a player facing `body_yaw` (radians, as the entity has it).
    pub fn new(clip: Clip, id: Option<String>, body_yaw: f32) -> Self {
        Self {
            clip,
            shown: None,
            tick: 0.,
            playing: false,
            selected: Selection::Target(Target::Bone(Bone::RightArm)),
            undo: Vec::new(),
            redo: Vec::new(),
            changed: false,
            id,
            yaw: body_yaw + 0.5,
            pitch: 0.15,
            distance: 3.2,
            drag: None,
            cursor: [0.; 2],
            naming: false,
            model_menu: false,
            import_menu: false,
            scroll: 0,
            status: String::new(),
            leaving: false,
            copied: Vec::new(),
        }
    }

    pub fn clip(&self) -> &Clip {
        &self.clip
    }

    pub fn tick(&self) -> f32 {
        self.tick
    }

    pub fn selected(&self) -> Selection {
        self.selected
    }

    /// Whether the clip has changes that are not saved.
    pub fn unsaved(&self) -> bool {
        self.changed
    }

    /// The clip to pose the player with, as it now is.
    pub fn shown(&mut self) -> Arc<Clip> {
        let clip = &self.clip;
        self.shown
            .get_or_insert_with(|| Arc::new(clip.clone()))
            .clone()
    }

    /// The camera: its turn about the player (at the player's body yaw it is straight in front
    /// of it), its tilt above level, and how far off it is, in radians and blocks.
    pub fn orbit(&self) -> (f32, f32, f32) {
        (self.yaw, self.pitch, self.distance)
    }

    pub fn say(&mut self, status: impl Into<String>) {
        self.status = status.into();
    }

    /// The clip was written to `id`.
    pub fn saved(&mut self, id: &str) {
        self.id = Some(id.to_owned());
        self.clip.id = id.to_owned();
        self.changed = false;
        self.leaving = false;
        self.status = format!("Saved {id}.json");
    }

    /// Chooses what the values and the timeline show.
    pub fn select(&mut self, target: Target) {
        self.selected = Selection::Target(target);
        self.model_menu = false;
        self.import_menu = false;
    }

    /// Takes a clip converted from another program's file in place of the one being edited,
    /// as a new emote with no file yet. Undo brings the old clip back.
    pub fn load(&mut self, clip: Clip) {
        self.checkpoint();
        let tracks = clip.tracks().len();
        *self.edit() = clip;
        self.id = None;
        self.playing = false;
        self.tick = 0.;
        self.selected = Selection::Clip;
        self.model_menu = false;
        self.import_menu = false;
        self.status = format!("Imported {} ticks on {tracks} tracks", self.clip.length);
    }

    /// Brings a model read from the models folder into the clip and chooses it.
    pub fn attach(&mut self, file: &str, model: Arc<Model>) {
        // The file's name unless the clip already has one by it.
        let name = (1..)
            .map(|n| {
                if n == 1 {
                    file.to_owned()
                } else {
                    format!("{file}{n}")
                }
            })
            .find(|name| {
                !self
                    .clip
                    .models
                    .iter()
                    .any(|attached| attached.name == *name)
            })
            .expect("a free name");
        self.checkpoint();
        match self
            .edit()
            .attach_model(&name, model, Socket::Root, Some(file.to_owned()))
        {
            Ok(index) => {
                self.select(Target::Model(index));
                self.status = format!("Added {name}: choose what it rides on");
            }
            Err(error) => {
                self.undo.pop();
                self.status = format!("{error:#}");
            }
        }
    }

    /// The clip, about to be changed.
    fn edit(&mut self) -> &mut Clip {
        self.shown = None;
        self.changed = true;
        self.leaving = false;
        &mut self.clip
    }

    /// Remembers the clip as it is, to come back to.
    fn checkpoint(&mut self) {
        self.undo.push(self.clip.clone());
        if self.undo.len() > UNDO_STEPS {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// Forgets the last checkpoint if nothing changed after it.
    fn settle(&mut self) {
        if self.undo.last().is_some_and(|last| *last == self.clip) {
            self.undo.pop();
        }
    }

    fn step_back(&mut self, redo: bool) {
        let (from, to) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        let Some(clip) = from.pop() else {
            return;
        };
        to.push(std::mem::replace(&mut self.clip, clip));
        self.shown = None;
        self.changed = true;
        // A model the step took away cannot stay chosen.
        let models = self.clip.models.len();
        if let Selection::Target(Target::Model(model) | Target::ModelBone(model, _)) = self.selected
            && model >= models
        {
            self.selected = Selection::Clip;
        }
        self.set_tick(self.tick);
    }

    fn set_tick(&mut self, tick: f32) {
        self.tick = tick.round().clamp(0., self.clip.length.max(1.).ceil());
    }

    /// Each frame: the playhead moves on while the clip plays, and comes round at its end.
    pub fn advance(&mut self, seconds: f32) {
        if !self.playing {
            return;
        }
        self.tick += seconds * crate::emote::TICKS_PER_SECOND;
        let length = self.clip.length.max(1.);
        if self.tick >= length {
            let from = if self.clip.looping {
                self.clip.loop_start.min(length - 1.)
            } else {
                0.
            };
            self.tick = from + (self.tick - length) % (length - from).max(1.);
        }
    }

    fn target(&self) -> Option<Target> {
        match self.selected {
            Selection::Target(target) => Some(target),
            Selection::Clip => None,
        }
    }

    fn is_model(&self) -> bool {
        matches!(
            self.selected,
            Selection::Target(Target::Model(_) | Target::ModelBone(..))
        )
    }

    /// The channels the chosen bone has.
    fn channels(&self) -> Vec<Channel> {
        self.target().map_or_else(Vec::new, |target| {
            Channel::ALL
                .into_iter()
                .filter(|channel| channel.fits(target))
                .collect()
        })
    }

    fn field_value(&self, field: Field) -> f32 {
        match (field, self.target()) {
            (Field::Value(channel, axis), Some(target)) => {
                self.clip.value_at(target, channel, self.tick)[axis]
            }
            (Field::ScaleAll, Some(target)) => {
                self.clip.value_at(target, Channel::Scale, self.tick)[0]
            }
            (Field::Length, _) => self.clip.length,
            (Field::LoopStart, _) => self.clip.loop_start,
            (Field::FadeIn, _) => self.clip.fade_in,
            (Field::FadeOut, _) => self.clip.fade_out,
            _ => 0.,
        }
    }

    /// Puts a field's value in the clip: a bone's value keys it at the playhead.
    fn set_field(&mut self, field: Field, value: f32) {
        let (low, high, _, _, step) = field.range(self.is_model());
        let value = ((value / step).round() * step).clamp(low, high);
        // A value is keyed on a whole tick, where the playhead stands once it stops.
        if matches!(field, Field::Value(..) | Field::ScaleAll) {
            self.playing = false;
            self.set_tick(self.tick);
        }
        let tick = self.tick;
        match (field, self.target()) {
            (Field::Value(channel, axis), Some(target)) => {
                let mut values = self.clip.value_at(target, channel, tick);
                values[axis] = value;
                self.edit().set_key(target, channel, tick, values, None);
            }
            (Field::ScaleAll, Some(target)) => {
                self.edit()
                    .set_key(target, Channel::Scale, tick, [value; 3], None);
            }
            (Field::Length, _) => {
                let clip = self.edit();
                clip.length = value;
                clip.loop_start = clip.loop_start.min(value - 1.).max(0.);
                self.set_tick(self.tick);
            }
            (Field::LoopStart, _) => {
                let clip = self.edit();
                clip.loop_start = value.min(clip.length - 1.).max(0.);
            }
            (Field::FadeIn, _) => self.edit().fade_in = value.min(200.),
            (Field::FadeOut, _) => self.edit().fade_out = value.min(200.),
            _ => {}
        }
    }

    /// The ticks at which the chosen bone has a key on any channel, in order.
    fn key_ticks(&self) -> Vec<f32> {
        let Some(target) = self.target() else {
            return Vec::new();
        };
        let mut ticks: Vec<f32> = self
            .clip
            .tracks()
            .iter()
            .filter(|track| track.target == target)
            .flat_map(|track| track.keys().iter().map(|key| key.tick))
            .collect();
        ticks.sort_by(f32::total_cmp);
        ticks.dedup();
        ticks
    }

    fn act(&mut self, act: Act, library: &Library) -> Request {
        match act {
            Act::Save => return Request::Save,
            Act::Close => return self.leave(),
            Act::Undo => self.step_back(false),
            Act::Redo => self.step_back(true),
            Act::Name => {
                if !self.naming {
                    self.checkpoint();
                }
                self.naming = true;
            }
            Act::Select(selection) => {
                self.selected = selection;
                self.model_menu = false;
                self.import_menu = false;
            }
            Act::Play => {
                self.playing = !self.playing;
                if !self.playing {
                    self.set_tick(self.tick);
                }
            }
            Act::Start => {
                self.playing = false;
                self.set_tick(0.);
            }
            Act::End => {
                self.playing = false;
                self.set_tick(self.clip.length);
            }
            Act::PreviousKey | Act::NextKey => {
                self.playing = false;
                let ticks = self.key_ticks();
                let now = self.tick.round();
                let to = if act == Act::NextKey {
                    ticks.iter().copied().find(|tick| *tick > now + 1e-3)
                } else {
                    ticks.iter().copied().rev().find(|tick| *tick < now - 1e-3)
                };
                if let Some(tick) = to {
                    self.set_tick(tick);
                }
            }
            Act::ToggleKey(channel) => {
                if let Some(target) = self.target() {
                    self.playing = false;
                    self.set_tick(self.tick);
                    let tick = self.tick;
                    self.checkpoint();
                    if self.clip.key_at(target, channel, tick).is_some() {
                        self.edit().remove_key(target, channel, tick);
                    } else {
                        let value = self.clip.value_at(target, channel, tick);
                        self.edit().set_key(target, channel, tick, value, None);
                    }
                }
            }
            Act::CycleEase(channel) => {
                if let Some(target) = self.target()
                    && let Some(key) = self.clip.key_at(target, channel, self.tick)
                {
                    let next = Ease::ALL
                        .iter()
                        .position(|ease| *ease == key.ease)
                        .map_or(Ease::Linear, |at| Ease::ALL[(at + 1) % Ease::ALL.len()]);
                    self.checkpoint();
                    self.edit()
                        .set_key(target, channel, key.tick, key.value, Some(next));
                }
            }
            Act::Loop => {
                self.checkpoint();
                let clip = self.edit();
                clip.looping = !clip.looping;
            }
            Act::CancelOnMove => {
                self.checkpoint();
                let clip = self.edit();
                clip.cancel_on_move = !clip.cancel_on_move;
            }
            Act::HeadLook => {
                self.checkpoint();
                let clip = self.edit();
                clip.head_follows_look = !clip.head_follows_look;
            }
            Act::ImportMenu => {
                self.import_menu = !self.import_menu;
                self.model_menu = false;
                self.scroll = 0;
                if self.import_menu && library.imports.is_empty() {
                    self.status =
                        "Put an .fbx or .glb animation in the emotes folder, or drop one here"
                            .into();
                }
            }
            Act::Import(index) => {
                self.import_menu = false;
                if let Some(file) = library.imports.get(index) {
                    return Request::Import(file.clone());
                }
            }
            Act::OpenFolder => {
                return Request::OpenFolder {
                    models: self.model_menu,
                };
            }
            Act::CloseLoop => {
                self.checkpoint();
                self.edit().close_loop(8.);
                self.status = "The last 8 ticks now lead back to the start".into();
            }
            Act::ModelMenu => {
                self.model_menu = !self.model_menu;
                self.import_menu = false;
                self.scroll = 0;
                if self.model_menu && library.models.is_empty() {
                    self.status =
                        "Put a .geo.json and its .png in emotes/models: Folder opens it".into();
                }
            }
            Act::Attach(index) => {
                self.model_menu = false;
                if let Some(file) = library.models.get(index) {
                    return Request::AttachModel(file.clone());
                }
            }
            Act::NextSocket => self.cycle_socket(true),
            Act::RemoveModel => {
                if let Some(Target::Model(model) | Target::ModelBone(model, _)) = self.target() {
                    self.checkpoint();
                    self.edit().detach_model(model);
                    self.selected = Selection::Clip;
                }
            }
            Act::Copy => self.copy_pose(),
            Act::Paste => self.paste_pose(),
            Act::DeleteKeys => self.delete_keys(),
        }
        Request::None
    }

    fn cycle_socket(&mut self, forward: bool) {
        let Some(Target::Model(model) | Target::ModelBone(model, _)) = self.target() else {
            return;
        };
        let Some(socket) = self.clip.models.get(model).map(|attached| attached.socket) else {
            return;
        };
        let at = Socket::ALL
            .iter()
            .position(|known| *known == socket)
            .unwrap_or(0);
        let count = Socket::ALL.len();
        let next = Socket::ALL[(at + if forward { 1 } else { count - 1 }) % count];
        self.checkpoint();
        self.edit().models[model].socket = next;
    }

    fn copy_pose(&mut self) {
        let Some(target) = self.target() else {
            return;
        };
        self.copied = self
            .channels()
            .into_iter()
            .filter(|channel| self.clip.track(target, *channel).is_some())
            .map(|channel| (channel, self.clip.value_at(target, channel, self.tick)))
            .collect();
        self.status = if self.copied.is_empty() {
            "Nothing is keyed on this bone".into()
        } else {
            "Copied the pose".into()
        };
    }

    fn paste_pose(&mut self) {
        let Some(target) = self.target() else {
            return;
        };
        if self.copied.is_empty() {
            return;
        }
        self.playing = false;
        self.set_tick(self.tick);
        let tick = self.tick;
        self.checkpoint();
        for (channel, value) in self.copied.clone() {
            self.edit().set_key(target, channel, tick, value, None);
        }
    }

    /// Takes the chosen bone's keys at the playhead away.
    fn delete_keys(&mut self) {
        let Some(target) = self.target() else {
            return;
        };
        let tick = self.tick.round();
        self.checkpoint();
        for channel in Channel::ALL {
            self.edit().remove_key(target, channel, tick);
        }
        self.settle();
    }

    fn leave(&mut self) -> Request {
        if self.changed && !self.leaving {
            self.leaving = true;
            self.status = "Unsaved changes: close again to drop them, or save".into();
            return Request::None;
        }
        Request::Close
    }

    /// The parts of a `w` by `h` screen: the bones, the values, the timeline and the view of
    /// the player between them.
    fn panels(w: f32, h: f32) -> [[f32; 4]; 4] {
        let middle = h - TOP - TIMELINE;
        [
            [0., TOP, LEFT, middle],
            [w - RIGHT, TOP, RIGHT, middle],
            [0., h - TIMELINE, w, TIMELINE],
            [LEFT, TOP, w - LEFT - RIGHT, middle],
        ]
    }

    /// The rows of the timeline: every key of the clip, then each channel of the chosen bone.
    fn timeline_rows(&self) -> Vec<(&'static str, Option<Channel>)> {
        std::iter::once(("Keys", None))
            .chain(
                self.channels()
                    .into_iter()
                    .map(|channel| (channel_label(channel), Some(channel))),
            )
            .collect()
    }

    /// Where the timeline's rows are: their top, and the left and right ends of time.
    fn timeline_tracks(w: f32, h: f32) -> (f32, f32, f32) {
        (h - TIMELINE + 24., TRACKS, w - 6.)
    }

    fn tick_x(&self, tick: f32, w: f32, h: f32) -> f32 {
        let (_, left, right) = Self::timeline_tracks(w, h);
        left + tick / self.clip.length.max(1.) * (right - left)
    }

    fn x_tick(&self, x: f32, w: f32, h: f32) -> f32 {
        let (_, left, right) = Self::timeline_tracks(w, h);
        ((x - left) / (right - left)).clamp(0., 1.) * self.clip.length.max(1.)
    }

    /// Everything on the screen that is text or takes the mouse, but for the timeline's keys.
    fn widgets(&self, w: f32, h: f32, library: &Library) -> Vec<Widget> {
        let mut out = Vec::new();
        let mut button = |rect: [f32; 4], label: &str, act: Act, lit: bool| {
            out.push(Widget {
                rect,
                label: label.to_owned(),
                kind: Kind::Button {
                    act,
                    lit,
                    row: None,
                },
            });
        };
        // The top bar: the clip's name, then what is done to the whole clip.
        let name = if self.naming {
            format!("{}_", self.clip.name)
        } else if self.clip.name.is_empty() {
            "(name)".to_owned()
        } else {
            self.clip.name.clone()
        };
        button([2., 2., 108., 10.], &name, Act::Name, self.naming);
        button([w - 34., 2., 32., 10.], "Close", Act::Close, self.leaving);
        button([w - 68., 2., 32., 10.], "Save", Act::Save, self.changed);
        button([w - 102., 2., 32., 10.], "Redo", Act::Redo, false);
        button([w - 136., 2., 32., 10.], "Undo", Act::Undo, false);
        // The transport, along the top of the timeline.
        let y = h - TIMELINE + 2.;
        let mut x = 2.;
        for (label, width, act) in [
            ("|<", 14., Act::Start),
            ("<", 10., Act::PreviousKey),
            (if self.playing { "Stop" } else { "Play" }, 28., Act::Play),
            (">", 10., Act::NextKey),
            (">|", 14., Act::End),
        ] {
            button(
                [x, y, width, 10.],
                label,
                act,
                act == Act::Play && self.playing,
            );
            x += width + 2.;
        }
        let mut x = w - 2.;
        for (label, width, act) in [
            ("Del key", 44., Act::DeleteKeys),
            ("Paste", 36., Act::Paste),
            ("Copy", 30., Act::Copy),
        ] {
            x -= width;
            button([x, y, width, 10.], label, act, false);
            x -= 2.;
        }
        out.push(Widget {
            rect: [90., y + 1., 80., 8.],
            label: format!(
                "Tick {} of {}",
                value_text(self.tick.floor()),
                value_text(self.clip.length)
            ),
            kind: Kind::Text([1.; 3]),
        });
        self.list_widgets(&mut out, h, library);
        self.value_widgets(&mut out, w);
        out
    }

    /// The left panel: the clip and its bones to choose from, or the models there are to add.
    fn list_widgets(&self, out: &mut Vec<Widget>, h: f32, library: &Library) {
        let bottom = h - TIMELINE;
        let visible = ((bottom - TOP - 15.) / ROW).floor().max(1.) as usize;
        let mut rows: Vec<(String, Act, bool, bool)> = Vec::new();
        if self.import_menu {
            for (index, file) in library.imports.iter().enumerate() {
                rows.push((file.clone(), Act::Import(index), false, false));
            }
        } else if self.model_menu {
            for (index, file) in library.models.iter().enumerate() {
                rows.push((file.clone(), Act::Attach(index), false, false));
            }
        } else {
            let keyed = |target: Target| {
                self.clip
                    .tracks()
                    .iter()
                    .any(|track| track.target == target)
            };
            rows.push((
                "Clip".into(),
                Act::Select(Selection::Clip),
                self.selected == Selection::Clip,
                false,
            ));
            let mut bone = |label: String, target: Target| {
                rows.push((
                    label,
                    Act::Select(Selection::Target(target)),
                    self.selected == Selection::Target(target),
                    keyed(target),
                ));
            };
            for known in Bone::ALL {
                bone(bone_label(known).to_owned(), Target::Bone(known));
            }
            for (index, attached) in self.clip.models.iter().enumerate() {
                bone(attached.name.clone(), Target::Model(index));
                for (bone_index, model_bone) in attached.model.bones.iter().enumerate() {
                    // A bone that is the player's own moves with the player, not by keys.
                    if model_bone.bound.is_none() {
                        bone(
                            format!(" {}", model_bone.name),
                            Target::ModelBone(index, bone_index),
                        );
                    }
                }
            }
        }
        let scroll = self.scroll.min(rows.len().saturating_sub(visible));
        for (line, (label, act, lit, keyed)) in
            rows.into_iter().skip(scroll).take(visible).enumerate()
        {
            out.push(Widget {
                rect: [1., TOP + 2. + line as f32 * ROW, LEFT - 2., ROW],
                label,
                kind: Kind::Button {
                    act,
                    lit,
                    row: Some(keyed),
                },
            });
        }
        // Under the list: a model to add, or another program's animation to convert.
        let listing = self.model_menu || self.import_menu;
        let half = (LEFT - 6.) / 2.;
        for (x, width, label, act, lit) in [
            (2., half, "Model", Act::ModelMenu, self.model_menu),
            (4. + half, half, "Import", Act::ImportMenu, self.import_menu),
        ] {
            // An open list has its way back in the place of the two.
            if listing && !lit {
                continue;
            }
            out.push(Widget {
                rect: [if listing { 2. } else { x }, bottom - 12., width, 10.],
                label: if listing { "Back".into() } else { label.into() },
                kind: Kind::Button {
                    act,
                    lit,
                    row: None,
                },
            });
        }
        // Beside it, the folder the list's files go in.
        if listing {
            out.push(Widget {
                rect: [4. + half, bottom - 12., half, 10.],
                label: "Folder".into(),
                kind: Kind::Button {
                    act: Act::OpenFolder,
                    lit: false,
                    row: None,
                },
            });
        }
    }

    /// The right panel: the clip's settings, or the chosen bone's values at the playhead.
    fn value_widgets(&self, out: &mut Vec<Widget>, w: f32) {
        let left = w - RIGHT;
        let mut y = TOP + 2.;
        let full = |y: f32| [left + 2., y, RIGHT - 4., ROW];
        let mut push = |rect: [f32; 4], label: String, kind: Kind| {
            out.push(Widget { rect, label, kind });
        };
        let toggle = |act: Act, on: bool| Kind::Button {
            act,
            lit: on,
            row: None,
        };
        let field = |field: Field| Kind::Field {
            field,
            value: self.field_value(field),
        };
        let Some(target) = self.target() else {
            let clip = &self.clip;
            for known in [Field::Length, Field::FadeIn, Field::FadeOut] {
                push(full(y), known.label().into(), field(known));
                y += ROW + 1.;
            }
            y += 2.;
            for (label, act, on) in [
                ("Loops", Act::Loop, clip.looping),
                ("Stop on move", Act::CancelOnMove, clip.cancel_on_move),
                ("Head looks on", Act::HeadLook, clip.head_follows_look),
            ] {
                let label = format!("{label}: {}", if on { "yes" } else { "no" });
                push(full(y), label, toggle(act, on));
                y += ROW + 2.;
                if act == Act::Loop && on {
                    push(
                        full(y),
                        Field::LoopStart.label().into(),
                        field(Field::LoopStart),
                    );
                    y += ROW + 2.;
                }
            }
            // For a motion that does not quite end where it began.
            push(
                full(y),
                "Blend end to start".into(),
                toggle(Act::CloseLoop, false),
            );
            return;
        };
        for channel in self.channels() {
            let key = self.clip.key_at(target, channel, self.tick);
            push(
                [left + 3., y + 1., 40., 8.],
                channel_label(channel).into(),
                Kind::Text(YELLOW),
            );
            push(
                [w - 56., y, 22., ROW],
                "Key".into(),
                toggle(Act::ToggleKey(channel), key.is_some()),
            );
            if let Some(key) = key {
                push(
                    [w - 32., y, 30., ROW],
                    ease_label(key.ease).into(),
                    toggle(Act::CycleEase(channel), false),
                );
            }
            y += ROW;
            if channel == Channel::Scale {
                push(
                    full(y),
                    Field::ScaleAll.label().into(),
                    field(Field::ScaleAll),
                );
                y += ROW;
            }
            for axis in 0..3 {
                let known = Field::Value(channel, axis);
                push(full(y), known.label().into(), field(known));
                y += ROW;
            }
            y += 1.;
        }
        if let Target::Model(model) | Target::ModelBone(model, _) = target
            && let Some(attached) = self.clip.models.get(model)
        {
            y += 1.;
            push(
                full(y),
                format!("Rides: {}", attached.socket.name().replace('_', " ")),
                toggle(Act::NextSocket, false),
            );
            y += ROW + 1.;
            push(
                full(y),
                "Remove model".into(),
                toggle(Act::RemoveModel, false),
            );
        }
    }

    /// The mouse button going down at `mouse` (GUI pixels) on a `w` by `h` screen.
    pub fn press(
        &mut self,
        mouse: [f32; 2],
        right: bool,
        (w, h): (f32, f32),
        library: &Library,
    ) -> Request {
        self.cursor = mouse;
        let hit = self
            .widgets(w, h, library)
            .into_iter()
            .rev()
            .find(|widget| inside(mouse, widget.rect) && !matches!(widget.kind, Kind::Text(_)));
        let [_, _, timeline, view] = Self::panels(w, h);
        if right {
            match hit.map(|widget| widget.kind) {
                // A right click puts a value back to rest.
                Some(Kind::Field { field, .. }) => {
                    let rest = match field {
                        Field::Value(channel, axis) => Some(channel.rest()[axis]),
                        Field::ScaleAll => Some(1.),
                        _ => None,
                    };
                    if let Some(rest) = rest {
                        self.checkpoint();
                        self.set_field(field, rest);
                        self.settle();
                    }
                }
                Some(Kind::Button {
                    act: Act::NextSocket,
                    ..
                }) => self.cycle_socket(false),
                None if inside(mouse, view) => self.drag = Some(Drag::Orbit { last: mouse }),
                _ => {}
            }
            return Request::None;
        }
        if self.naming
            && !matches!(
                hit.as_ref().map(|widget| &widget.kind),
                Some(Kind::Button { act: Act::Name, .. })
            )
        {
            self.naming = false;
            self.settle();
        }
        match hit.map(|widget| widget.kind) {
            Some(Kind::Button { act, .. }) => return self.act(act, library),
            Some(Kind::Field { field, value }) => {
                self.checkpoint();
                self.drag = Some(Drag::Field {
                    field,
                    from: mouse[0],
                    value,
                });
            }
            Some(Kind::Text(_)) => {}
            None if inside(mouse, timeline) && mouse[1] >= h - TIMELINE + 14. => {
                self.press_timeline(mouse, w, h);
            }
            None if inside(mouse, view) => {
                self.drag = Some(Drag::View {
                    from: mouse,
                    last: mouse,
                    turned: false,
                });
            }
            None => {}
        }
        Request::None
    }

    /// A press on the timeline takes hold of the key under it, or else of the playhead.
    fn press_timeline(&mut self, mouse: [f32; 2], w: f32, h: f32) {
        self.playing = false;
        let (top, _, _) = Self::timeline_tracks(w, h);
        let row = ((mouse[1] - top) / 8.).floor();
        let channel = (row >= 0.)
            .then(|| self.timeline_rows().get(row as usize).copied())
            .flatten()
            .and_then(|(_, channel)| channel);
        if let (Some(channel), Some(target)) = (channel, self.target())
            && let Some(key) = self.clip.track(target, channel).and_then(|track| {
                track
                    .keys()
                    .iter()
                    .map(|key| (key.tick, (self.tick_x(key.tick, w, h) - mouse[0]).abs()))
                    .filter(|(_, off)| *off <= 3.5)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
            })
        {
            self.checkpoint();
            self.set_tick(key.0);
            self.drag = Some(Drag::Key {
                channel,
                tick: key.0,
            });
            return;
        }
        self.set_tick(self.x_tick(mouse[0], w, h));
        self.drag = Some(Drag::Scrub);
    }

    /// The mouse moving to `mouse` with or without a button held.
    pub fn moved(&mut self, mouse: [f32; 2], (w, h): (f32, f32), modifiers: Modifiers) {
        self.cursor = mouse;
        match self.drag {
            Some(Drag::Field { field, from, value }) => {
                let (_, _, per_pixel, _, _) = field.range(self.is_model());
                let fine = if modifiers.shift { 0.1 } else { 1. };
                self.set_field(field, value + (mouse[0] - from) * per_pixel * fine);
            }
            Some(Drag::View { from, last, turned }) => {
                let turned =
                    turned || (mouse[0] - from[0]).abs() > 3. || (mouse[1] - from[1]).abs() > 3.;
                if turned {
                    self.turn(mouse[0] - last[0], mouse[1] - last[1]);
                }
                self.drag = Some(Drag::View {
                    from,
                    last: mouse,
                    turned,
                });
            }
            Some(Drag::Orbit { last }) => {
                self.turn(mouse[0] - last[0], mouse[1] - last[1]);
                self.drag = Some(Drag::Orbit { last: mouse });
            }
            Some(Drag::Scrub) => self.set_tick(self.x_tick(mouse[0], w, h)),
            Some(Drag::Key { channel, tick }) => {
                let to = self.x_tick(mouse[0], w, h).round();
                if let Some(target) = self.target()
                    && to != tick
                    && self.edit().move_key(target, channel, tick, to)
                {
                    self.drag = Some(Drag::Key { channel, tick: to });
                    self.set_tick(to);
                }
            }
            None => {}
        }
    }

    /// The camera turned by a drag of this many GUI pixels.
    fn turn(&mut self, dx: f32, dy: f32) {
        self.yaw += dx * 0.012;
        self.pitch = (self.pitch + dy * 0.012).clamp(-1.4, 1.4);
    }

    /// A mouse button coming up.
    pub fn release(&mut self, mouse: [f32; 2]) -> Request {
        self.cursor = mouse;
        match self.drag.take() {
            Some(Drag::View { turned: false, .. }) => Request::Pick(mouse),
            Some(Drag::Field { .. } | Drag::Key { .. }) => {
                self.settle();
                Request::None
            }
            _ => Request::None,
        }
    }

    /// The mouse wheel turned `notches` (up is positive) over `mouse`.
    pub fn wheel(
        &mut self,
        mouse: [f32; 2],
        notches: f32,
        (w, h): (f32, f32),
        library: &Library,
        modifiers: Modifiers,
    ) {
        if notches == 0. || self.drag.is_some() {
            return;
        }
        let [list, _, timeline, view] = Self::panels(w, h);
        let field = self
            .widgets(w, h, library)
            .into_iter()
            .find_map(|widget| match widget.kind {
                Kind::Field { field, value } if inside(mouse, widget.rect) => Some((field, value)),
                _ => None,
            });
        if let Some((field, value)) = field {
            let (_, _, _, notch, _) = field.range(self.is_model());
            let fine = if modifiers.shift { 0.1 } else { 1. };
            self.checkpoint();
            self.set_field(field, value + notches.signum() * notch * fine);
            self.settle();
        } else if inside(mouse, list) {
            self.scroll = if notches > 0. {
                self.scroll.saturating_sub(1)
            } else {
                self.scroll + 1
            };
        } else if inside(mouse, timeline) {
            self.playing = false;
            self.set_tick(self.tick - notches.signum());
        } else if inside(mouse, view) {
            self.distance = (self.distance * (1. - notches.signum() * 0.12)).clamp(1.2, 9.);
        }
    }

    /// A key pressed, with the text it types.
    pub fn key(&mut self, key: KeyCode, text: Option<&str>, modifiers: Modifiers) -> Request {
        if self.naming {
            match key {
                KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Escape | KeyCode::Tab => {
                    self.naming = false;
                    self.settle();
                }
                KeyCode::Backspace => {
                    self.edit().name.pop();
                }
                _ => {
                    for c in text.unwrap_or_default().chars() {
                        if crate::hud::font_glyph(c).is_some()
                            && c != '§'
                            && self.clip.name.chars().count() < 24
                        {
                            self.edit().name.push(c);
                        }
                    }
                }
            }
            return Request::None;
        }
        let step = if modifiers.shift { 5. } else { 1. };
        match key {
            KeyCode::KeyS if modifiers.control => return Request::Save,
            KeyCode::KeyZ if modifiers.control => self.step_back(modifiers.shift),
            KeyCode::KeyY if modifiers.control => self.step_back(true),
            KeyCode::KeyC if modifiers.control => self.copy_pose(),
            KeyCode::KeyV if modifiers.control => self.paste_pose(),
            KeyCode::Escape => return self.leave(),
            KeyCode::Space => {
                self.playing = !self.playing;
                if !self.playing {
                    self.set_tick(self.tick);
                }
            }
            KeyCode::ArrowLeft | KeyCode::ArrowRight => {
                self.playing = false;
                let way = if key == KeyCode::ArrowLeft { -1. } else { 1. };
                self.set_tick(self.tick.round() + way * step);
            }
            KeyCode::Home => {
                self.playing = false;
                self.set_tick(0.);
            }
            KeyCode::End => {
                self.playing = false;
                self.set_tick(self.clip.length);
            }
            KeyCode::Delete | KeyCode::Backspace => self.delete_keys(),
            _ => {}
        }
        Request::None
    }

    /// Draws the editor over the world. `marker` is where the chosen bone is on the screen.
    pub fn build(
        &self,
        b: &mut Builder<'_>,
        (w, h): (f32, f32),
        library: &Library,
        marker: Option<[f32; 2]>,
    ) {
        let [list, values, timeline, view] = Self::panels(w, h);
        for panel in [[0., 0., w, TOP], list, values, timeline] {
            b.alpha(panel, [0.; 3], 0.62);
        }
        // The chosen bone, marked on the player.
        if let Some([x, y]) = marker.filter(|at| inside(*at, view)) {
            b.alpha([x - 3., y - 3., 6., 6.], [0.; 3], 0.5);
            b.solid([x - 2., y - 2., 4., 4.], YELLOW);
        }
        for widget in self.widgets(w, h, library) {
            let [x, y, width, height] = widget.rect;
            let hot = inside(self.cursor, widget.rect) && self.drag.is_none();
            match widget.kind {
                Kind::Text(color) => b.text(&widget.label, x, y, color),
                Kind::Button { lit, row, .. } => {
                    let text = fit(&widget.label, b, width - 4.);
                    match row {
                        Some(keyed) => {
                            if lit {
                                b.alpha(widget.rect, [1.; 3], 0.28);
                            } else if hot {
                                b.alpha(widget.rect, [1.; 3], 0.12);
                            }
                            if keyed {
                                b.solid([x + 2., y + 3., 2., 2.], YELLOW);
                            }
                            let color = if lit { YELLOW } else { [1.; 3] };
                            b.text(&text, x + 6., y + 1., color);
                        }
                        None => {
                            let shade = if hot { 0.5 } else { 0.3 };
                            b.alpha(widget.rect, [shade; 3], 0.85);
                            let color = if lit { YELLOW } else { [1.; 3] };
                            b.center(&text, x + width / 2., y + (height - 8.) / 2., color);
                        }
                    }
                }
                Kind::Field { field, value } => {
                    let held =
                        matches!(self.drag, Some(Drag::Field { field: held, .. }) if held == field);
                    b.text(&widget.label, x + 1., y + 1., GREY);
                    let slot = [x + 50., y, width - 50., height - 1.];
                    b.alpha(slot, [if hot || held { 0.45 } else { 0.22 }; 3], 0.85);
                    // How far along its range the value is, as a mark on the slot's floor.
                    let (low, high, ..) = field.range(self.is_model());
                    let share = ((value - low) / (high - low)).clamp(0., 1.);
                    b.alpha(
                        [slot[0] + share * (slot[2] - 3.), y + height - 2., 3., 1.],
                        YELLOW,
                        0.9,
                    );
                    let color = if held { YELLOW } else { [1.; 3] };
                    b.center(&value_text(value), slot[0] + slot[2] / 2., y + 0.5, color);
                }
            }
        }
        self.draw_timeline(b, w, h);
        if !self.status.is_empty() {
            let room = (w - 136. - 116.).max(0.);
            b.text(&fit(&self.status, b, room), 114., 3., YELLOW);
        }
        // What the view itself takes, where it does not get in the way.
        let hint = "Click picks a limb, drag turns the view";
        if b.width(hint) + 8. <= view[2] {
            b.center(hint, view[0] + view[2] / 2., view[1] + view[3] - 10., GREY);
        }
    }

    fn draw_timeline(&self, b: &mut Builder<'_>, w: f32, h: f32) {
        let (top, left, right) = Self::timeline_tracks(w, h);
        let rows = self.timeline_rows();
        let length = self.clip.length.max(1.);
        // The ruler: a mark every tick where there is room, a longer one and a number at tens.
        let per_tick = (right - left) / length;
        let step = [1., 2., 5., 10., 20., 50., 100., 200.]
            .into_iter()
            .find(|step| step * per_tick >= 4.)
            .unwrap_or(500.);
        let label_every = [5., 10., 20., 50., 100., 200., 500., 1000.]
            .into_iter()
            .find(|every| every * per_tick >= 22.)
            .unwrap_or(2000.);
        let mut tick = 0.;
        while tick <= length {
            let x = self.tick_x(tick, w, h).floor();
            let labelled = tick % label_every == 0.;
            b.alpha(
                [
                    x,
                    top - if labelled { 4. } else { 2. },
                    1.,
                    if labelled { 4. } else { 2. },
                ],
                [1.; 3],
                0.5,
            );
            if labelled && x + 14. < w {
                b.text(&value_text(tick), x + 2., top - 9., GREY);
            }
            tick += step;
        }
        if self.clip.looping {
            // The part that comes round again.
            let from = self.tick_x(self.clip.loop_start, w, h);
            b.alpha([from, top - 1., right - from, 1.], YELLOW, 0.7);
        }
        for (index, (label, channel)) in rows.iter().enumerate() {
            let y = top + index as f32 * 8.;
            b.alpha(
                [left, y, right - left, 7.],
                [1.; 3],
                if index % 2 == 0 { 0.07 } else { 0.12 },
            );
            b.text(label, 2., y, GREY);
            let ticks: Vec<f32> = match (channel, self.target()) {
                (Some(channel), Some(target)) => self
                    .clip
                    .track(target, *channel)
                    .map(|track| track.keys().iter().map(|key| key.tick).collect())
                    .unwrap_or_default(),
                // The first row: every key of every bone, small.
                _ => {
                    let mut all: Vec<f32> = self
                        .clip
                        .tracks()
                        .iter()
                        .flat_map(|track| track.keys().iter().map(|key| key.tick))
                        .collect();
                    all.sort_by(f32::total_cmp);
                    all.dedup();
                    all
                }
            };
            for tick in ticks {
                let x = self.tick_x(tick, w, h);
                if channel.is_none() {
                    b.alpha([x - 0.5, y + 2., 1., 3.], [1.; 3], 0.8);
                    continue;
                }
                let here = (tick - self.tick).abs() < 0.5;
                let (color, reach) = if here { (YELLOW, 3.5) } else { ([1.; 3], 3.) };
                let middle = y + 3.5;
                // A diamond: left, bottom, right, top.
                b.alpha_corners(
                    [
                        [x - reach, middle],
                        [x, middle + reach],
                        [x + reach, middle],
                        [x, middle - reach],
                    ],
                    color,
                    1.,
                );
            }
        }
        let x = self.tick_x(self.tick, w, h);
        b.solid(
            [x - 0.5, top - 10., 1., rows.len() as f32 * 8. + 10.],
            [1., 0.33, 0.33],
        );
    }
}

#[cfg(test)]
mod tests;
