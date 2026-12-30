//! `oxide.camera`: where the frame's camera is and where it puts a point of the world on
//! the screen, and what a mod makes of the view. A change is of the view alone: where the
//! player looks and what they reach stay the game's.

use glam::DVec3;
use mlua::{IntoLuaMulti, Lua, MultiValue, Table};

use super::Context;
use crate::{
    camera::{Perspective, ViewChange},
    modding::mod_events::{MAX_SHAKES, Shake, ViewSpec, next_sequence},
};

/// The keys `set` takes, each of the numbers with its least, its most and what it is when
/// left out.
const NUMBERS: [(&str, f32, f32, f32); 7] = [
    ("fov", 0.05, 2., 1.),
    ("yaw", -180., 180., 0.),
    ("pitch", -90., 90., 0.),
    ("roll", -180., 180., 0.),
    ("right", -4., 4., 0.),
    ("up", -4., 4., 0.),
    ("forward", -4., 4., 0.),
];

fn view_spec(table: &Table) -> mlua::Result<ViewSpec> {
    let mut numbers = [0_f32; NUMBERS.len()];
    for (value, (key, low, high, usual)) in numbers.iter_mut().zip(NUMBERS) {
        *value = match table.get::<Option<f32>>(key)? {
            None => usual,
            Some(given) if given.is_finite() => given.clamp(low, high),
            Some(_) => {
                return Err(mlua::Error::runtime(format!(
                    "the view's {key} is a number from {low} to {high}"
                )));
            }
        };
    }
    let [fov, yaw, pitch, roll, right, up, forward] = numbers;
    let perspective = match table.get::<Option<String>>("perspective")?.as_deref() {
        None => None,
        Some("first") => Some(Perspective::FirstPerson),
        Some("back") => Some(Perspective::Rear),
        Some("front") => Some(Perspective::Front),
        Some(other) => {
            return Err(mlua::Error::runtime(format!(
                "a perspective is \"first\", \"back\" or \"front\", not \"{other}\""
            )));
        }
    };
    Ok(ViewSpec {
        change: ViewChange {
            fov,
            yaw,
            pitch,
            roll,
            offset: [right, up, forward],
        },
        smooth: table.get::<Option<bool>>("smooth")?.unwrap_or(false),
        perspective,
    })
}

pub(super) fn install(lua: &Lua, oxide: &Table, context: &Context) -> mlua::Result<()> {
    let camera = lua.create_table()?;
    // A HUD layer that asks where the camera is has to be drawn again when it moves.
    let (view, state) = (context.view.clone(), context.state.clone());
    camera.raw_set(
        "project",
        lua.create_function(move |lua, (x, y, z): (f64, f64, f64)| {
            state.borrow_mut().reads_camera = true;
            let view = view.borrow();
            let Some(camera) = view.camera.filter(|_| view.in_world) else {
                return Ok(MultiValue::new());
            };
            let point = DVec3::new(x, y, z);
            if !point.is_finite() {
                return Ok(MultiValue::new());
            }
            // The camera's matrix is about its own eye: far from the origin nothing is lost.
            let relative = (point - camera.eye).as_vec3();
            let clip = camera.matrix * relative.extend(1.);
            if clip.w <= 0. || !clip.is_finite() {
                return Ok(MultiValue::new());
            }
            let ndc = clip.truncate() / clip.w;
            (
                (ndc.x + 1.) * view.gui.0 / 2.,
                (1. - ndc.y) * view.gui.1 / 2.,
                relative.length(),
            )
                .into_lua_multi(lua)
        })?,
    )?;
    let (view, state) = (context.view.clone(), context.state.clone());
    camera.raw_set(
        "position",
        lua.create_function(move |lua, ()| {
            state.borrow_mut().reads_camera = true;
            let view = view.borrow();
            match view.camera.filter(|_| view.in_world) {
                Some(camera) => (camera.eye.x, camera.eye.y, camera.eye.z).into_lua_multi(lua),
                None => Ok(MultiValue::new()),
            }
        })?,
    )?;
    let (view, state) = (context.view.clone(), context.state.clone());
    camera.raw_set(
        "direction",
        lua.create_function(move |lua, ()| {
            state.borrow_mut().reads_camera = true;
            let view = view.borrow();
            let Some(camera) = view.camera.filter(|_| view.in_world) else {
                return Ok(MultiValue::new());
            };
            // Two points on the line through the middle of the screen: the further less
            // the nearer is the way it points. The depth runs from 1 near to 0 far.
            let back = camera.matrix.inverse();
            let at = |depth: f32| {
                let point = back * glam::Vec4::new(0., 0., depth, 1.);
                (point.w.abs() > 0.).then(|| point.truncate() / point.w)
            };
            match at(1.)
                .zip(at(0.5))
                .and_then(|(near, far)| (far - near).try_normalize())
            {
                Some(way) => (way.x, way.y, way.z).into_lua_multi(lua),
                None => Ok(MultiValue::new()),
            }
        })?,
    )?;
    let state = context.state.clone();
    camera.raw_set(
        "set",
        lua.create_function(move |_, spec: Option<Table>| {
            let spec = spec.as_ref().map(view_spec).transpose()?;
            state.borrow_mut().view = spec.map(|spec| (next_sequence(), spec));
            Ok(())
        })?,
    )?;
    let shaking = context.clone();
    camera.raw_set(
        "shake",
        lua.create_function(move |_, (strength, seconds): (f64, f64)| {
            if !strength.is_finite() || !seconds.is_finite() {
                return Err(mlua::Error::runtime(
                    "a shake is up to 10 degrees strong and 5 seconds long",
                ));
            }
            let now = shaking.view.borrow().now;
            let mut state = shaking.state.borrow_mut();
            state
                .shakes
                .retain(|shake| now - shake.started < shake.seconds);
            if state.shakes.len() >= MAX_SHAKES {
                return Ok(false);
            }
            state.shakes.push(Shake {
                started: now,
                seconds: seconds.clamp(0., 5.),
                strength: strength.clamp(0., 10.) as f32,
            });
            Ok(true)
        })?,
    )?;
    oxide.raw_set("camera", camera)
}
