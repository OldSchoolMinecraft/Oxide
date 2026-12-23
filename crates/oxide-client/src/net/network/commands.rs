//! SinglePlayerCommands' commands in native singleplayer (PlayerHelper.processCommand and
//! processCommands), acting on the session's world and inventory. Multiplayer chat goes to
//! the server instead, as SPC left it.

use super::*;
use crate::commands::{
    Effect, MAX_COUNT, NPC_NOT_FOUND, PARAM, PARSE, Spc, add_to_inventory, eye_offset, java_split,
    rest, time_line, two_places,
};
use crate::inventory::ItemStack;

/// Macros running macros stop here, where SPC overflowed its stack.
const DEPTH: u8 = 16;

impl Session {
    /// EntityPlayerSP.sendChatMessage in singleplayer: PlayerHelper.processCommand. What it
    /// needs outside the world comes back.
    pub fn command(&mut self, spc: &mut Spc, input: &str) -> Vec<Effect> {
        let mut effects = Vec::new();
        self.command_at(spc, input, &mut effects, 0);
        // A teleport reaches the player now, before the client's own pose goes back into the
        // world.
        self.show_entities();
        effects
    }

    fn command_at(&mut self, spc: &mut Spc, input: &str, effects: &mut Vec<Effect>, depth: u8) {
        if !self.is_local() || input.is_empty() || depth > DEPTH {
            return;
        }
        if spc.settings.disable_commands {
            spc.say("Nice try, but you disabled your commands in this world.");
            return;
        }
        let output = spc.settings.output;
        let mut line = spc.expand(input);
        // "@" runs a command without its output, "/" is optional.
        let silent = line.starts_with('@');
        if silent {
            line.remove(0);
            spc.settings.output = false;
        }
        let slash = line.starts_with('/');
        if slash {
            line.remove(0);
        }
        let split = java_split(&line);
        let command = spc.command(split[0]);
        if command != Some("repeat") {
            spc.settings.last_command = input.to_owned();
        }
        match command {
            Some(command) => self.run(spc, command, &split, &line, effects, depth),
            None => {
                let shown = if slash { "/" } else { "" };
                spc.error(&format!("Command not found - {shown}{}", split[0]));
            }
        }
        if silent {
            spc.settings.output = output;
            spc.save_settings();
        }
    }

    fn run(
        &mut self,
        spc: &mut Spc,
        command: &'static str,
        split: &[&str],
        line: &str,
        effects: &mut Vec<Effect>,
        depth: u8,
    ) {
        if spc.run_own(command, split, line) {
            return;
        }
        // Where the player is, posY at the eyes, and where it looks.
        let Some((eyes, yaw)) = self
            .local
            .as_ref()
            .map(|w| (w.eye_position(), w.player.yaw))
        else {
            return;
        };
        let position = |p: DVec3| {
            format!(
                "({},{},{})",
                two_places(p.x),
                two_places(p.y),
                // PlayerHelper.positionAsString shows posZ one more than it is.
                two_places(p.z + 1.)
            )
        };
        let all = split.get(1).is_some_and(|s| s.eq_ignore_ascii_case("all"));
        let range = |small: f64, large: f64| if all { large } else { small };
        let selected = 36 + usize::from(self.inventory.selected);
        match command {
            "give" | "item" | "i" => {
                if split.len() < 2 {
                    spc.error(PARAM);
                } else if let Some(stack) = spc.item_stack(&split[1..]) {
                    self.give(spc, stack);
                } else {
                    spc.error("Could not find specified item.");
                }
            }
            "itemstack" => {
                if split.len() < 2 {
                    spc.error(PARAM);
                } else if let Some(stack) = spc.item_stack(&split[1..]) {
                    let full = ItemStack {
                        count: crate::registry::max_stack(stack.id),
                        ..stack
                    };
                    for _ in 0..stack.count {
                        self.give(spc, full);
                    }
                } else {
                    spc.error("Could not find specified item.");
                }
            }
            "tele" | "t" => {
                if split.len() < 4 {
                    spc.error(PARAM);
                    return;
                }
                let parsed: Option<Vec<f64>> = split[1..4].iter().map(|s| s.parse().ok()).collect();
                let Some(p) = parsed else {
                    spc.error(PARSE);
                    return;
                };
                spc.settings.previous = eyes;
                self.teleport(DVec3::new(p[0], p[1], p[2]), false);
            }
            "pos" | "p" => spc.say(&format!("Current Position: {}", position(eyes))),
            "setspawn" => {
                let spawn = if split.len() == 1 {
                    eyes.as_ivec3()
                } else if split.len() != 4 {
                    spc.error(PARAM);
                    return;
                } else {
                    let parsed: Option<Vec<i32>> = split[1..4]
                        .iter()
                        .map(|s| s.parse::<f64>().ok().map(|v| v as i32))
                        .collect();
                    let Some(p) = parsed else {
                        spc.error(PARSE);
                        return;
                    };
                    IVec3::new(p[0], p[1], p[2])
                };
                self.with_world(|_, world| world.set_spawn_point(spawn));
                self.spawn_point = spawn;
                spc.say(&format!(
                    "Spawn set at ({},{},{})",
                    spawn.x, spawn.y, spawn.z
                ));
            }
            "set" | "s" => {
                if split.len() < 2 {
                    spc.error(PARAM);
                    return;
                }
                // SPC cut the line at a fixed place, which only suited "set".
                let name = rest(line);
                spc.waypoints.insert(name.clone(), eyes.to_array());
                spc.save_waypoints();
                spc.say(&format!("Waypoint \"{name}\" set at: {}", position(eyes)));
            }
            "goto" => {
                if split.len() < 2 {
                    spc.error(PARAM);
                    return;
                }
                let name = rest(line);
                let Some(&to) = spc.waypoints.get(&name) else {
                    spc.error("Could not find specified waypoint.");
                    return;
                };
                spc.settings.previous = eyes;
                let to = DVec3::from_array(to);
                self.teleport(to, false);
                spc.say(&format!(
                    "Moved from: {} to: {}",
                    position(eyes),
                    position(to)
                ));
            }
            "home" => {
                spc.settings.previous = eyes;
                self.with_world(|_, world| world.go_home());
            }
            "return" => {
                let to = spc.settings.previous;
                if to.y <= 0. {
                    return;
                }
                spc.settings.previous = eyes;
                self.teleport(to, false);
                spc.save_settings();
            }
            "jump" => {
                let landing = self.with_world(|_, world| {
                    let hit = world.look_point(1024.)?;
                    let terrain = &world.terrain;
                    let air = |x: i32, y: i32, z: i32| {
                        terrain.block(IVec3::new(x, y, z)) == crate::block::AIR
                    };
                    let (mut x, mut y, mut z) = (
                        hit.x.floor() as i32,
                        hit.y.floor() as i32,
                        hit.z.floor() as i32,
                    );
                    // SPC's guess at the block hit from the side facing the player.
                    if hit.x % f64::from(x) == 0. && eyes.x > hit.x {
                        x -= 1;
                    } else if hit.z % f64::from(z) == 0. && eyes.z > hit.z {
                        z -= 1;
                    }
                    while y < 128 && !(air(x, y, z) && air(x, y + 1, z)) {
                        y += 1;
                    }
                    let under = eyes.floor().as_ivec3() - IVec3::Y;
                    if air(under.x, under.y, under.z) {
                        while y > 0 && air(x, y - 1, z) {
                            y -= 1;
                        }
                    }
                    // setPosition with posY at the top of a standing player.
                    Some(DVec3::new(
                        f64::from(x) + 0.5,
                        f64::from(y as f32 + 1.8),
                        f64::from(z) + 0.5,
                    ))
                });
                match landing.flatten() {
                    Some(to) => self.teleport(to, false),
                    None => spc.error("Unknown problem"),
                }
            }
            "ascend" | "descend" => {
                let up = command == "ascend";
                spc.settings.previous = eyes;
                let found = self.with_world(|_, world| {
                    let mut y = eyes.y;
                    if up && y < 0. {
                        y = 0.;
                    } else if !up && y > 130. {
                        y = 130.;
                    }
                    let mut inside = false;
                    while (0. ..=130.).contains(&y) {
                        let at = DVec3::new(eyes.x, y, eyes.z);
                        if world.player_fits(at) {
                            if inside && (up || !world.player_fits(at - DVec3::Y)) {
                                return Some(at);
                            }
                        } else {
                            inside = true;
                        }
                        y += if up { 1. } else { -1. };
                    }
                    None
                });
                // The motion stops and the view levels whether or not a platform was found.
                self.teleport(found.flatten().unwrap_or(eyes), true);
            }
            "kill" => {
                self.with_world(|_, world| world.kill_player());
            }
            "health" => {
                if split.len() < 2 {
                    spc.error(PARAM);
                    return;
                }
                let health = match split[1].to_lowercase().as_str() {
                    "max" => 20,
                    "min" => 1,
                    "infinite" | "inf" => i16::MAX,
                    _ => {
                        spc.error(&format!("Invalid health command: {}", split[1]));
                        return;
                    }
                };
                self.with_world(|_, world| world.set_health(health));
                spc.say(&format!("Health set at {} ({health})", split[1]));
            }
            "heal" => {
                if split.len() < 2 {
                    spc.error(PARAM);
                    return;
                }
                let Ok(amount) = split[1].parse::<i32>() else {
                    spc.error(PARSE);
                    return;
                };
                self.with_world(|_, world| world.heal_by(amount));
                spc.say("Player healed");
            }
            // Release 1.3's CommandXP.
            "xp" => {
                if split.len() < 2 {
                    spc.error(PARAM);
                    return;
                }
                let Ok(amount) = split[1].parse::<i32>() else {
                    spc.error(PARSE);
                    return;
                };
                if self.with_world(|_, world| world.give_experience(amount)) == Some(true) {
                    spc.say(&format!("Given {} experience", amount.clamp(0, 100_000)));
                } else {
                    spc.error("This world's rules have no experience.");
                }
            }
            "time" => self.time_command(spc, split, line),
            // Release 1.6.4's CommandGameMode, by name, first letter or number.
            "gamemode" => {
                let creative = match split.get(1).map(|mode| mode.to_ascii_lowercase()) {
                    None => !self.creative(),
                    Some(mode) => match mode.as_str() {
                        "survival" | "s" | "0" => false,
                        "creative" | "c" | "1" => true,
                        _ => {
                            spc.error("Unknown game mode. Use survival or creative.");
                            return;
                        }
                    },
                };
                self.set_creative(creative);
                spc.say(if creative {
                    "Your game mode has been updated to Creative Mode"
                } else {
                    "Your game mode has been updated to Survival Mode"
                });
            }
            "diff" | "difficulty" => {
                if split.len() < 2 {
                    spc.error(PARAM);
                } else if let Ok(v) = split[1].parse::<i32>() {
                    effects.push(Effect::Difficulty(v.clamp(0, 3) as u8));
                } else {
                    spc.error(PARSE);
                }
            }
            "weather" => {
                if split.len() < 2 {
                    spc.error(PARAM);
                    return;
                }
                let which = split[1].to_lowercase();
                let message = self.with_world(|_, world| {
                    let w = &mut world.weather;
                    match which.as_str() {
                        "rain" => {
                            w.raining = !w.raining;
                            Some(format!(
                                "Rain has been turned {}",
                                if w.raining { "on" } else { "off" }
                            ))
                        }
                        "thunder" => {
                            let on = !w.thundering;
                            (w.thundering, w.raining) = (on, on);
                            Some(format!(
                                "Thunder has been turned {}",
                                if on { "on" } else { "off" }
                            ))
                        }
                        "sun" => {
                            (w.thundering, w.raining) = (false, false);
                            Some(String::new())
                        }
                        _ => None,
                    }
                });
                match message.flatten() {
                    Some(m) if m.is_empty() => {}
                    Some(m) => spc.say(&m),
                    None => spc.error(&format!("Unknown weather command: {}", split[1])),
                }
            }
            "explode" => {
                let size = split
                    .get(1)
                    .and_then(|s| s.parse::<i32>().ok())
                    .unwrap_or(4) as f32;
                self.with_world(|_, world| world.explode_at_player(size));
            }
            "ext" | "extinguish" => {
                let size = range(16., 128.) as i32;
                self.with_world(|_, world| world.extinguish(size));
                spc.say("Fire extinguished");
            }
            "defuse" => {
                let size = range(16., 1024.);
                self.with_world(|_, world| world.defuse(size));
            }
            "removedrops" => {
                let size = range(16., 1024.);
                self.with_world(|_, world| world.remove_drops(size));
            }
            "killnpc" => {
                use crate::local_world::Npcs;
                let (size, which, message) = match split.get(1).map(|s| s.to_lowercase()) {
                    Some(s) if s == "all" => (1024., Npcs::Living, "All NPCs are now dead."),
                    Some(s) if s == "animal" => (1024., Npcs::Animals, "All animals are now dead."),
                    Some(s) if s == "monster" => {
                        (1024., Npcs::Monsters, "All monsters are now dead.")
                    }
                    _ => (16., Npcs::Living, "Nearby NPCs are now dead."),
                };
                self.with_world(|_, world| world.kill_npcs(size, which));
                spc.say(message);
            }
            "killall" => {
                use crate::local_world::Class;
                let class = match split.get(1) {
                    None => Class::Entity,
                    Some(name) => match Class::named(name) {
                        Some(class) => class,
                        None => {
                            spc.error(&format!("Invalid mob: {name}"));
                            return;
                        }
                    },
                };
                let killed = self
                    .with_world(|_, world| world.kill_all(class))
                    .unwrap_or(0);
                let what = split.get(1).copied().unwrap_or("entities");
                spc.say(&format!("Killed {killed} {what}"));
            }
            "spawn" => self.spawn_command(spc, split, eyes, yaw),
            "platform" => {
                self.with_world(|_, world| world.platform());
            }
            "biome" => {
                if let Some(name) = self.with_world(|_, world| world.biome_name()) {
                    spc.say(&format!("Current Biome: {name}"));
                }
            }
            "itemname" => match self.inventory.slots[selected] {
                None => spc.say("No item currently selected."),
                Some(stack) => {
                    let name = spc
                        .item_name(stack.id)
                        .filter(|n| !n.is_empty())
                        .unwrap_or("Unknown")
                        .to_owned();
                    let damage = if crate::registry::max_damage(stack.id) == 0 && stack.damage > 0 {
                        format!(":{}", stack.damage)
                    } else {
                        String::new()
                    };
                    spc.say(&format!("{name} ({}{damage})", stack.id));
                }
            },
            "repair" => {
                self.edit_slots(|slots| {
                    let repair = |slot: &mut Option<ItemStack>| {
                        if let Some(s) = slot
                            && crate::registry::max_damage(s.id) > 0
                        {
                            s.damage = 0;
                        }
                    };
                    if all {
                        slots[5..45].iter_mut().for_each(repair);
                    } else {
                        repair(&mut slots[selected]);
                    }
                });
            }
            "refill" => {
                self.edit_slots(|slots| {
                    let refill = |slot: &mut Option<ItemStack>| {
                        if let Some(s) = slot {
                            s.count = crate::registry::max_stack(s.id);
                        }
                    };
                    if all {
                        slots[5..45].iter_mut().for_each(refill);
                    } else {
                        refill(&mut slots[selected]);
                    }
                });
            }
            "destroy" => {
                self.edit_slots(|slots| {
                    if all {
                        slots[5..45].fill(None);
                    } else {
                        slots[selected] = None;
                    }
                });
            }
            "dupe" | "duplicate" => {
                let slots = self.inventory.slots;
                if all {
                    // The main inventory from the hotbar, then the armour from the boots.
                    let order = (36..45).chain(9..36).chain((5..9).rev());
                    for stack in order.filter_map(|i| slots[i]) {
                        self.give(spc, stack);
                    }
                    return;
                }
                let Some(held) = slots[selected] else {
                    return;
                };
                let copies = match split.get(1) {
                    None => 1,
                    Some(n) => match n.parse::<i32>() {
                        Ok(n) => n.clamp(0, 256),
                        Err(_) => {
                            spc.error(PARSE);
                            return;
                        }
                    },
                };
                for _ in 0..copies {
                    self.give(spc, held);
                }
            }
            "stackcombine" => self.edit_slots(|slots| {
                let order: Vec<usize> = (36..45).chain(9..36).collect();
                for (n, &i) in order.iter().enumerate() {
                    for &j in &order[n + 1..] {
                        if let (Some(a), Some(b)) = (slots[i], slots[j])
                            && a.id == b.id
                            && a.damage == b.damage
                        {
                            let moved = b.count.min(MAX_COUNT.saturating_sub(a.count));
                            slots[i] = Some(ItemStack {
                                count: a.count + moved,
                                ..a
                            });
                            slots[j] = (b.count > moved).then_some(ItemStack {
                                count: b.count - moved,
                                ..b
                            });
                        }
                    }
                }
            }),
            "superheat" => {
                self.edit_slots(|slots| {
                    let smelt = |slot: &mut Option<ItemStack>| {
                        if let Some(s) = slot
                            && let Some(out) = crate::registry::smelted(s.id)
                        {
                            *s = ItemStack {
                                count: s.count,
                                ..out
                            };
                        }
                    };
                    if all {
                        (36..45).chain(9..36).for_each(|i| smelt(&mut slots[i]));
                    } else {
                        smelt(&mut slots[selected]);
                    }
                });
            }
            "helmet" => match spc.item_stack(&split[1..]) {
                Some(stack) => self.edit_slots(|slots| slots[5] = Some(stack)),
                None => spc.error("Invalid item."),
            },
            "repeat" => {
                let last = spc.settings.last_command.clone();
                if last.is_empty() {
                    spc.error("Previous command cannot be repeated.");
                } else {
                    self.command_at(spc, &last, effects, depth + 1);
                }
            }
            "macro" => self.macro_command(spc, split, effects, depth),
            _ => {}
        }
    }

    /// setPosition with posY at `eyes`: the session's movement follows. `level` also turns
    /// the view level, as ascend and descend do.
    fn teleport(&mut self, eyes: DVec3, level: bool) {
        self.with_world(|_, world| {
            if level {
                world.player.pitch = 0.;
            }
            world.put_player(eyes - DVec3::Y * eye_offset());
            world.knocked = Some(DVec3::ZERO);
        });
    }

    fn edit_slots(&mut self, edit: impl FnOnce(&mut [Option<ItemStack>; 45])) {
        let mut slots = self.inventory.slots;
        edit(&mut slots);
        self.inventory.set_player_slots(slots);
    }

    /// PlayerHelper.givePlayerItem: into the inventory unless toggledropgive is off, and
    /// what doesn't go in dropped as the player throws.
    fn give(&mut self, spc: &Spc, mut stack: ItemStack) {
        if stack.count == 0 {
            return;
        }
        let mut slots = self.inventory.slots;
        let placed = spc.settings.drop_give
            && add_to_inventory(&mut slots, &mut stack, spc.settings.limit_stack);
        self.inventory.set_player_slots(slots);
        if !placed && stack.count > 0 {
            self.with_world(|session, world| {
                world.player.slots = session.inventory.slots;
                world.throw(stack);
            });
        }
    }

    fn time_command(&mut self, spc: &mut Spc, split: &[&str], line: &str) {
        let Some(time) = self.local.as_ref().map(|w| w.time) else {
            return;
        };
        let trimmed = line.trim();
        if trimmed.len() == 4 || trimmed.len() == 8 && trimmed.starts_with("time get") {
            spc.say(&time_line(time));
            return;
        }
        let set = |session: &mut Self, spc: &mut Spc, to: i64| {
            session.with_world(|_, world| world.time = to);
            spc.say(&time_line(to));
        };
        let [minute, hour, day] = crate::commands::clock(time);
        if split.len() > 2 {
            if split[1].eq_ignore_ascii_case("speed") {
                match split[2].parse::<i32>() {
                    Ok(n) => {
                        spc.settings.time_speed = n.saturating_sub(1);
                        spc.say(&format!("The speed of time set to {}x normal.", split[2]));
                    }
                    Err(_) if split[2].eq_ignore_ascii_case("reset") => {
                        spc.settings.time_speed = crate::commands::Settings::default().time_speed;
                        spc.say("The speed of time was reset to default.");
                    }
                    Err(_) => {}
                }
                spc.save_settings();
                return;
            }
            let unit = match split[2].to_lowercase().as_str() {
                "day" => 2,
                "hour" => 1,
                "minute" => 0,
                _ => {
                    spc.error(&format!("Invalid time command: {}", split[2]));
                    return;
                }
            };
            if split[1].eq_ignore_ascii_case("get") {
                let value = [minute, hour, day][unit];
                spc.say(&format!("{}: {value}", split[2].to_uppercase()));
            } else if split[1].eq_ignore_ascii_case("set") && split.len() > 3 {
                let Ok(value) = split[3].parse::<i32>() else {
                    spc.error(PARSE);
                    return;
                };
                if value < 0 {
                    return;
                }
                let (day, hour, minutes) = (i64::from(day), i64::from(hour), f64::from(minute));
                let to = match unit {
                    0 => day * 24000 + hour * 1000 + (f64::from(value % 60) / 60. * 1000.) as i64,
                    1 => {
                        ((day * 24000 + i64::from(value % 24 * 1000)) as f64
                            + minutes / 60. * 1000.) as i64
                    }
                    _ => {
                        ((i64::from(value) * 24000 + hour * 1000) as f64 + minutes / 60. * 1000.)
                            as i64
                    }
                };
                set(self, spc, to);
            }
        } else if split.len() == 2 {
            let day = i64::from(day);
            if split[1].eq_ignore_ascii_case("day") {
                set(self, spc, (day + 1) * 24000);
            } else if split[1].eq_ignore_ascii_case("night") {
                set(self, spc, day * 24000 + 13000);
            }
        }
    }

    fn spawn_command(&mut self, spc: &mut Spc, split: &[&str], eyes: DVec3, yaw: f32) {
        use crate::local_world::Class;
        if split.len() < 2 {
            spc.error(PARAM);
            return;
        }
        if split[1].eq_ignore_ascii_case("list") {
            let list: String = Class::spawnable()
                .map(|(name, id, _)| format!("{name} ({id}), "))
                .collect();
            spc.say(&list);
            return;
        }
        let count = split
            .get(2)
            .and_then(|n| n.parse::<i32>().ok())
            .unwrap_or(1);
        let random = split[1].eq_ignore_ascii_case("random") || split[1].eq_ignore_ascii_case("r");
        let class = match split[1].parse::<i32>() {
            Ok(id) => Class::by_id(id),
            Err(_) => Class::named(split[1]),
        };
        let species = match class {
            Some(Class::Species(s)) => Some(s),
            _ if random => None,
            _ => {
                spc.error(NPC_NOT_FOUND);
                return;
            }
        };
        let kinds: Vec<_> = Class::spawnable().map(|(_, _, s)| s).collect();
        for _ in 0..count.max(0) {
            let species = species.unwrap_or_else(|| kinds[spc.roll(kinds.len() as u32)]);
            let feet = DVec3::new(
                eyes.x + spc.roll(5) as f64,
                eyes.y,
                eyes.z + spc.roll(5) as f64,
            );
            self.with_world(|_, world| world.spawn_mob(species, feet, yaw));
        }
    }

    fn macro_command(
        &mut self,
        spc: &mut Spc,
        split: &[&str],
        effects: &mut Vec<Effect>,
        depth: u8,
    ) {
        if split.len() < 2 {
            spc.error(PARAM);
            return;
        }
        let dir = spc.macros();
        if !dir.is_dir() {
            spc.error("Macro directory could not be found.");
            return;
        }
        let sub = split[1].to_lowercase();
        match sub.as_str() {
            "list" => {
                let mut names: Vec<String> = std::fs::read_dir(&dir)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter_map(|e| {
                        let name = e.file_name().to_string_lossy().into_owned();
                        name.strip_suffix(".txt").map(str::to_owned)
                    })
                    .collect();
                names.sort();
                if names.is_empty() {
                    spc.say("No macros found.");
                } else {
                    let list: String = names.iter().map(|n| format!("{n}, ")).collect();
                    spc.say("Installed Macros:");
                    spc.say(&list);
                }
            }
            // These opened the file or folder in the desktop's own programs.
            "create" | "edit" | "folder" | "dir" => {
                spc.error("Your operating system does not support this function.")
            }
            "engine" => spc.error("Specified language engine could not be loaded."),
            "delete" => {
                if split.len() < 3 {
                    spc.error(PARAM);
                    return;
                }
                let name = crate::commands::join(&split[2..]);
                let file = dir.join(format!("{name}.txt"));
                if file.is_file() && std::fs::remove_file(&file).is_ok() {
                    spc.say("Macro successfully deleted");
                } else {
                    spc.error(&format!("Could not delete specified macro {name}"));
                }
            }
            _ => {
                let mut file = dir.join(format!("{}.txt", split[1]));
                if !file.exists() {
                    file = std::path::PathBuf::from(split[1]);
                }
                let Some(text) = file
                    .is_file()
                    .then(|| std::fs::read_to_string(&file).ok())
                    .flatten()
                else {
                    spc.error("Could not find specified file.");
                    return;
                };
                for line in text.lines() {
                    let mut line = line.to_owned();
                    // $_0 is the macro's own name, then its arguments.
                    for (n, arg) in split[1..].iter().enumerate() {
                        line = line.replace(&format!("$_{n}"), arg);
                    }
                    self.command_at(spc, &strip_arguments(&line), effects, depth + 1);
                }
                spc.settings.last_command = crate::commands::join(split);
                spc.say("Macro finished processing.");
            }
        }
    }
}

/// `replaceAll("\\$_[0-9]+", "")`: the arguments a macro wasn't given.
fn strip_arguments(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(at) = rest.find("$_") {
        out.push_str(&rest[..at]);
        let after = &rest[at + 2..];
        let digits = after.len() - after.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        if digits == 0 {
            out.push_str("$_");
        }
        rest = &after[digits..];
    }
    out.push_str(rest);
    out
}
