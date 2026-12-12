//! The Pets screen, under Options > Oxide Settings: every kind of pet in a grid to pick from,
//! each drawn as its own model, and under the grid the chosen kind's coats, furs or plumages
//! where it has them; beside them the chosen one, turning under its name as it will show in
//! the world; and under those its name to type, the sixteen colors a name can have to click,
//! and its age.
//!
//! `Layout` is where everything is, for drawing and for the pointer alike. `Showcase` keeps an
//! entity of every pet, grown and young, standing still: they tick as the world's do, so the
//! dragons beat their wings and the ghast's tentacles sway.

use crate::{
    entities::{Entities, Kind, Update},
    hud::Builder,
    mesh::Mesh,
    pet::Pet,
    terrain::Terrain,
};
use glam::{DVec3, Quat};
use std::sync::Mutex;
use web_time::Instant;

pub mod dogs;
mod order;

/// Kinds of pet in a row of the grid: the seventeen and none take three rows of six.
pub const COLUMNS: usize = 6;
/// A kind's square in the grid, and the space between two.
const TILE: f32 = 28.;
const GAP: f32 = 2.;
/// A variant's square in the row under the grid, where a rabbit's eight furs fit.
const VARIANT: f32 = 20.;
/// How far under the grid the variants' row is.
const UNDER: f32 = 4.;
/// How wide the grid is, and how far from it the chosen pet's picture is.
const GRID: f32 = COLUMNS as f32 * TILE + (COLUMNS as f32 - 1.) * GAP;
const BESIDE: f32 = 8.;
/// How wide the screen's two columns are together, as the settings' are.
const WIDTH: f32 = 310.;
/// A color's square under the name.
const SWATCH: f32 = 11.;
/// GUI pixels to a block in the chosen pet's picture: one size for all, so that a young one is
/// seen to be smaller and a cow larger than a cat.
const PREVIEW_SIZE: f32 = 56.;
/// How fast the chosen pet turns, in radians a second.
const TURN: f32 = 0.7;

/// The colors `&` and a digit give a name, as FontRenderer has them, with their names.
pub const COLORS: [(char, [u8; 3], &str); 16] = [
    ('0', [0, 0, 0], "Black"),
    ('1', [0, 0, 170], "Dark Blue"),
    ('2', [0, 170, 0], "Dark Green"),
    ('3', [0, 170, 170], "Dark Aqua"),
    ('4', [170, 0, 0], "Dark Red"),
    ('5', [170, 0, 170], "Purple"),
    ('6', [255, 170, 0], "Gold"),
    ('7', [170, 170, 170], "Gray"),
    ('8', [85, 85, 85], "Dark Gray"),
    ('9', [85, 85, 255], "Blue"),
    ('a', [85, 255, 85], "Green"),
    ('b', [85, 255, 255], "Aqua"),
    ('c', [255, 85, 85], "Red"),
    ('d', [255, 85, 255], "Light Purple"),
    ('e', [255, 255, 85], "Yellow"),
    ('f', [255, 255, 255], "White"),
];

fn inside(p: [f32; 2], [x, y, w, h]: [f32; 4]) -> bool {
    p[0] >= x && p[0] < x + w && p[1] >= y && p[1] < y + h
}

/// Where the screen's parts are, in GUI pixels, on a screen `w` by `h`.
#[derive(Clone, Copy, Debug)]
pub struct Layout {
    left: f32,
    top: f32,
    /// The grid's height.
    grid: f32,
}

impl Layout {
    pub fn new(w: f32, h: f32) -> Self {
        let rows = Pet::kinds().len().div_ceil(COLUMNS) as f32;
        let grid = rows * TILE + (rows - 1.) * GAP;
        // The title, the grid and the variants under it, the name and its colors, and Done.
        let height = 14. + grid + UNDER + VARIANT + 80.;
        Self {
            left: (w / 2.).floor() - WIDTH / 2.,
            top: ((h - height) / 2.).floor().max(2.),
            grid,
        }
    }

    /// The middle of the screen's width, and the title's line.
    pub fn title(&self) -> [f32; 2] {
        [self.left + WIDTH / 2., self.top]
    }

    /// The square of the `index`th of the chosen kind's variants, in the row under the grid.
    pub fn variant(&self, index: usize) -> [f32; 4] {
        [
            self.left + index as f32 * (VARIANT + GAP),
            self.top + 14. + self.grid + UNDER,
            VARIANT,
            VARIANT,
        ]
    }

    /// The square of the `index`th kind.
    pub fn tile(&self, index: usize) -> [f32; 4] {
        let (column, row) = ((index % COLUMNS) as f32, (index / COLUMNS) as f32);
        [
            self.left + column * (TILE + GAP),
            self.top + 14. + row * (TILE + GAP),
            TILE,
            TILE,
        ]
    }

    /// The chosen pet's picture, beside the grid and as tall as it and the variants' row.
    pub fn preview(&self) -> [f32; 4] {
        [
            self.left + GRID + BESIDE,
            self.top + 14.,
            WIDTH - GRID - BESIDE,
            self.grid + UNDER + VARIANT,
        ]
    }

    /// The line the name's caption is on.
    fn caption(&self) -> f32 {
        self.top + 14. + self.grid + UNDER + VARIANT + 5.
    }

    /// The name's text field, 200 by 20 as every field is.
    pub fn field(&self) -> [f32; 2] {
        [self.left + 1., self.caption() + 12.]
    }

    /// The Pet Age button, beside the name.
    pub fn age(&self) -> [f32; 4] {
        [self.left + 206., self.field()[1], 104., 20.]
    }

    /// The square of the `index`th color, under the name.
    pub fn swatch(&self, index: usize) -> [f32; 4] {
        [
            self.left + index as f32 * (SWATCH + 1.),
            self.field()[1] + 25.,
            SWATCH,
            SWATCH,
        ]
    }

    pub fn done(&self) -> [f32; 4] {
        [
            self.left + WIDTH / 2. - 100.,
            self.field()[1] + 43.,
            200.,
            20.,
        ]
    }

    /// The pet a click at `p` picks, with `chosen` the one there is now: a kind's square
    /// picks that kind, keeping the variant of it there already is, and a square of the row
    /// under the grid picks that variant of the chosen kind.
    pub fn pet_at(&self, p: [f32; 2], chosen: Pet) -> Option<Pet> {
        let kinds = Pet::kinds();
        if let Some(index) = (0..kinds.len()).find(|&index| inside(p, self.tile(index))) {
            let kind = kinds[index];
            return Some(if kind.same_kind(chosen) { chosen } else { kind });
        }
        let variants = Self::variants(chosen);
        (0..variants.len())
            .find(|&index| inside(p, self.variant(index)))
            .map(|index| variants[index])
    }

    /// The variants the row under the grid shows for the chosen pet: none for a kind that has
    /// only itself.
    ///
    /// Nor for a dog: the dogs come by the hundred, and have a screen of their own to be
    /// chosen on (`dogs`), which their square opens.
    pub fn variants(chosen: Pet) -> Vec<Pet> {
        let variants = chosen.variants();
        if variants.len() > 1 && !matches!(chosen, Pet::Dog(_)) {
            variants
        } else {
            Vec::new()
        }
    }

    /// Whether the pointer is on a kind's square, rather than on a variant's or on nothing.
    pub fn on_kind(&self, p: [f32; 2]) -> bool {
        (0..Pet::kinds().len()).any(|index| inside(p, self.tile(index)))
    }

    /// The color whose square the pointer is in: the digit that follows its `&`.
    pub fn color_at(&self, p: [f32; 2]) -> Option<char> {
        (0..COLORS.len())
            .find(|&index| inside(p, self.swatch(index)))
            .map(|index| COLORS[index].0)
    }
}

/// An entity of every pet, grown and young, for the screen to draw.
#[derive(Default)]
pub struct Showcase {
    state: Mutex<Option<State>>,
}

struct State {
    entities: Entities,
    terrain: Terrain,
    opened: Instant,
    /// How many choices the entities were made for: the dogs come with their pack, which
    /// may be brought in while the screen is open.
    choices: usize,
}

impl State {
    fn new(now: Instant) -> Self {
        let mut entities = Entities::default();
        let choices = Pet::choices();
        for (index, pet) in choices.iter().enumerate() {
            for young in [false, true] {
                let Some((mob, metadata)) = pet.standing(young) else {
                    continue;
                };
                let id = id(index, young);
                // Apart from one another, so that none is taken to stand in another.
                let spawn = Update::Spawn {
                    id,
                    kind: Kind::Mob(mob),
                    position: DVec3::new(f64::from(id) * 8., 0., 0.),
                    yaw: 0.,
                    pitch: 0.,
                    metadata,
                };
                entities.apply(spawn, now).expect("a pet is one entity");
            }
        }
        Self {
            entities,
            terrain: Terrain::empty(),
            opened: now,
            choices: choices.len(),
        }
    }
}

/// The entity of the `index`th choice.
fn id(index: usize, young: bool) -> i32 {
    index as i32 * 2 + i32::from(young)
}

impl Showcase {
    /// The pets' ticks that are due by `now`, and then what `draw` makes of them. Its second
    /// argument is how long the screen has been open, in seconds.
    fn with<R>(&self, now: Instant, draw: impl FnOnce(&Entities, f32) -> R) -> R {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let choices = Pet::choices();
        if state
            .as_ref()
            .is_some_and(|state| state.choices != choices.len())
        {
            *state = None;
        }
        let state = state.get_or_insert_with(|| State::new(now));
        state.entities.advance(now, &state.terrain);
        // The screen's world is empty, so nothing in it has ground under it. A pet that walks
        // stands all the same, as it does beside its owner: a chicken's wings stay folded.
        for (index, pet) in choices.iter().enumerate() {
            if pet.flies() {
                continue;
            }
            for young in [false, true] {
                if let Some(entity) = state.entities.tracked.get_mut(&id(index, young)) {
                    entity.airborne = false;
                }
            }
        }
        let open = now.saturating_duration_since(state.opened).as_secs_f32();
        draw(&state.entities, open)
    }

    /// Forgets the entities, so that the screen opens on them anew.
    pub fn reset(&self) {
        *self.state.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// A pet's model as a menu can draw it, in blocks about its feet: `view` turns it, and it
/// faces the viewer when `view` is nothing. A menu has no depth to test against, so its faces
/// are drawn in the order that puts the nearest last wherever two overlap (`order`). The ones
/// turned away are drawn too, as RenderLiving draws them: they are behind the ones that face
/// the viewer, and seen through any of those that are clear, as a chicken's feet are seen
/// through the top of the box its leg is. `None` for no pet, and for one whose texture has
/// no layer to be drawn from this frame.
fn model(entities: &Entities, pet: Pet, young: bool, view: Quat, now: Instant) -> Option<Mesh> {
    let index = Pet::choices().iter().position(|choice| *choice == pet)?;
    let entity = entities.tracked.get(&id(index, young))?;
    let mesh = crate::entity_mesh::showcase(entity, now, view);
    if mesh.indices.is_empty() {
        return None;
    }
    // Most pets stand still, and are the same from one frame to the next: the order found
    // for one is kept while its mesh is what it was.
    let mut hasher = std::hash::DefaultHasher::new();
    std::hash::Hasher::write(&mut hasher, bytemuck::cast_slice(&mesh.vertices));
    std::hash::Hasher::write(&mut hasher, bytemuck::cast_slice(&mesh.indices));
    let hash = std::hash::Hasher::finish(&hasher);
    let key = id(index, young);
    let mut ordered = ORDERED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, kept)) = ordered.get(&key).filter(|(was, _)| *was == hash) {
        return Some(kept.clone());
    }
    let mesh = order::paint_order(mesh);
    ordered.insert(key, (hash, mesh.clone()));
    Some(mesh)
}

/// The models last put in order, by their entity, with what their meshes hashed to.
static ORDERED: Mutex<std::collections::BTreeMap<i32, (u64, Mesh)>> =
    Mutex::new(std::collections::BTreeMap::new());

/// The corners of what is drawn of a model, across and up, in blocks.
fn extent(mesh: &Mesh) -> ([f32; 2], [f32; 2]) {
    let mut least = [f32::MAX; 2];
    let mut most = [f32::MIN; 2];
    for &index in &mesh.indices {
        let p = mesh.vertices[index as usize].position;
        for axis in 0..2 {
            least[axis] = least[axis].min(p[axis]);
            most[axis] = most[axis].max(p[axis]);
        }
    }
    (least, most)
}

/// Adds a model to the screen: its feet at `feet`, in GUI pixels, `size` of them to a block.
fn add(b: &mut Builder<'_>, mut mesh: Mesh, feet: [f32; 2], size: f32) {
    for vertex in &mut mesh.vertices {
        let [x, y, _] = vertex.position;
        vertex.position = [
            (feet[0] + x * size) * b.scale,
            (feet[1] - y * size) * b.scale,
            0.,
        ];
    }
    b.mesh.append(mesh);
}

/// Adds a model as large as fits in `rect`, in the middle of it.
fn fit(b: &mut Builder<'_>, mesh: Mesh, [x, y, w, h]: [f32; 4]) {
    let (least, most) = extent(&mesh);
    let (across, up) = (most[0] - least[0], most[1] - least[1]);
    if across <= 0. || up <= 0. {
        return;
    }
    let size = (w / across).min(h / up);
    let feet = [
        x + w / 2. - (least[0] + most[0]) / 2. * size,
        y + h / 2. + (least[1] + most[1]) / 2. * size,
    ];
    add(b, mesh, feet, size);
}

/// A rectangle's edge, a pixel wide, inside it.
fn edge(b: &mut Builder<'_>, [x, y, w, h]: [f32; 4], color: [f32; 3]) {
    b.solid([x, y, w, 1.], color);
    b.solid([x, y + h - 1., w, 1.], color);
    b.solid([x, y + 1., 1., h - 2.], color);
    b.solid([x + w - 1., y + 1., 1., h - 2.], color);
}

/// What the screen draws under its buttons and its text field: the title, the grid, the
/// chosen pet and the colors. `name` is the name as it will be drawn, its color codes read.
pub fn draw(
    b: &mut Builder<'_>,
    layout: &Layout,
    showcase: &Showcase,
    (pet, young): (Pet, bool),
    name: &str,
    mouse: [f32; 2],
) {
    let now = Instant::now();
    let [middle, top] = layout.title();
    b.center("Pets", middle, top, [1.; 3]);
    // Every pet is seen from the same side: turned a little away, and from a little above.
    let side = Quat::from_rotation_x(14_f32.to_radians()) * Quat::from_rotation_y(-0.65);
    showcase.with(now, |entities, open| {
        // A square with a pet in it: the chosen one's is edged in white, and the pointer's
        // in grey.
        let square = |b: &mut Builder<'_>, rect: [f32; 4], shown: Pet, chosen: bool| {
            b.alpha(rect, [0.; 3], if chosen { 0.7 } else { 0.45 });
            let [x, y, w, h] = rect;
            let inset = if w > VARIANT { 3. } else { 2. };
            match model(entities, shown, false, side, now) {
                Some(mesh) => fit(
                    b,
                    mesh,
                    [x + inset, y + inset, w - inset * 2., h - inset * 2.],
                ),
                None if shown == Pet::None => {
                    b.center("OFF", x + w / 2., y + h / 2. - 4., [0.63; 3]);
                }
                // Its texture waits for a layer: its name's first letter holds its place.
                None => b.center(&shown.label()[..1], x + w / 2., y + h / 2. - 4., [0.5; 3]),
            }
            let color = if chosen {
                [1.; 3]
            } else if inside(mouse, rect) {
                [0.75; 3]
            } else {
                [0.25; 3]
            };
            edge(b, rect, color);
        };
        // The kinds: a kind with variants shows the chosen one of them, or its first.
        for (index, kind) in Pet::kinds().into_iter().enumerate() {
            let chosen = kind.same_kind(pet);
            let shown = if chosen { pet } else { kind };
            square(b, layout.tile(index), shown, chosen);
        }
        // The chosen kind's variants, where it has them.
        for (index, variant) in Layout::variants(pet).into_iter().enumerate() {
            square(b, layout.variant(index), variant, variant == pet);
        }
        // The chosen pet, turning, under its name.
        let rect = layout.preview();
        let [x, y, w, h] = rect;
        b.alpha(rect, [0.; 3], 0.45);
        edge(b, rect, [0.25; 3]);
        let feet = [x + w / 2., y + h - 26.];
        if pet == Pet::None {
            b.center("No pet", x + w / 2., y + h / 2. - 4., [0.63; 3]);
        } else {
            let turn = Quat::from_rotation_x(12_f32.to_radians())
                * Quat::from_rotation_y(-0.65 + open * TURN);
            if let Some(mesh) = model(entities, pet, young, turn, now) {
                add(b, mesh, feet, PREVIEW_SIZE);
            }
            // Its name under it, and that it is young: before the name where the two fit the
            // picture, on a line over it where they do not.
            let label = format!("Young {}", pet.label());
            let middle = x + w / 2.;
            if !young {
                b.center(pet.label(), middle, y + h - 12., [0.88; 3]);
            } else if b.width(&label) <= w - 6. {
                b.center(&label, middle, y + h - 12., [0.88; 3]);
            } else {
                b.center("Young", middle, y + h - 22., [0.88; 3]);
                b.center(pet.label(), middle, y + h - 12., [0.88; 3]);
            }
        }
        if !name.is_empty() && pet != Pet::None {
            // Over its back, as far as it is in the world; never off the top of the picture.
            let lift = (pet.name_height(young) - 0.3) * PREVIEW_SIZE;
            let line = (feet[1] - lift - 9.).max(y + 4.);
            let width = b.width(name);
            b.alpha(
                [x + w / 2. - width / 2. - 2., line - 1., width + 3., 10.],
                [0.; 3],
                0.25,
            );
            b.center(name, x + w / 2., line, [1.; 3]);
        }
    });
    let [x, y] = layout.field();
    b.text("Name", x, y - 12., [0.63; 3]);
    let [x, y, ..] = layout.age();
    b.text("Click a color", x, y + 26., [0.5; 3]);
    for (index, (code, color, _)) in COLORS.iter().enumerate() {
        let rect = layout.swatch(index);
        let [x, y, w, h] = rect;
        let lit = layout.color_at(mouse) == Some(*code);
        b.solid(rect, if lit { [1.; 3] } else { [0.; 3] });
        b.solid(
            [x + 1., y + 1., w - 2., h - 2.],
            color.map(|c| f32::from(c) / 255.),
        );
    }
}

/// The note beside the pointer, over everything else: the kind of pet, the variant or the
/// color it is on. `chosen` is the pet there is now.
pub fn draw_note(
    b: &mut Builder<'_>,
    layout: &Layout,
    chosen: Pet,
    mouse: [f32; 2],
    size: [f32; 2],
) {
    let line = if let Some(pet) = layout.pet_at(mouse, chosen) {
        // A kind's square names the kind; a variant's names the variant. The dogs' square
        // opens their own screen.
        if layout.on_kind(mouse) && matches!(pet, Pet::Dog(_)) {
            "Dog: click to choose a breed".to_owned()
        } else if layout.on_kind(mouse) {
            pet.kind_label().to_owned()
        } else {
            pet.label().to_owned()
        }
    } else if let Some(code) = layout.color_at(mouse) {
        let name = COLORS
            .iter()
            .find(|color| color.0 == code)
            .map_or("", |c| c.2);
        format!("{name} (&{code})")
    } else {
        return;
    };
    crate::tooltip::draw(b, &[line], mouse.map(|v| v as i32), size.map(|v| v as i32));
}

#[cfg(test)]
mod tests;
