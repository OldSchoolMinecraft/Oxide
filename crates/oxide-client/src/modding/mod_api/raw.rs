//! Reading a script's tables by Luau's own calls. A list of twenty numbers read one by one
//! through mlua costs two microseconds, most of it going in and out of the VM; here all of a
//! table is read in one visit. None of the calls made here can run a script or ask for
//! memory, and mlua runs them guarded besides.

use mlua::{Lua, Table, Value, ffi};

use crate::entity_mesh::{PartPose, ReadyModel};

/// The first `N` numbers of a list, read past any metatable, a number written as a string
/// among them as mlua has it; `None` if one of them is no number.
pub(super) fn numbers<const N: usize>(lua: &Lua, list: &Table) -> Option<[f64; N]> {
    let mut held = [0.; N];
    let mut all = true;
    let read = unsafe {
        lua.exec_raw::<()>(list, |state| {
            let list = ffi::lua_gettop(state);
            for (at, number) in held.iter_mut().enumerate() {
                let mut is_number = 0;
                ffi::lua_rawgeti_(state, list, at as i32 + 1);
                *number = ffi::lua_tonumberx(state, -1, &mut is_number);
                ffi::lua_settop(state, list);
                all &= is_number != 0;
            }
            ffi::lua_settop(state, list - 1);
        })
    };
    (read.is_ok() && all).then_some(held)
}

/// What a table has under a key.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Held {
    #[default]
    Nothing,
    Number(f64),
    Bool(bool),
    /// Something else, which the table is to be asked for.
    Other,
}

/// What a table has under each of `keys`. `None` if it has a metatable, which may answer for
/// what the table has not.
pub(super) fn fields<const N: usize>(
    lua: &Lua,
    table: &Table,
    keys: &[&str; N],
) -> Option<[Held; N]> {
    let mut held = [Held::Nothing; N];
    let mut plain = false;
    let read = unsafe {
        lua.exec_raw::<()>(table, |state| {
            let table = ffi::lua_gettop(state);
            plain = ffi::lua_getmetatablepointer(state, table).is_null();
            let mut at = if plain { 0 } else { -1 };
            while at >= 0 {
                at = ffi::lua_rawiter(state, table, at);
                if at < 0 {
                    break;
                }
                // The key and its value are on top. The key's bytes are the VM's, and are
                // looked at only here.
                if ffi::lua_type(state, -2) == ffi::LUA_TSTRING {
                    let mut length = 0;
                    let bytes = ffi::lua_tolstring(state, -2, &mut length);
                    let name = std::slice::from_raw_parts(bytes.cast::<u8>(), length);
                    if let Some(key) = keys.iter().position(|key| key.as_bytes() == name) {
                        held[key] = match ffi::lua_type(state, -1) {
                            ffi::LUA_TNIL => Held::Nothing,
                            ffi::LUA_TNUMBER => {
                                Held::Number(ffi::lua_tonumberx(state, -1, std::ptr::null_mut()))
                            }
                            ffi::LUA_TBOOLEAN => Held::Bool(ffi::lua_toboolean(state, -1) != 0),
                            _ => Held::Other,
                        };
                    }
                }
                ffi::lua_settop(state, table);
            }
            ffi::lua_settop(state, table - 1);
        })
    };
    (read.is_ok() && plain).then_some(held)
}

/// How a script holds the parts of a model (`w:model`'s `pose`), bone by bone into `held`; those
/// left out rest. `None` where the tables hold anything but what a pose is made
/// of, or answer by a metatable: they are then to be read one thing at a time, and what is
/// wrong with them told.
pub(super) fn pose(
    lua: &Lua,
    table: &Table,
    model: &ReadyModel,
    held: &mut Vec<PartPose>,
) -> Option<()> {
    held.clear();
    held.resize(model.len(), PartPose::default());
    // A part that is not the model's is read all the same, for what may be wrong with it.
    let mut other = PartPose::default();
    let mut plain = true;
    let read = unsafe {
        lua.exec_raw::<()>(table, |state| {
            let table = ffi::lua_gettop(state);
            plain = ffi::lua_getmetatablepointer(state, table).is_null();
            let mut at = 0;
            while plain {
                at = ffi::lua_rawiter(state, table, at);
                if at < 0 {
                    break;
                }
                // The name and what it is held as are on top.
                let part = key(state, -2).map(|name| model.bone(name));
                match (part, ffi::lua_type(state, -1)) {
                    (Some(part), kind) => {
                        let rests = part.map_or([0.; 3], |part| model.pivot(part));
                        let pose = match part {
                            Some(part) => &mut held[part],
                            None => &mut other,
                        };
                        plain = match kind {
                            ffi::LUA_TBOOLEAN => {
                                pose.hidden = true;
                                ffi::lua_toboolean(state, -1) == 0
                            }
                            ffi::LUA_TTABLE => part_pose(state, rests, pose),
                            _ => false,
                        };
                    }
                    (None, _) => plain = false,
                }
                ffi::lua_settop(state, table);
            }
            ffi::lua_settop(state, table - 1);
        })
    };
    (read.is_ok() && plain).then_some(())
}

/// The bytes of a key that is a string. They are the VM's, and good while the key is there.
unsafe fn key<'a>(state: *mut ffi::lua_State, at: i32) -> Option<&'a [u8]> {
    unsafe {
        if ffi::lua_type(state, at) != ffi::LUA_TSTRING {
            return None;
        }
        let mut length = 0;
        let bytes = ffi::lua_tolstring(state, at, &mut length);
        Some(std::slice::from_raw_parts(bytes.cast::<u8>(), length))
    }
}

/// One part's pose from the table on top. False if it is not all numbers, and `hide`.
unsafe fn part_pose(state: *mut ffi::lua_State, rest: [f32; 3], pose: &mut PartPose) -> bool {
    unsafe {
        let table = ffi::lua_gettop(state);
        if !ffi::lua_getmetatablepointer(state, table).is_null() {
            return false;
        }
        let mut turn: [Option<f32>; 3] = [None; 3];
        let mut pivot: [Option<f32>; 3] = [None; 3];
        // `scale`, then `sx`, `sy` and `sz`.
        let mut scale = [1_f32; 4];
        let mut at = 0;
        loop {
            at = ffi::lua_rawiter(state, table, at);
            if at < 0 {
                break;
            }
            let number = (ffi::lua_type(state, -1) == ffi::LUA_TNUMBER)
                .then(|| ffi::lua_tonumberx(state, -1, std::ptr::null_mut()) as f32)
                .filter(|number| number.is_finite());
            if ffi::lua_type(state, -2) == ffi::LUA_TNUMBER {
                let index = ffi::lua_tonumberx(state, -2, std::ptr::null_mut());
                if let Some(place) = [1., 2., 3.].iter().position(|at| *at == index) {
                    if number.is_none() {
                        return false;
                    }
                    turn[place] = number;
                }
            } else if let Some(name) = key(state, -2) {
                let into = match name {
                    b"x" => &mut pivot[0],
                    b"y" => &mut pivot[1],
                    b"z" => &mut pivot[2],
                    b"scale" | b"sx" | b"sy" | b"sz" => {
                        let place = match name {
                            b"scale" => 0,
                            b"sx" => 1,
                            b"sy" => 2,
                            _ => 3,
                        };
                        let Some(number) = number else {
                            return false;
                        };
                        scale[place] = number;
                        ffi::lua_settop(state, table);
                        continue;
                    }
                    b"hide" => {
                        if ffi::lua_type(state, -1) != ffi::LUA_TBOOLEAN {
                            return false;
                        }
                        pose.hidden = ffi::lua_toboolean(state, -1) != 0;
                        ffi::lua_settop(state, table);
                        continue;
                    }
                    _ => {
                        ffi::lua_settop(state, table);
                        continue;
                    }
                };
                if number.is_none() {
                    return false;
                }
                *into = number;
            }
            ffi::lua_settop(state, table);
        }
        if let [Some(rx), ry, rz] = turn {
            pose.rotation = Some([rx, ry.unwrap_or(0.), rz.unwrap_or(0.)]);
        }
        if pivot.iter().any(Option::is_some) {
            pose.pivot = Some(std::array::from_fn(|at| pivot[at].unwrap_or(rest[at])));
        }
        pose.scale = std::array::from_fn(|at| scale[at + 1] * scale[0]);
        pose.scale.iter().all(|size| size.is_finite())
    }
}

/// All the numbers of a list, or of a buffer of 64-bit floats one after another, into `held`.
/// No more than a mod may draw in a frame are read: true if there were more.
pub(super) fn floats(lua: &Lua, from: &Value, held: &mut Vec<f64>) -> Result<bool, &'static str> {
    const WHAT: &str = "quads are a list of numbers, or a buffer of f64s";
    let most = crate::modding::mod_world::MAX_WORLD_VERTICES * 5;
    held.clear();
    match from {
        Value::Buffer(buffer) => {
            let bytes = buffer.to_vec();
            if bytes.len() % 8 != 0 {
                return Err(WHAT);
            }
            let read = |bytes: &[u8]| f64::from_le_bytes(bytes.try_into().unwrap_or_default());
            held.extend(bytes.chunks_exact(8).take(most).map(read));
            Ok(bytes.len() / 8 > most)
        }
        Value::Table(list) => {
            // Room is made before the VM is entered: nothing is asked for within.
            held.resize(list.raw_len().min(most), 0.);
            let mut all = true;
            let read = unsafe {
                lua.exec_raw::<()>(list, |state| {
                    let list = ffi::lua_gettop(state);
                    for (at, number) in held.iter_mut().enumerate() {
                        let mut is_number = 0;
                        ffi::lua_rawgeti_(state, list, at as i32 + 1);
                        *number = ffi::lua_tonumberx(state, -1, &mut is_number);
                        ffi::lua_settop(state, list);
                        all &= is_number != 0;
                    }
                    ffi::lua_settop(state, list - 1);
                })
            };
            if read.is_ok() && all {
                Ok(list.raw_len() > most)
            } else {
                Err(WHAT)
            }
        }
        _ => Err(WHAT),
    }
}
