//! `oxide.render.shape` and `oxide.render.place*`: what a mod puts down in the world once and
//! the game goes on drawing, gliding and lighting without calling the mod again.

use std::{cell::RefCell, rc::Rc, sync::Arc};

use mlua::{AnyUserData, Lua, Table, UserData, UserDataFields, UserDataMethods, Value};

use super::{
    Context,
    render::{Options, numbers, picture},
};
use crate::modding::{
    mod_events::{HostView, ModState},
    mod_placed::{Light, MAX_PLACED, MAX_QUADS, MAX_SHAPE_QUADS, Name, Part, Placed, Quad},
    mod_placed::{Shape, TRACK, What},
};

/// The furthest a place may be from the world's middle, and a shape reach from its own.
const WORLD: f64 = 32_000_000.;
const SHAPE_REACH: f64 = 256.;
/// The longest a glide may take, in seconds.
const LONGEST: f64 = 3_600.;

fn fail<T>(message: impl Into<String>) -> mlua::Result<T> {
    Err(mlua::Error::runtime(message.into()))
}

struct ShapeHandle(Arc<Shape>);

impl UserData for ShapeHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("quads", |_, this| Ok(this.0.vertices.len() / 4));
    }
}

fn shape_of(data: &AnyUserData) -> mlua::Result<Arc<Shape>> {
    match data.borrow::<ShapeHandle>() {
        Ok(handle) => Ok(handle.0.clone()),
        Err(_) => fail("a shape is what oxide.render.shape returned"),
    }
}

fn quads(lua: &Lua, listed: &Table, room: usize) -> mlua::Result<Vec<Quad>> {
    let mut quads = Vec::new();
    for quad in listed.sequence_values::<Table>() {
        if quads.len() >= room {
            return fail(format!("a shape has at most {MAX_SHAPE_QUADS} quads"));
        }
        let Some(numbers) = numbers::<20>(lua, &quad?) else {
            return fail("a quad is 20 numbers: x, y, z, u, v for each of four corners");
        };
        if numbers
            .iter()
            .any(|n| !n.is_finite() || n.abs() > SHAPE_REACH)
        {
            return fail("a shape's corners are within 256 blocks of its middle");
        }
        quads.push(std::array::from_fn(|corner| {
            let [x, y, z, u, v] = std::array::from_fn(|at| numbers[corner * 5 + at] as f32);
            ([x, y, z], [u, v])
        }));
    }
    Ok(quads)
}

fn quads_like(lua: &Lua, listed: &Table, count: usize) -> mlua::Result<Vec<Quad>> {
    if listed.raw_len() != count {
        return fail("a part has as many goals as quads");
    }
    let goals = quads(lua, listed, count)?;
    if goals.len() != count {
        return fail("a part has as many goals as quads");
    }
    Ok(goals)
}

/// A shape's part: `{ image, quads, track, shown }`.
fn part(lua: &Lua, table: &Table, room: usize) -> mlua::Result<Part> {
    let image = match table.get::<Value>("image")? {
        Value::Nil => None,
        Value::UserData(data) => Some(picture(&data)?),
        _ => return fail("a part's image is one of the mod's, or nil for a plain colour"),
    };
    let quads = match table.get::<Value>("quads")? {
        Value::Table(listed) => quads(lua, &listed, room)?,
        _ => return fail("a part's quads are a list, each 20 numbers as w:quad takes them"),
    };
    let goals = match table.get::<Option<Table>>("goals")? {
        Some(listed) => quads_like(lua, &listed, quads.len())?,
        None => Vec::new(),
    };
    let shown = match table.get::<Option<Table>>("shown")? {
        None => [f32::MIN, f32::MAX],
        Some(range) => match numbers::<2>(lua, &range) {
            Some([from, to]) if from.is_finite() && to.is_finite() => [from as f32, to as f32],
            _ => return fail("shown is { from, to }: the phases a part shows at"),
        },
    };
    let mut track: Vec<[f32; 4]> = Vec::new();
    if let Some(keys) = table.get::<Option<Table>>("track")? {
        for key in keys.sequence_values::<Table>() {
            let Some(key) = numbers::<4>(lua, &key?)
                .filter(|key| key.iter().all(|n| n.is_finite() && n.abs() <= SHAPE_REACH))
                .map(|key| key.map(|n| n as f32))
            else {
                return fail("each step of a track is { phase, x, y, z }");
            };
            if track.len() >= TRACK || track.last().is_some_and(|last| last[0] > key[0]) {
                return fail(format!(
                    "a track has at most {TRACK} steps, in the order of their phases"
                ));
            }
            track.push(key);
        }
    }
    if !goals.is_empty() && !track.is_empty() {
        return fail("a part has goals or a track, not both");
    }
    Ok(Part {
        image,
        quads,
        goals,
        shown,
        track,
    })
}

fn light(value: Value, lua: &Lua) -> mlua::Result<Option<Light>> {
    Ok(Some(match value {
        Value::Nil => return Ok(None),
        Value::Number(_) | Value::Integer(_) => {
            let light = <f32 as mlua::FromLua>::from_lua(value, lua)?;
            if !light.is_finite() {
                return fail("light is a number from 0 to 1");
            }
            Light::Fixed(light.clamp(0., 1.))
        }
        Value::String(word) if *word.as_bytes() == *b"world" => Light::World(None),
        Value::Table(at) => match numbers::<3>(lua, &at) {
            Some(at) if at.iter().all(|n| n.is_finite() && n.abs() <= WORLD) => {
                Light::World(Some(at.map(|n| n.floor() as i32)))
            }
            _ => return fail("a block to be lit as is { x, y, z }"),
        },
        _ => return fail("light is a number from 0 to 1, \"world\", or a block's { x, y, z }"),
    }))
}

fn colored(placed: &mut Placed, rgb: Option<u32>, alpha: Option<f32>) {
    if let Some(rgb) = rgb {
        placed.rgb = rgb & 0xFFFFFF;
    }
    if let Some(alpha) = alpha.filter(|alpha| alpha.is_finite()) {
        placed.alpha = alpha.clamp(0., 1.);
    }
}

fn dress(placed: &mut Placed, lua: &Lua, look: Option<Table>) -> mlua::Result<()> {
    let options = Options::new(lua, look)?;
    colored(placed, options.get("color")?, options.get("alpha")?);
    placed.through = options.get::<bool>("through")?.unwrap_or(false);
    if let Some(value) = options.get::<Value>("light")?
        && let Some(light) = light(value, lua)?
    {
        placed.light = light;
    }
    placed.width = options.number("width", 0.03)?.clamp(0.001, 16.);
    placed.edges = options.get::<bool>("edges")?.unwrap_or(false);
    placed.size = options.number("scale", 0.25)?.clamp(0., 16.);
    placed.shown = options.get::<bool>("shown")?.unwrap_or(true);
    let phase = options.number("phase", 0.)?;
    placed.phase = [phase; 2];
    if let Some(facing) = options.get::<f64>("facing")? {
        placed.facing = side(facing)?;
    }
    placed.reach = options
        .get::<f64>("reach")?
        .filter(|reach| reach.is_finite());
    Ok(())
}

fn side(facing: f64) -> mlua::Result<u8> {
    if (0. ..=5.).contains(&facing) && facing.fract() == 0. {
        return Ok(facing as u8);
    }
    fail("facing is a side from 0 to 5: down, up, north, south, west, east")
}

/// Numbers within the world, or an error.
fn within<const N: usize>(numbers: [f64; N]) -> mlua::Result<[f64; N]> {
    if numbers.iter().all(|n| n.is_finite() && n.abs() <= WORLD) {
        return Ok(numbers);
    }
    fail("a place is numbers within the world")
}

struct Thing {
    name: Name,
    state: Rc<RefCell<ModState>>,
    view: Rc<RefCell<HostView>>,
}

impl Thing {
    fn change(&self, change: impl FnOnce(&mut Placed)) -> bool {
        self.state.borrow_mut().things.change(self.name, change)
    }
}

type Move = (
    f64,
    f64,
    f64,
    Option<f64>,
    Option<f64>,
    Option<f64>,
    Option<f64>,
);

impl UserData for Thing {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("move", |_, this, (x, y, z, a, b, c, d): Move| {
            let now = this.view.borrow().now;
            // A box or a line has two corners; the rest a place.
            let spans = match (this.state.borrow().things.get(this.name)).map(|thing| &thing.what) {
                None => return Ok(false),
                Some(What::Box(_) | What::Line) => true,
                Some(_) => false,
            };
            let (to, seconds) = match (spans, a, b, c) {
                (true, Some(a), Some(b), Some(c)) => (within([x, y, z, a, b, c])?, d),
                (true, ..) => return fail("a box or a line is moved to two corners: six numbers"),
                (false, ..) => {
                    let [x, y, z] = within([x, y, z])?;
                    ([x, y, z, x, y, z], a)
                }
            };
            let seconds = seconds.filter(|s| s.is_finite()).unwrap_or(0.);
            Ok(this.change(|placed| {
                placed.from = if seconds > 0. { placed.to } else { to };
                placed.to = to;
                placed.moved = (now, seconds.clamp(0., LONGEST));
            }))
        });
        methods.add_method(
            "phase",
            |_, this, (from, to, seconds): (f32, Option<f32>, Option<f64>)| {
                let to = to.unwrap_or(from);
                if !from.is_finite() || !to.is_finite() {
                    return fail("a phase is a number");
                }
                let now = this.view.borrow().now;
                let seconds = seconds.filter(|s| s.is_finite()).unwrap_or(0.);
                Ok(this.change(|placed| {
                    placed.phase = [if seconds > 0. { from } else { to }, to];
                    placed.phased = (now, seconds.clamp(0., LONGEST));
                }))
            },
        );
        methods.add_method("shape", |_, this, shape: AnyUserData| {
            let shape = shape_of(&shape)?;
            let mut state = this.state.borrow_mut();
            match (state.things.get(this.name)).map(|thing| &thing.what) {
                None => return Ok(false),
                Some(What::Shape(_)) => {}
                Some(_) => return fail("only what oxide.render.place put down has a shape"),
            }
            Ok((state.things).change(this.name, |placed| placed.what = What::Shape(shape)))
        });
        methods.add_method("light", |lua, this, value: Value| {
            let Some(light) = light(value, lua)? else {
                return fail("light is a number from 0 to 1, \"world\", or a block's { x, y, z }");
            };
            Ok(this.change(|placed| placed.light = light))
        });
        methods.add_method(
            "color",
            |_, this, (rgb, alpha): (Option<u32>, Option<f32>)| {
                Ok(this.change(|placed| colored(placed, rgb, alpha)))
            },
        );
        methods.add_method("face", |_, this, facing: f64| {
            let facing = side(facing)?;
            Ok(this.change(|placed| placed.facing = facing))
        });
        methods.add_method("show", |_, this, shown: bool| {
            Ok(this.change(|placed| placed.shown = shown))
        });
        methods.add_method("remove", |_, this, ()| {
            Ok(this.state.borrow_mut().things.remove(this.name))
        });
    }
}

fn put(context: &Context, placed: Placed) -> mlua::Result<Thing> {
    let Some(name) = context.state.borrow_mut().things.place(placed) else {
        return fail(format!(
            "a mod has at most {MAX_PLACED} things standing in the world"
        ));
    };
    Ok(Thing {
        name,
        state: context.state.clone(),
        view: context.view.clone(),
    })
}

pub(super) fn install(lua: &Lua, oxide: &Table, context: &Context) -> mlua::Result<()> {
    let render: Table = oxide.raw_get("render")?;
    let shapes = context.clone();
    render.raw_set(
        "shape",
        lua.create_function(move |lua, listed: Table| {
            let (mut parts, mut room) = (Vec::new(), MAX_SHAPE_QUADS);
            for each in listed.sequence_values::<Table>() {
                let part = part(lua, &each?, room)?;
                room -= part.quads.len();
                // What has nothing in it is not kept, however many of them there are.
                if !part.quads.is_empty() {
                    parts.push(part);
                }
            }
            let made = shapes.state.borrow().things.shape(&parts);
            let made = match made {
                Some(shape) => Some(shape),
                None => {
                    // Shapes let go of are there until they are collected.
                    lua.gc_collect()?;
                    shapes.state.borrow().things.shape(&parts)
                }
            };
            match made {
                Some(shape) => Ok(ShapeHandle(shape)),
                None => fail(format!("a mod's shapes have at most {MAX_QUADS} quads")),
            }
        })?,
    )?;
    let placing = context.clone();
    render.raw_set(
        "place",
        lua.create_function(
            move |lua, (shape, x, y, z, look): (AnyUserData, f64, f64, f64, Option<Table>)| {
                let shape = shape_of(&shape)?;
                let [x, y, z] = within([x, y, z])?;
                let mut placed = Placed::new(What::Shape(shape), [x, y, z, x, y, z]);
                dress(&mut placed, lua, look)?;
                put(&placing, placed)
            },
        )?,
    )?;
    let placing = context.clone();
    render.raw_set(
        "place_item",
        lua.create_function(
            move |lua, (item, x, y, z, look): (Value, f64, f64, f64, Option<Table>)| {
                let stack = super::content::stack(item)?;
                let [x, y, z] = within([x, y, z])?;
                let mut placed = Placed::new(What::Item(stack), [x, y, z, x, y, z]);
                dress(&mut placed, lua, look)?;
                put(&placing, placed)
            },
        )?,
    )?;
    type Two = (f64, f64, f64, f64, f64, f64, Option<Table>);
    let placing = context.clone();
    render.raw_set(
        "place_box",
        lua.create_function(
            move |lua,
                  (image, x0, y0, z0, x1, y1, z1, look): (
                Value,
                f64,
                f64,
                f64,
                f64,
                f64,
                f64,
                Option<Table>,
            )| {
                let image = match &image {
                    Value::Nil => None,
                    Value::UserData(data) => Some(picture(data)?),
                    _ => return fail("a box wears one of the mod's images, or nil"),
                };
                let mut placed = Placed::new(What::Box(image), within([x0, y0, z0, x1, y1, z1])?);
                dress(&mut placed, lua, look)?;
                put(&placing, placed)
            },
        )?,
    )?;
    let placing = context.clone();
    render.raw_set(
        "place_line",
        lua.create_function(move |lua, (x0, y0, z0, x1, y1, z1, look): Two| {
            let mut placed = Placed::new(What::Line, within([x0, y0, z0, x1, y1, z1])?);
            dress(&mut placed, lua, look)?;
            put(&placing, placed)
        })?,
    )
}
