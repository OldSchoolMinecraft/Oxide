//! The rows of `oxide.entities.list`. They are asked for each frame, and a world may hold
//! thousands of entities: their numbers go into the VM in one buffer, and a script of the
//! client's own makes the tables there (`entity_rows.luau`).

use std::cell::RefCell;

use mlua::{Buffer, Function, IntoLuaMulti, Lua, Table};

use crate::modding::mod_events::{ENTITY_KINDS, EntityView};

const INVISIBLE: u32 = 1;
const POSED: u32 = 4;
const SHOWN: u32 = 8;
/// The name's number is what the flags have more than these.
const NAME: u32 = 16;

/// Rows made in the VM from numbers packed here: `F` 64-bit floats and more a row, and beside
/// them the names, each of which is given once.
pub(super) struct Rows {
    make: Function,
    /// Used again by the next list where that fits in it.
    buffer: RefCell<Option<Buffer>>,
    packed: RefCell<Vec<u8>>,
}

impl Rows {
    /// What `entities.list` gives.
    pub fn new(lua: &Lua) -> mlua::Result<Self> {
        Self::made_by(lua, include_str!("entity_rows.luau"))
    }

    /// Those the client's script `source` makes.
    pub fn made_by(lua: &Lua, source: &str) -> mlua::Result<Self> {
        let chunk = lua.load(source).set_name("=oxide entities");
        Ok(Self {
            make: chunk.call(ENTITY_KINDS.to_vec())?,
            buffer: RefCell::default(),
            packed: RefCell::default(),
        })
    }

    pub fn list<'a>(
        &self,
        lua: &Lua,
        entities: impl Iterator<Item = &'a EntityView>,
    ) -> mlua::Result<Table> {
        self.rows(lua, entities, (), pack)
    }

    /// A row for each of `things`, whose numbers `pack` adds to what it is given. `beside` goes
    /// to the script as it is.
    pub fn rows<'a, T: 'a>(
        &self,
        lua: &Lua,
        things: impl Iterator<Item = &'a T>,
        beside: impl IntoLuaMulti,
        pack: impl Fn(&mut Vec<u8>, &mut Names<'a>, &'a T),
    ) -> mlua::Result<Table> {
        let mut packed = self.packed.borrow_mut();
        packed.clear();
        let mut names = Names::default();
        let mut count = 0;
        for thing in things {
            count += 1;
            pack(&mut packed, &mut names, thing);
        }
        if count == 0 {
            return lua.create_table();
        }
        let mut held = self.buffer.borrow_mut();
        let buffer = match held.take().filter(|buffer| buffer.len() >= packed.len()) {
            Some(buffer) => {
                buffer.write_bytes(0, &packed);
                buffer
            }
            None => {
                // Room for some more, so that one more entity is not another buffer.
                let room = packed.len().next_power_of_two();
                packed.resize(room, 0);
                lua.create_buffer(&*packed)?
            }
        };
        let mut all = (&buffer, count, names.0).into_lua_multi(lua)?;
        all.extend(beside.into_lua_multi(lua)?);
        let list = self.make.call(all);
        *held = Some(buffer);
        list
    }
}

/// The names in a list of rows: few, and each on many of them.
#[derive(Default)]
pub(super) struct Names<'a>(Vec<&'a str>);

impl<'a> Names<'a> {
    /// The number of `name` among them, from 1; 0 for none.
    pub fn number(&mut self, name: &'a str) -> u32 {
        if name.is_empty() {
            return 0;
        }
        let at = self.0.iter().position(|held| *held == name);
        at.unwrap_or_else(|| {
            self.0.push(name);
            self.0.len() - 1
        }) as u32
            + 1
    }
}

fn pack<'a>(into: &mut Vec<u8>, names: &mut Names<'a>, entity: &'a EntityView) {
    let mut put = |number: f64| into.extend_from_slice(&number.to_le_bytes());
    let kind = ENTITY_KINDS.iter().position(|kind| *kind == entity.kind);
    let shown = entity.pose.is_some() && entity.kind == "mod";
    let flags = [
        (INVISIBLE, entity.invisible),
        (POSED, entity.pose.is_some()),
        (SHOWN, shown),
    ];
    let flags = flags.iter().filter(|(_, on)| *on).map(|(flag, _)| flag);
    put(f64::from(entity.id));
    put(kind.map_or(0., |at| (at + 1) as f64));
    put(f64::from(entity.species));
    entity.position.into_iter().for_each(&mut put);
    put(f64::from(entity.yaw));
    put(f64::from(
        flags.sum::<u32>() + NAME * names.number(&entity.name),
    ));
    let Some(pose) = &entity.pose else {
        return;
    };
    for number in [
        pose.body_yaw,
        pose.head_turn,
        pose.pitch,
        pose.limb_phase,
        pose.limb_amount,
    ] {
        put(f64::from(number));
    }
    put(f64::from(pose.hurt));
    put(pose.death.map_or(-1., f64::from));
    put(f64::from(pose.health));
    put(f64::from(pose.flags));
    put(f64::from(u8::from(pose.burning)));
    put(f64::from(pose.partial));
    if shown {
        for number in pose.shown.0.into_iter().chain(pose.shown.1) {
            put(f64::from(number));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modding::mod_events::PoseView;

    /// The rows are what setting each key from outside gives (`world::entity_row`, which the
    /// `entity_added` event has its row from).
    #[test]
    fn rows_are_as_those_made_one_by_one() {
        let lua = Lua::new();
        let rows = Rows::new(&lua).unwrap();
        let mut entities = Vec::new();
        for (id, kind) in ENTITY_KINDS.into_iter().enumerate() {
            for posed in [false, true] {
                let odd = id % 2 == 1;
                entities.push(EntityView {
                    id: id as i32 * 1000 - 3,
                    kind,
                    species: if odd { 50 } else { 0 },
                    name: if odd == posed {
                        "Alex".into()
                    } else {
                        String::new()
                    },
                    position: [id as f64 + 0.25, -64.5, 3e7],
                    yaw: -45.3,
                    invisible: odd,
                    pose: posed.then(|| PoseView {
                        body_yaw: 12.7,
                        head_turn: -3.1,
                        pitch: 0.3,
                        limb_phase: 100.1,
                        limb_amount: 0.7,
                        hurt: 9,
                        death: odd.then_some(id as u8),
                        health: 20,
                        flags: 255,
                        burning: odd,
                        partial: 0.33,
                        shown: (std::array::from_fn(|at| at as f32 * 1.1), [2.; 8]),
                    }),
                });
            }
        }
        let same: Function = lua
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
        // Twice, the second in the first's buffer; then more than it holds.
        for round in 0..3 {
            let shown = &entities[..if round == 1 { 3 } else { entities.len() }];
            let list = rows.list(&lua, shown.iter()).unwrap();
            assert_eq!(list.raw_len(), shown.len());
            for (at, entity) in shown.iter().enumerate() {
                let row: Table = list.raw_get(at + 1).unwrap();
                let expected = super::super::world::entity_row(&lua, entity).unwrap();
                assert!(
                    same.call::<bool>((&row, &expected)).unwrap(),
                    "{entity:?}: {row:#?}"
                );
            }
        }
        assert_eq!(rows.list(&lua, [].iter()).unwrap().raw_len(), 0);
    }
}
