//! `oxide.render`: drawing in the world. A layer is a function the game calls each frame
//! with a canvas `w` whose places are the world's own; what it draws stands among the
//! blocks, behind what is nearer, unless it is asked to show through.

use glam::{DVec3, EulerRot, Mat3};
use mlua::{AnyUserData, Function, Lua, Table, Value};

use super::{Context, assets::Handle, models::ModelHandle};
use crate::modding::{
    mod_events::MAX_HUD_LAYERS,
    mod_ui::Source,
    mod_world::{Corner, Look, WorldList},
};

pub(super) fn install(lua: &Lua, oxide: &Table, context: &Context) -> mlua::Result<()> {
    let render = lua.create_table()?;
    let callbacks = context.callbacks.clone();
    render.raw_set(
        "world",
        lua.create_function(move |_, (name, function): (String, Function)| {
            if name.is_empty() || name.len() > 32 {
                return Err(mlua::Error::runtime("a layer's name is 1 to 32 bytes"));
            }
            let mut callbacks = callbacks.borrow_mut();
            if let Some(layer) = callbacks.world.iter_mut().find(|(other, _)| *other == name) {
                layer.1 = function;
                return Ok(());
            }
            if callbacks.world.len() >= MAX_HUD_LAYERS {
                return Err(mlua::Error::runtime(format!(
                    "a mod draws at most {MAX_HUD_LAYERS} layers in the world"
                )));
            }
            callbacks.world.push((name, function));
            Ok(())
        })?,
    )?;
    let callbacks = context.callbacks.clone();
    render.raw_set(
        "remove",
        lua.create_function(move |_, name: String| {
            let mut callbacks = callbacks.borrow_mut();
            let before = callbacks.world.len();
            callbacks.world.retain(|(other, _)| *other != name);
            Ok(callbacks.world.len() != before)
        })?,
    )?;
    oxide.raw_set("render", render)
}

fn with_list<R>(context: &Context, draw: impl FnOnce(&mut WorldList) -> R) -> R {
    draw(&mut context.state.borrow_mut().world_draw)
}

/// What a look may hold.
const KEYS: [&str; 24] = [
    "light", "color", "alpha", "through", "width", "edges", "scale", "u0", "v0", "u1", "v1",
    "shadow", "yaw", "pitch", "roll", "sx", "sy", "sz", "texture", "pose", "reach", "facing",
    "phase", "shown",
];

/// What every shape takes last: a table of how it is drawn. A plain table is read through
/// once, which costs less than asking it for each thing it could hold; one with a metatable
/// is asked, as the metatable may answer.
pub(super) enum Options {
    None,
    Plain(Lua, Table, [Held; KEYS.len()]),
    Asked(Table),
}

impl Options {
    pub fn new(lua: &Lua, table: Option<Table>) -> mlua::Result<Self> {
        let Some(table) = table else {
            return Ok(Self::None);
        };
        Ok(match super::raw::fields(lua, &table, &KEYS) {
            Some(held) => Self::Plain(lua.clone(), table, held),
            None => Self::Asked(table),
        })
    }

    pub fn get<T: mlua::FromLua>(&self, key: &str) -> mlua::Result<Option<T>> {
        let (lua, table, held) = match self {
            Self::None => return Ok(None),
            Self::Asked(table) => return table.get(key),
            Self::Plain(lua, table, held) => (lua, table, held),
        };
        match KEYS.iter().position(|name| *name == key).map(|at| held[at]) {
            Some(Held::Nothing) => Ok(None),
            Some(Held::Number(number)) => T::from_lua(Value::Number(number), lua).map(Some),
            Some(Held::Bool(yes)) => T::from_lua(Value::Boolean(yes), lua).map(Some),
            Some(Held::Other) | None => table.get(key),
        }
    }

    pub fn number(&self, key: &str, usual: f32) -> mlua::Result<f32> {
        Ok(self
            .get::<f32>(key)?
            .filter(|number| number.is_finite())
            .unwrap_or(usual))
    }

    fn look(&self) -> mlua::Result<Look> {
        let light = self.number("light", 1.)?.clamp(0., 1.);
        let rgb = self.get::<u32>("color")?.unwrap_or(0xFFFFFF);
        let dim = |shift: u32| ((rgb >> shift & 255) as f32 * light) as u32;
        Ok(Look {
            rgb: dim(16) << 16 | dim(8) << 8 | dim(0),
            alpha: self.number("alpha", 1.)?.clamp(0., 1.),
            through: self.get::<bool>("through")?.unwrap_or(false),
        })
    }

    fn part(&self) -> mlua::Result<[f32; 4]> {
        Ok([
            self.number("u0", 0.)?,
            self.number("v0", 0.)?,
            self.number("u1", 1.)?,
            self.number("v1", 1.)?,
        ])
    }
}

pub(super) fn picture(data: &AnyUserData) -> mlua::Result<crate::modding::mod_ui::Image> {
    data.borrow::<Handle>()
        .map(|handle| handle.image())
        .map_err(|_| {
            mlua::Error::runtime("an image is what oxide.assets.image or oxide.world.map returned")
        })
}

use super::raw::Held;
pub(super) use super::raw::numbers;

/// What a quad is drawn from: an image, or nil for a plain colour.
fn source(image: &Value) -> mlua::Result<(Source, bool)> {
    match image {
        Value::Nil => Ok((Source::White, false)),
        Value::UserData(data) => {
            let image = picture(data)?;
            Ok((Source::Texture(image.texture), image.filter.linear()))
        }
        _ => Err(mlua::Error::runtime(
            "a shape is drawn from an image, or from nil for a plain colour",
        )),
    }
}

/// The four corners twenty numbers are.
fn corners_of(numbers: &[f64]) -> [Corner; 4] {
    std::array::from_fn(|corner| {
        let at = &numbers[corner * 5..];
        (
            DVec3::new(at[0], at[1], at[2]),
            [at[3] as f32, at[4] as f32],
        )
    })
}

/// The canvas a layer is given. Places are the world's, in blocks.
pub(super) fn canvas(lua: &Lua, context: &Context) -> mlua::Result<Table> {
    type Six = (Value, f64, f64, f64, f64, f64, f64, Option<Table>);
    let canvas = lua.create_table()?;
    let drawing = context.clone();
    canvas.raw_set(
        "line",
        lua.create_function(move |lua, (_, x0, y0, z0, x1, y1, z1, options): Six| {
            let options = Options::new(lua, options)?;
            let (look, width) = (options.look()?, options.number("width", 0.03)?);
            with_list(&drawing, |list| {
                list.line(
                    DVec3::new(x0, y0, z0),
                    DVec3::new(x1, y1, z1),
                    width.clamp(0.001, 16.),
                    look,
                );
            });
            Ok(())
        })?,
    )?;
    let drawing = context.clone();
    canvas.raw_set(
        "box",
        lua.create_function(move |lua, (_, x0, y0, z0, x1, y1, z1, options): Six| {
            let options = Options::new(lua, options)?;
            let look = options.look()?;
            let width = options.number("width", 0.03)?.clamp(0.001, 16.);
            let edges = options.get::<bool>("edges")?.unwrap_or(false);
            with_list(&drawing, |list| {
                list.cuboid(
                    DVec3::new(x0, y0, z0),
                    DVec3::new(x1, y1, z1),
                    edges.then_some(width),
                    look,
                );
            });
            Ok(())
        })?,
    )?;
    let drawing = context.clone();
    canvas.raw_set(
        "quad",
        lua.create_function(
            move |lua, (_, image, corners, options): (Value, Value, Table, Option<Table>)| {
                let (source, linear) = source(&image)?;
                let numbers: [f64; 20] = numbers(lua, &corners).ok_or_else(|| {
                    mlua::Error::runtime(
                        "a shape's corners are 20 numbers: x, y, z, u, v for each of four",
                    )
                })?;
                let look = Options::new(lua, options)?.look()?;
                with_list(&drawing, |list| {
                    list.quad(source, linear, corners_of(&numbers), look)
                });
                Ok(())
            },
        )?,
    )?;
    let drawing = context.clone();
    canvas.raw_set(
        "quads",
        lua.create_function({
            let held = std::cell::RefCell::new(Vec::new());
            move |lua, (_, image, corners, options): (Value, Value, Value, Option<Table>)| {
                let (source, linear) = source(&image)?;
                let look = Options::new(lua, options)?.look()?;
                // Read into a buffer kept between calls.
                let mut held = held.borrow_mut();
                let cut =
                    super::raw::floats(lua, &corners, &mut held).map_err(mlua::Error::runtime)?;
                if held.len() % 20 != 0 {
                    return Err(mlua::Error::runtime(
                        "quads are 20 numbers each: x, y, z, u, v for each of four corners",
                    ));
                }
                with_list(&drawing, |list| {
                    for quad in held.chunks_exact(20) {
                        list.quad(source, linear, corners_of(quad), look);
                    }
                    list.overflowed |= cut;
                });
                Ok(())
            }
        })?,
    )?;
    let drawing = context.clone();
    canvas.raw_set(
        "image",
        lua.create_function(
            move |lua,
                  (_, image, x, y, z, width, height, options): (
                Value,
                AnyUserData,
                f64,
                f64,
                f64,
                f32,
                f32,
                Option<Table>,
            )| {
                let image = picture(&image)?;
                let options = Options::new(lua, options)?;
                let (look, part) = (options.look()?, options.part()?);
                with_list(&drawing, |list| {
                    list.billboard(image, DVec3::new(x, y, z), [width, height], part, look);
                });
                Ok(())
            },
        )?,
    )?;
    let drawing = context.clone();
    canvas.raw_set(
        "text",
        lua.create_function(
            move |lua, (_, x, y, z, text, options): (Value, f64, f64, f64, String, Option<Table>)| {
                let options = Options::new(lua, options)?;
                let look = options.look()?;
                // A player's name is drawn at this many blocks to the GUI unit.
                let scale = options.number("scale", 1.)?.clamp(0.01, 100.) * 1.6 / 60.;
                let shadow = options.get::<bool>("shadow")?.unwrap_or(false);
                let widths = drawing.view.borrow().glyph_widths;
                with_list(&drawing, |list| {
                    list.text(&text, DVec3::new(x, y, z), scale, shadow, look, &widths);
                });
                Ok(())
            },
        )?,
    )?;
    let drawing = context.clone();
    canvas.raw_set(
        "item",
        lua.create_function(
            move |lua, (_, item, x, y, z, options): (Value, Value, f64, f64, f64, Option<Table>)| {
                let held = super::content::stack(item)?;
                let options = Options::new(lua, options)?;
                let look = options.look()?;
                let size = options.number("scale", 0.25)?.clamp(0., 16.);
                with_list(&drawing, |list| {
                    list.item(held, DVec3::new(x, y, z), size, look);
                });
                Ok(())
            },
        )?,
    )?;
    let drawing = context.clone();
    // The pose being read, kept between calls.
    let parts = std::cell::RefCell::new(Vec::new());
    canvas.raw_set(
        "model",
        lua.create_function(
            move |lua,
                  (_, model, x, y, z, options): (
                Value,
                AnyUserData,
                f64,
                f64,
                f64,
                Option<Table>,
            )| {
                let (model, bones, ready) = model
                    .borrow::<ModelHandle>()
                    .map(|handle| {
                        let handle = &*handle;
                        (
                            handle.model.clone(),
                            handle.bones.clone(),
                            handle.ready.clone(),
                        )
                    })
                    .map_err(|_| {
                        mlua::Error::runtime(
                            "a model is what oxide.assets.model or oxide.assets.parts returned",
                        )
                    })?;
                let options = Options::new(lua, options)?;
                let look = options.look()?;
                let turn = |key: &str| options.number(key, 0.).map(f32::to_radians);
                // As an entity stands: yaw clockwise from above, then its tilt.
                let stretch = glam::Vec3::new(
                    options.number("sx", 1.)?.clamp(0., 64.),
                    options.number("sy", 1.)?.clamp(0., 64.),
                    options.number("sz", 1.)?.clamp(0., 64.),
                );
                let place =
                    Mat3::from_euler(EulerRot::YXZ, -turn("yaw")?, turn("pitch")?, turn("roll")?)
                        * Mat3::from_diagonal(stretch)
                        * options.number("scale", 1.)?.clamp(0., 64.);
                // Another picture than the model's own: a creature's coat.
                let image = match options.get::<AnyUserData>("texture")? {
                    Some(data) => picture(&data)?,
                    None => model.image,
                };
                let foot = DVec3::new(x, y, z);
                let Some(held) = options.get::<Table>("pose")? else {
                    with_list(&drawing, |list| {
                        list.faces(image, &model.faces, foot, place, look);
                    });
                    return Ok(());
                };
                // Held as the pose says: each bone named, its turn in ModelRenderer's angles.
                let mut parts = parts.borrow_mut();
                if super::raw::pose(lua, &held, &ready, &mut parts).is_some() {
                    with_list(&drawing, |list| {
                        list.begin_faces(image, look);
                        ready.held(&parts, |cube| list.cube(cube, foot, place, look));
                    });
                    return Ok(());
                }
                // Something in it is not as a pose is: it is read again, to tell what.
                let mut poses: Vec<(String, crate::entity_mesh::PartPose)> = Vec::new();
                for pair in held.pairs::<String, Value>() {
                    let (name, value) = pair?;
                    let mut pose = crate::entity_mesh::PartPose::default();
                    match value {
                        Value::Boolean(false) => pose.hidden = true,
                        Value::Table(table) => {
                            let part = |key: usize| table.raw_get::<Option<f32>>(key);
                            if let (Some(rx), ry, rz) = (part(1)?, part(2)?, part(3)?) {
                                pose.rotation = Some([rx, ry.unwrap_or(0.), rz.unwrap_or(0.)]);
                            }
                            let named = |key: &str| table.get::<Option<f32>>(key);
                            if let (x, y, z) = (named("x")?, named("y")?, named("z")?)
                                && (x.is_some() || y.is_some() || z.is_some())
                            {
                                let rest = bones
                                    .bones
                                    .iter()
                                    .find(|bone| bone.name == name)
                                    .map_or([0.; 3], |bone| bone.pivot);
                                pose.pivot = Some([
                                    x.unwrap_or(rest[0]),
                                    y.unwrap_or(rest[1]),
                                    z.unwrap_or(rest[2]),
                                ]);
                            }
                            let scale = named("scale")?.unwrap_or(1.);
                            pose.scale = [
                                named("sx")?.unwrap_or(1.) * scale,
                                named("sy")?.unwrap_or(1.) * scale,
                                named("sz")?.unwrap_or(1.) * scale,
                            ];
                            pose.hidden = table.get::<Option<bool>>("hide")?.unwrap_or(false);
                        }
                        _ => {
                            return Err(mlua::Error::runtime(
                                "a part's pose is { rx, ry, rz }, with x, y, z, scale and hide by name, or false to hide it",
                            ));
                        }
                    }
                    let sound = pose.rotation.is_none_or(|turn| turn.iter().all(|a| a.is_finite()))
                        && pose.pivot.is_none_or(|at| at.iter().all(|a| a.is_finite()))
                        && pose.scale.iter().all(|a| a.is_finite());
                    if sound {
                        poses.push((name, pose));
                    }
                }
                let mut faces = Vec::with_capacity(model.faces.len());
                crate::entity_mesh::posed_faces(
                    &bones,
                    |_, bone| {
                        poses
                            .iter()
                            .find(|(name, _)| *name == bone.name)
                            .map(|(_, pose)| *pose)
                            .unwrap_or_default()
                    },
                    |corners, shade| faces.push((corners, shade)),
                );
                with_list(&drawing, |list| {
                    list.faces(image, &faces, foot, place, look);
                });
                Ok(())
            },
        )?,
    )?;
    Ok(canvas)
}
