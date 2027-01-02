//! `oxide.entities.add` and the functions that go with it: creatures of a mod's own. A mod
//! says what a kind of creature is, once (`crate::content::MobKind`); the game then moves
//! it, lets the player point at it and hurt it, saves it with its chunk and shows it to the
//! mods' entity list, as it does Beta's own. What it does and how it is drawn are the mod's:
//! each world tick the mod reads its creatures (`entities.mine`) and steers them
//! (`entities.set`), and it draws them where `entities.list` says they are.
//!
//! Everything here but `entities.add` uses the singleplayer world while the game's turn runs
//! the mods (`mod_live`), and does nothing outside it.

use std::rc::Rc;

use glam::{DVec3, IVec3};
use mlua::{Lua, Table, Value};

use super::{
    Context,
    content::MAX_WORLD_ORDERS,
    convert,
    entity_rows::{Names, Rows},
};
use crate::{
    content::{Drop, MAX_MOBS, MobGait, MobKind, MobMind},
    modding::mod_live::{self, Creature, CreatureChange},
    world_mobs::Target,
};

/// The kinds of creature one mod adds, at most.
pub const MAX_KINDS: usize = 64;
/// The most a creature's data may be, written out as JSON.
pub const MAX_CREATURE_DATA: usize = 16 * 1024;
/// The longest side of a box a mod may look for creatures in.
const MAX_BOX: f64 = 128.;
/// The creatures of its own a mod may have in the world at once.
pub const MAX_CREATURES: usize = 512;

fn fail<T>(message: impl Into<String>) -> mlua::Result<T> {
    Err(mlua::Error::runtime(message.into()))
}

/// Who hit something, as a script is told: `"player"`, an entity's id, or nil.
pub(super) fn attacker(lua: &Lua, by: Option<Target>) -> Value {
    match by {
        Some(Target::Player(_)) => lua
            .create_string("player")
            .map_or(Value::Nil, Value::String),
        Some(Target::Entity(id)) => Value::Integer(id.into()),
        None => Value::Nil,
    }
}

/// A kind's own name: letters, digits and `_`.
fn short_name(name: &str) -> mlua::Result<()> {
    let sound = !name.is_empty()
        && name.len() <= 32
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_');
    if sound {
        Ok(())
    } else {
        fail("a kind of creature is named by 1 to 32 of a-z, 0-9 and _")
    }
}

/// The name a kind is known by everywhere: the mod's own are given without its id.
fn full_name(context: &Context, name: &str) -> String {
    if name.contains(':') {
        name.to_owned()
    } else {
        let state = context.state.borrow();
        let own = format!("{}:{name}", state.id);
        if state.content.mobs.contains_key(&own) {
            own
        } else {
            name.to_owned()
        }
    }
}

fn number(table: &Table, key: &str, least: f64, most: f64) -> mlua::Result<Option<f64>> {
    match table.get::<Option<f64>>(key)? {
        None => Ok(None),
        Some(value) if value.is_finite() && (least..=most).contains(&value) => Ok(Some(value)),
        Some(_) => fail(format!("{key} is a number from {least} to {most}")),
    }
}

fn kind(spec: &Table) -> mlua::Result<MobKind> {
    let usual = MobKind::default();
    let mind = match spec.get::<Option<String>>("mind")?.as_deref() {
        None | Some("none") => MobMind::None,
        Some("animal") => MobMind::Animal,
        Some("monster") => MobMind::Monster,
        Some(other) => return fail(format!("mind is none, animal or monster, not {other}")),
    };
    let gait = match spec.get::<Option<String>>("gait")?.as_deref() {
        None | Some("walk") => MobGait::Walk,
        Some("fly") => MobGait::Fly,
        Some("drift") => MobGait::Drift,
        Some("ghost") => MobGait::Ghost,
        Some(other) => return fail(format!("gait is walk, fly, drift or ghost, not {other}")),
    };
    let mut drops = Vec::new();
    if let Some(list) = spec.get::<Option<Table>>("drops")? {
        let each = |table: &Table| -> mlua::Result<Drop> {
            let item = number(table, "item", 1., 31999.)?
                .ok_or_else(|| mlua::Error::runtime("a drop names its item"))?;
            let count = match table.get::<Value>("count")? {
                Value::Nil => (1, 1),
                Value::Table(range) => {
                    let least = range.raw_get::<f64>(1)?.clamp(0., 64.) as u8;
                    let most = range.raw_get::<f64>(2)?.clamp(0., 64.) as u8;
                    (least, most.max(least))
                }
                Value::Number(exact) => (exact.clamp(0., 64.) as u8, exact.clamp(0., 64.) as u8),
                Value::Integer(exact) => (exact.clamp(0, 64) as u8, exact.clamp(0, 64) as u8),
                _ => return fail("a count is a number or { least, most }"),
            };
            Ok(Drop {
                metadata: None,
                item: item as u16,
                count,
                damage: number(table, "damage", 0., 32767.)?.map(|value| value as u16),
            })
        };
        if list.raw_len() == 0 {
            drops.push(each(&list)?);
        } else {
            for table in list.sequence_values::<Table>() {
                drops.push(each(&table?)?);
            }
        }
        if drops.len() > 16 {
            return fail("a creature drops at most 16 things");
        }
    }
    let mut sounds = [None, None, None];
    if let Some(named) = spec.get::<Option<Table>>("sounds")? {
        for (at, key) in ["idle", "hurt", "death"].into_iter().enumerate() {
            sounds[at] = named.get::<Option<String>>(key)?;
        }
    }
    let flag = |key: &str, usual: bool| -> mlua::Result<bool> {
        Ok(spec.get::<Option<bool>>(key)?.unwrap_or(usual))
    };
    let monster = flag("monster", mind == MobMind::Monster)? || mind == MobMind::Monster;
    Ok(MobKind {
        name: String::new(),
        owner: String::new(),
        size: (
            number(spec, "width", 0.05, 16.)?.map_or(usual.size.0, |value| value as f32),
            number(spec, "height", 0.05, 16.)?.map_or(usual.size.1, |value| value as f32),
        ),
        health: number(spec, "health", 1., 32000.)?.map_or(usual.health, |value| value as i32),
        speed: number(spec, "speed", 0., 10.)?.map_or(usual.speed, |value| value as f32),
        strength: number(spec, "strength", 0., 1000.)?.map_or(usual.strength, |value| value as i32),
        mind,
        gait,
        monster,
        fireproof: flag("fireproof", usual.fireproof)?,
        breathes_water: flag("breathes_water", usual.breathes_water)?,
        body: flag("body", usual.body)?,
        invulnerable: flag("invulnerable", usual.invulnerable)?,
        knockback: flag("knockback", usual.knockback)?,
        despawns: flag("despawns", usual.despawns)?,
        fall_damage: flag("fall_damage", usual.fall_damage)?,
        step: number(spec, "step", 0., 2.)?.map_or(usual.step, |value| value as f32),
        drops,
        sounds,
        volume: number(spec, "volume", 0., 10.)?.map_or(usual.volume, |value| value as f32),
    })
}

/// A creature as a script reads it.
fn row(lua: &Lua, creature: &Creature) -> mlua::Result<Table> {
    let row = lua.create_table_with_capacity(0, 32)?;
    row.raw_set("id", creature.id)?;
    row.raw_set("name", creature.name.as_str())?;
    row.raw_set("mod", creature.modded)?;
    let [x, y, z] = creature.position;
    row.raw_set("x", x)?;
    row.raw_set("y", y)?;
    row.raw_set("z", z)?;
    let [vx, vy, vz] = creature.motion;
    row.raw_set("vx", vx)?;
    row.raw_set("vy", vy)?;
    row.raw_set("vz", vz)?;
    row.raw_set("yaw", creature.yaw)?;
    row.raw_set("pitch", creature.pitch)?;
    row.raw_set("width", creature.size.0)?;
    row.raw_set("height", creature.size.1)?;
    row.raw_set("health", creature.health)?;
    row.raw_set("hurt", creature.hurt)?;
    row.raw_set("dying", creature.dying)?;
    row.raw_set("on_ground", creature.on_ground)?;
    row.raw_set("in_water", creature.in_water)?;
    row.raw_set("collided", creature.collided)?;
    row.raw_set("fire", creature.fire)?;
    row.raw_set("ticks", creature.ticks)?;
    row.raw_set("fall", creature.fall)?;
    row.raw_set("target", creature.target)?;
    row.raw_set("rider", creature.rider)?;
    row.raw_set("riding", creature.riding)?;
    row.raw_set("flags", creature.flags)?;
    if let Some(data) = &creature.data {
        row.raw_set("data", convert::from_json(lua, data)?)?;
    }
    row.raw_set("shown", creature.shown.to_vec())?;
    row.raw_set("has_path", creature.has_path)?;
    row.raw_set("strafe", creature.steering.0)?;
    row.raw_set("forward", creature.steering.1)?;
    row.raw_set("jumping", creature.steering.2)?;
    Ok(row)
}

/// The numbers of a row, in the order `creature_rows.luau` reads them.
fn pack<'a>(into: &mut Vec<u8>, names: &mut Names<'a>, creature: &'a Creature) {
    let mut put = |number: f64| into.extend_from_slice(&number.to_le_bytes());
    let flags = [
        creature.modded,
        creature.on_ground,
        creature.in_water,
        creature.collided,
        creature.has_path,
        creature.target.is_some(),
        creature.rider.is_some(),
        creature.riding.is_some(),
    ];
    let flags = (flags.iter().enumerate()).fold(0, |all, (bit, on)| all | u32::from(*on) << bit);
    put(f64::from(creature.id));
    put(f64::from(flags + 256 * names.number(&creature.name)));
    creature.position.into_iter().for_each(&mut put);
    creature.motion.into_iter().for_each(&mut put);
    for number in [
        creature.yaw,
        creature.pitch,
        creature.size.0,
        creature.size.1,
    ] {
        put(f64::from(number));
    }
    for number in [
        creature.health,
        creature.hurt,
        creature.dying,
        creature.fire,
        creature.ticks,
    ] {
        put(f64::from(number));
    }
    put(f64::from(creature.fall));
    for other in [creature.target, creature.rider, creature.riding] {
        put(f64::from(other.unwrap_or_default()));
    }
    put(f64::from(creature.flags));
    put(f64::from(creature.steering.0));
    put(f64::from(creature.steering.1));
    put(f64::from(u8::from(creature.steering.2)));
    for number in creature.shown {
        put(f64::from(number));
    }
}

fn list(lua: &Lua, rows: &Rows, found: &[Creature]) -> mlua::Result<Table> {
    let data = lua.create_table()?;
    for (number, creature) in found.iter().enumerate() {
        if let Some(held) = &creature.data {
            data.raw_set(number + 1, convert::from_json(lua, held)?)?;
        }
    }
    rows.rows(lua, found.iter(), data, pack)
}

fn place(x: f64, y: f64, z: f64) -> mlua::Result<DVec3> {
    let at = DVec3::new(x, y, z);
    if at.is_finite() && at.abs().max_element() < 3.0e7 {
        Ok(at)
    } else {
        fail("a place is three numbers within the world")
    }
}

fn entity_id(id: f64) -> mlua::Result<i32> {
    if id.is_finite() && id.fract() == 0. && id.abs() < 2.1e9 {
        Ok(id as i32)
    } else {
        fail("an entity is its whole number")
    }
}

/// Counts a change against what a mod may ask of the world in a turn.
fn asks(context: &Context) -> bool {
    if !mod_live::lent() {
        return false;
    }
    let mut state = context.state.borrow_mut();
    if state.world_asked >= MAX_WORLD_ORDERS {
        return false;
    }
    state.world_asked += 1;
    true
}

fn change(spec: &Table) -> mlua::Result<CreatureChange> {
    let real = |key: &str, most: f64| -> mlua::Result<Option<f64>> {
        match spec.get::<Option<f64>>(key)? {
            None => Ok(None),
            Some(value) if value.is_finite() && value.abs() <= most => Ok(Some(value)),
            Some(_) => fail(format!("{key} is a number of at most {most}")),
        }
    };
    let three = |keys: [&str; 3], most: f64| -> mlua::Result<Option<[Option<f64>; 3]>> {
        let all = [
            real(keys[0], most)?,
            real(keys[1], most)?,
            real(keys[2], most)?,
        ];
        Ok(all.iter().any(Option::is_some).then_some(all))
    };
    let mut made = CreatureChange {
        yaw: real("yaw", 1.0e6)?.map(|value| value as f32),
        pitch: real("pitch", 1.0e6)?.map(|value| value as f32),
        health: real("health", 32000.)?.map(|value| value as i32),
        strafe: real("strafe", 10.)?.map(|value| value as f32),
        forward: real("forward", 10.)?.map(|value| value as f32),
        jump: spec.get::<Option<bool>>("jump")?,
        fire: real("fire", 32000.)?.map(|value| value as i32),
        fall: real("fall", 1.0e6)?.map(|value| value as f32),
        persistent: spec.get::<Option<bool>>("persistent")?,
        think: spec.get::<Option<bool>>("think")?,
        flags: real("flags", 255.)?.map(|value| value.max(0.) as u8),
        ..CreatureChange::default()
    };
    // A place or a speed changes only the parts given: the rest are filled in by the caller.
    if let Some(at) = three(["x", "y", "z"], 3.0e7)? {
        made.position = Some(at.map(|part| part.unwrap_or(f64::NAN)));
    }
    if let Some(speed) = three(["vx", "vy", "vz"], 10.)? {
        made.motion = Some(speed.map(|part| part.unwrap_or(f64::NAN)));
    }
    match spec.get::<Value>("target")? {
        Value::Nil => {}
        Value::Boolean(false) => made.target = Some(None),
        Value::String(who) if who.to_str()?.as_ref() == "player" => made.target = Some(Some(0)),
        Value::Number(id) => made.target = Some(Some(entity_id(id)?)),
        Value::Integer(id) => made.target = Some(Some(entity_id(id as f64)?)),
        _ => return fail("target is \"player\", an entity's id, or false for nobody"),
    }
    match spec.get::<Value>("data")? {
        Value::Nil => {}
        Value::Boolean(false) => made.data = Some(None),
        data => {
            let data = convert::to_json(&data)?;
            if data.to_string().len() > MAX_CREATURE_DATA {
                return fail(format!(
                    "a creature's data is at most {MAX_CREATURE_DATA} bytes written out"
                ));
            }
            made.data = Some(Some(data));
        }
    }
    if let Some(shown) = spec.get::<Option<Table>>("shown")? {
        for pair in shown.pairs::<f64, f64>() {
            let (at, value) = pair?;
            if at.fract() != 0. || !(1. ..=8.).contains(&at) || !value.is_finite() {
                return fail("shown holds numbers at 1 to 8");
            }
            made.shown.push((at as usize - 1, value as f32));
        }
    }
    let (width, height) = (real("width", 16.)?, real("height", 16.)?);
    if width.is_some() || height.is_some() {
        let (Some(width), Some(height)) = (width, height) else {
            return fail("a size is a width and a height");
        };
        if width < 0.05 || height < 0.05 {
            return fail("a size is at least 0.05 each way");
        }
        made.size = Some((width as f32, height as f32));
    }
    match spec.get::<Value>("path")? {
        Value::Nil => {}
        Value::Boolean(false) => made.path = Some(None),
        Value::Table(to) => {
            let at = place(to.raw_get(1)?, to.raw_get(2)?, to.raw_get(3)?)?;
            made.path = Some(Some(at.to_array()));
        }
        _ => return fail("path is { x, y, z }, or false for none"),
    }
    Ok(made)
}

pub(super) fn install(lua: &Lua, oxide: &Table, context: &Context) -> mlua::Result<()> {
    let entities: Table = oxide.raw_get("entities")?;

    let adding = context.clone();
    entities.raw_set(
        "add",
        lua.create_function(move |_, (name, spec): (String, Option<Table>)| {
            short_name(&name)?;
            let mut state = adding.state.borrow_mut();
            let full = format!("{}:{name}", state.id);
            match spec {
                None => {
                    state.content_changed |= state.content.mobs.remove(&full).is_some();
                }
                Some(spec) => {
                    let mut made = kind(&spec)?;
                    if !state.content.mobs.contains_key(&full)
                        && state.content.mobs.len() >= MAX_KINDS
                    {
                        return fail(format!("a mod adds at most {MAX_KINDS} kinds of creature"));
                    }
                    if crate::content::mob_number(&full).is_none() {
                        return fail(format!(
                            "the mods together add at most {MAX_MOBS} kinds of creature"
                        ));
                    }
                    made.name.clone_from(&full);
                    made.owner.clone_from(&state.id);
                    state.content.mobs.insert(full, made);
                    state.content_changed = true;
                }
            }
            Ok(())
        })?,
    )?;

    let spawning = context.clone();
    entities.raw_set(
        "spawn",
        lua.create_function(
            move |_, (name, x, y, z, options): (String, f64, f64, f64, Option<Table>)| {
                let at = place(x, y, z)?;
                let (mut yaw, mut data) = (0., None);
                if let Some(options) = options {
                    yaw = options.get::<Option<f64>>("yaw")?.unwrap_or(0.);
                    data = match options.get::<Value>("data")? {
                        Value::Nil => None,
                        data => {
                            let data = convert::to_json(&data)?;
                            if data.to_string().len() > MAX_CREATURE_DATA {
                                return fail(format!(
                                    "a creature's data is at most {MAX_CREATURE_DATA} bytes written out"
                                ));
                            }
                            Some(data)
                        }
                    };
                }
                if !yaw.is_finite() {
                    return fail("yaw is a number of degrees");
                }
                let name = full_name(&spawning, &name);
                if !asks(&spawning) {
                    return Ok(None);
                }
                let owner = spawning.state.borrow().id.clone();
                Ok(mod_live::with(|world| {
                    // A mod with too many of its own in the world adds no more.
                    if name.starts_with(&format!("{owner}:"))
                        && world.creatures(Some(&owner), None).len() >= MAX_CREATURES
                    {
                        return None;
                    }
                    world.spawn_creature(&name, at, yaw as f32, data)
                })
                .flatten())
            },
        )?,
    )?;

    let rows = Rc::new(Rows::made_by(lua, include_str!("creature_rows.luau"))?);
    let (mine, making) = (context.clone(), rows.clone());
    entities.raw_set(
        "mine",
        lua.create_function(move |lua, ()| {
            let owner = mine.state.borrow().id.clone();
            let found = mod_live::with(|world| world.creatures(Some(&owner), None));
            list(lua, &making, &found.unwrap_or_default())
        })?,
    )?;

    entities.raw_set(
        "near",
        lua.create_function(
            move |lua, (x0, y0, z0, x1, y1, z1): (f64, f64, f64, f64, f64, f64)| {
                let (a, b) = (place(x0, y0, z0)?, place(x1, y1, z1)?);
                let (min, max) = (a.min(b), a.max(b));
                if (max - min).max_element() > MAX_BOX {
                    return fail(format!(
                        "a box to look for creatures in is at most {MAX_BOX} blocks a side"
                    ));
                }
                let found = mod_live::with(|world| world.creatures(None, Some((min, max))));
                list(lua, &rows, &found.unwrap_or_default())
            },
        )?,
    )?;

    entities.raw_set(
        "get",
        lua.create_function(move |lua, id: f64| {
            let id = entity_id(id)?;
            match mod_live::with(|world| world.creature(id)).flatten() {
                Some(creature) => Ok(Some(row(lua, &creature)?)),
                None => Ok(None),
            }
        })?,
    )?;

    let setting = context.clone();
    entities.raw_set(
        "set",
        lua.create_function(move |_, (id, spec): (f64, Table)| {
            let id = entity_id(id)?;
            let mut made = change(&spec)?;
            if !asks(&setting) {
                return Ok(false);
            }
            Ok(mod_live::with(|world| {
                // The parts of a place or a speed left out stay as they are.
                if made.position.is_some() || made.motion.is_some() {
                    let Some(now) = world.creature(id) else {
                        return false;
                    };
                    let fill = |given: &mut Option<[f64; 3]>, now: [f64; 3]| {
                        if let Some(given) = given {
                            for (part, now) in given.iter_mut().zip(now) {
                                if part.is_nan() {
                                    *part = now;
                                }
                            }
                        }
                    };
                    fill(&mut made.position, now.position);
                    fill(&mut made.motion, now.motion);
                }
                world.change_creature(id, made)
            })
            .unwrap_or(false))
        })?,
    )?;

    let removing = context.clone();
    entities.raw_set(
        "remove",
        lua.create_function(move |_, id: f64| {
            let id = entity_id(id)?;
            if !asks(&removing) {
                return Ok(false);
            }
            Ok(mod_live::with(|world| world.remove_creature(id)).unwrap_or(false))
        })?,
    )?;

    let hurting = context.clone();
    entities.raw_set(
        "hurt",
        lua.create_function(
            move |_, (id, amount, from, player): (f64, f64, Option<Table>, Option<bool>)| {
                let id = entity_id(id)?;
                if !(amount.is_finite() && (0. ..=100_000.).contains(&amount)) {
                    return fail("a hit takes from 0 to 100000 half hearts");
                }
                let from = match from {
                    Some(at) => Some(place(at.raw_get(1)?, at.raw_get(2)?, at.raw_get(3)?)?),
                    None => None,
                };
                if !asks(&hurting) {
                    return Ok(false);
                }
                Ok(mod_live::with(|world| {
                    world.hurt_creature(id, amount as i32, from, player.unwrap_or(false))
                })
                .unwrap_or(false))
            },
        )?,
    )?;

    let player: Table = oxide.raw_get("player")?;
    let hurting = context.clone();
    player.raw_set(
        "hurt",
        lua.create_function(move |_, (amount, options): (f64, Option<Table>)| {
            if !(amount.is_finite() && (0. ..=100_000.).contains(&amount)) {
                return fail("a hit takes from 0 to 100000 half hearts");
            }
            let (mut from, mut by) = (None, None);
            if let Some(options) = options {
                let x = options.get::<Option<f64>>("x")?;
                let y = options.get::<Option<f64>>("y")?;
                let z = options.get::<Option<f64>>("z")?;
                if let (Some(x), Some(y), Some(z)) = (x, y, z) {
                    from = Some(place(x, y, z)?);
                }
                by = options
                    .get::<Option<f64>>("by")?
                    .map(entity_id)
                    .transpose()?;
            }
            if !asks(&hurting) {
                return Ok(false);
            }
            Ok(mod_live::with(|world| world.hurt_player(amount as i32, from, by)).unwrap_or(false))
        })?,
    )?;
    let healing = context.clone();
    player.raw_set(
        "heal",
        lua.create_function(move |_, amount: f64| {
            if !(amount.is_finite() && (0. ..=1000.).contains(&amount)) {
                return fail("healing gives from 0 to 1000 half hearts");
            }
            if !asks(&healing) {
                return Ok(false);
            }
            Ok(mod_live::with(|world| world.heal_player(amount as i32)).unwrap_or(false))
        })?,
    )?;
    let limiting = context.clone();
    player.raw_set(
        "set_max_health",
        lua.create_function(move |_, health: f64| {
            if !(health.is_finite() && (1. ..=200.).contains(&health)) {
                return fail("the most health is from 1 to 200 half hearts");
            }
            if !asks(&limiting) {
                return Ok(false);
            }
            Ok(mod_live::with(|world| world.set_max_health(health as i32)).unwrap_or(false))
        })?,
    )?;
    let mounting = context.clone();
    player.raw_set(
        "mount",
        lua.create_function(move |_, id: Option<f64>| {
            let id = id.map(entity_id).transpose()?;
            if !asks(&mounting) {
                return Ok(false);
            }
            Ok(mod_live::with(|world| world.mount(id)).unwrap_or(false))
        })?,
    )?;
    player.raw_set(
        "mounted",
        lua.create_function(move |_, ()| Ok(mod_live::with(|world| world.mounted()).flatten()))?,
    )?;

    let world: Table = oxide.raw_get("world")?;
    let exploding = context.clone();
    world.raw_set(
        "explode",
        lua.create_function(
            move |_, (x, y, z, size, flaming): (f64, f64, f64, f64, Option<bool>)| {
                let at = place(x, y, z)?;
                if !(size.is_finite() && (0. ..=16.).contains(&size)) {
                    return fail("an explosion's size is from 0 to 16: TNT's is 4");
                }
                if !asks(&exploding) {
                    return Ok(false);
                }
                Ok(
                    mod_live::with(|world| {
                        world.explode(at, size as f32, flaming.unwrap_or(false))
                    })
                    .unwrap_or(false),
                )
            },
        )?,
    )?;
    let striking = context.clone();
    world.raw_set(
        "strike",
        lua.create_function(move |_, (x, y, z): (f64, f64, f64)| {
            let at = place(x, y, z)?;
            if !asks(&striking) {
                return Ok(false);
            }
            let at = IVec3::new(
                at.x.floor() as i32,
                at.y.floor() as i32,
                at.z.floor() as i32,
            );
            Ok(mod_live::with(|world| world.strike(at)).unwrap_or(false))
        })?,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rows are what setting each key from outside gives (`row`, which `entities.get` gives).
    #[test]
    fn rows_are_as_those_made_one_by_one() {
        let lua = Lua::new();
        let rows = Rows::made_by(&lua, include_str!("creature_rows.luau")).unwrap();
        let creatures: Vec<Creature> = (0..40)
            .map(|n| {
                let on = |bit: i32| n >> (bit % 5) & 1 != 0;
                let real = |k: i32| (n * 31 + k) as f32 * 0.37 - 4.;
                Creature {
                    id: n * 1000 - 3,
                    name: ["a:moa", "Pig", "a:swet"][n as usize % 3].into(),
                    modded: on(0),
                    position: [1, 2, 3].map(|k| f64::from(real(k)) * 1e5),
                    motion: [4, 5, 6].map(|k| f64::from(real(k)) + 0.1),
                    yaw: real(7),
                    pitch: real(8),
                    size: (real(9), real(10)),
                    health: n - 5,
                    hurt: n + 1,
                    dying: n + 2,
                    on_ground: on(1),
                    in_water: on(2),
                    collided: on(3),
                    fire: n - 20,
                    ticks: n * 77,
                    fall: real(11),
                    target: on(4).then_some(n % 3),
                    rider: on(5).then_some(n + 7),
                    riding: on(6).then_some(n + 8),
                    flags: n as u8 * 6,
                    data: on(7).then(|| {
                        std::sync::Arc::new(serde_json::json!({ "coat": n, "list": [1, "b"] }))
                    }),
                    shown: std::array::from_fn(|k| real(12 + k as i32)),
                    has_path: on(8),
                    steering: (real(20), real(21), on(9)),
                }
            })
            .collect();
        let same: mlua::Function = lua
            .load(
                r#"local function same(a, b)
                    if type(a) ~= "table" or type(b) ~= "table" then return a == b end
                    for k, v in a do if not same(v, b[k]) then return false end end
                    for k in b do if a[k] == nil then return false end end
                    return true
                end return same"#,
            )
            .eval()
            .unwrap();
        for shown in [&creatures[..], &creatures[3..5], &[]] {
            let made = list(&lua, &rows, shown).unwrap();
            assert_eq!(made.raw_len(), shown.len());
            for (at, creature) in shown.iter().enumerate() {
                let made: Table = made.raw_get(at + 1).unwrap();
                let expected = row(&lua, creature).unwrap();
                assert!(
                    same.call::<bool>((&made, &expected)).unwrap(),
                    "{creature:?}: {made:#?}"
                );
            }
        }
    }
}
