//! SinglePlayerCommands 2.11 (SPC) in native singleplayer: its settings, aliases, key
//! bindings, renamed commands, waypoints and item names, and its table of commands. The
//! session runs the commands on the world (`net/network/commands.rs`); the app connects chat,
//! keys and the player's movement (`app/commands.rs`).
use crate::{biome::JavaRandom, inventory::ItemStack, nbt::Tag};
use glam::DVec3;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

pub const PARAM: &str = "Invalid number of parameters.";
pub const PARSE: &str = "Could not parse input.";
pub const NPC_NOT_FOUND: &str = "The specified NPC was not found.";
/// EntityPlayerSP.initPlayerHelper's line on the first singleplayer world of a run.
pub const STARTUP_LINE: &str = "§8Single Player Commands (2.11) - http://bit.ly/spcmod";
const COLOURS: &str = "0123456789abcdef";
/// The most a stack holds here: what a save's signed Count byte keeps.
pub const MAX_COUNT: u8 = 127;
/// Entity.yOffset for the player: SPC's positions are posY, the eyes.
pub fn eye_offset() -> f64 {
    f64::from(1.62_f32)
}

/// PlayerHelper.CMDS for the commands Oxide runs: name, description, syntax and example.
pub const COMMANDS: &[(&str, &str, &str, &str)] = &[
    (
        "alias",
        "Create an alias for a command",
        "<list|<ALIAS> {VALUE}>",
        "example msg hello world",
    ),
    ("ascend", "Ascends the player to the platform above", "", ""),
    ("biome", "Gets the current biome name", "", ""),
    (
        "bind",
        "Binds a keyboard key to a command",
        "<KEYNAME> <COMMAND>",
        "e /cannon 5",
    ),
    (
        "bindid",
        "Binds a command to a keyboard key using the key id",
        "<ID> <COMMAND> {ARGS}",
        "22 /cannon 5",
    ),
    ("clear", "Clears the chat console.", "", ""),
    ("damage", "Turns damage on/off", "", ""),
    (
        "defuse",
        "Defuses nearby TNT which has been primed",
        "[all]",
        "all",
    ),
    (
        "descend",
        "Descends the player to the next platform below",
        "",
        "",
    ),
    ("destroy", "Destroys the selected itemstack.", "[all]", ""),
    (
        "diff",
        "Sets the difficulty of the game. Valid values 0-3",
        "<VALUE>",
        "3",
    ),
    (
        "difficulty",
        "Sets the difficulty of the game. Valid values 0-3",
        "<VALUE>",
        "3",
    ),
    ("drops", "Turn block drops on or off.", "", ""),
    ("dupe", "Duplicates the selected itemstack.", "[all]", "all"),
    (
        "duplicate",
        "Duplicates the selected itemstack.",
        "[all]",
        "all",
    ),
    (
        "explode",
        "Creates an explosion at the players current location.",
        "<SIZE>",
        "10",
    ),
    ("ext", "Extinguishes fires nearby", "[all]", "all"),
    ("extinguish", "Extinguishes fires nearby", "[all]", "all"),
    ("falldamage", "Turns fall damage onoff", "", ""),
    ("firedamage", "Turns fire damage onoff", "", ""),
    (
        "fly",
        "Allows the player to fly. See /flymode for alternative flying modes",
        "[SPEED]",
        "5",
    ),
    (
        "flymode",
        "Allows the player to fly using a standard fly mechanism.",
        "standard",
        "standard",
    ),
    ("freeze", "Toggles mobs to be frozen.", "", ""),
    // Not SinglePlayerCommands': release 1.6.4's own command, for Oxide's Creative mode.
    (
        "gamemode",
        "Sets the game mode: survival or creative. Without a mode, switches to the other.",
        "[survival|creative|0|1]",
        "creative",
    ),
    ("give", GIVE, GIVE_SYNTAX, "1"),
    ("goto", "Goto a waypoint", "<NAME>", "example"),
    ("h", "Brings up a help message", "[COMMAND]", "give"),
    (
        "heal",
        "Heals a player the specified number of points",
        "<HEALTH>",
        "10",
    ),
    (
        "health",
        "Sets the health of a player to pre-defined figures",
        "<MIN|MAX|INFINITE>",
        "max",
    ),
    ("help", "Brings up a help message", "[COMMAND]", "give"),
    (
        "helmet",
        "Specifies the helmet the player wears",
        "[ITEM] [QTY] [DAMAGE]",
        "10 1 1",
    ),
    ("home", "Teleport to spawn point", "", ""),
    ("i", GIVE, GIVE_SYNTAX, "1"),
    ("infiniteitems", "Gives the player infinite items.", "", ""),
    (
        "instantkill",
        "Allows the player to kill enemies in one hit.",
        "",
        "",
    ),
    ("item", GIVE, GIVE_SYNTAX, "1"),
    (
        "itemname",
        "Discover the itemname and ID of your currently selected item.",
        "",
        "",
    ),
    (
        "itemstack",
        "Gives the player the specified number of itemstacks",
        "<ID> [QTY] [DAMAGE]",
        "1 10 0",
    ),
    (
        "jump",
        "Moves you from where you are to where your mouse is pointing",
        "",
        "",
    ),
    (
        "keepitems",
        "Allows the player to keep items on death.",
        "",
        "",
    ),
    ("kill", "Kills the current player", "", ""),
    (
        "killall",
        "Kills all of the specified mob type",
        "<MOBTYPE>",
        "",
    ),
    (
        "killnpc",
        "Kills all living creatures around the player.",
        "[monster|animal|all]",
        "all",
    ),
    ("l", "Lists all the waypoints currently configured.", "", ""),
    (
        "listwaypoints",
        "Lists all the waypoints currently configured.",
        "",
        "",
    ),
    (
        "longerlegs",
        "Makes your legs longer so you can walk up 1 block high",
        "",
        "",
    ),
    (
        "macro",
        "Loads and runs a file containing commands.",
        "<create <FILE>|edit <FILE>|list|folder|dir|delete <FILE>|FILENAME {ARGS}>",
        "miner arg1 arg2",
    ),
    ("mobdamage", "Toggles damage on and off", "", ""),
    (
        "msg",
        "This commands adds a message to the console.",
        "<MESSAGE>",
        "Hello world",
    ),
    ("output", "Toggles SPC output on/off", "", ""),
    ("p", "Gives current player position", "", ""),
    (
        "platform",
        "Puts a one block glass platform beneath the players position",
        "",
        "",
    ),
    ("pos", "Gives current player position", "", ""),
    (
        "ralias",
        "Removes the specified alias",
        "<ALIAS|all>",
        "example",
    ),
    (
        "refill",
        "Re-stocks your items in your inventory to the maximum ammount",
        "[all]",
        "all",
    ),
    ("rem", "Removes the specified waypoint", "<NAME>", "example"),
    (
        "removedrops",
        "This command removes item drops from the world.",
        "[all]",
        "all",
    ),
    (
        "rename",
        "Renames a specified command name to another name.",
        "<COMMAND> <NEWCOMMAND>",
        "goto warp",
    ),
    (
        "repair",
        "Repairs the currently selected item, or all.",
        "[all]",
        "all",
    ),
    ("repeat", "Repeat the last command used", "", ""),
    ("reset", "Resets the settings to default", "", ""),
    (
        "return",
        "Moves the player to the last position before teleport",
        "",
        "",
    ),
    ("s", "Mark a waypoint on the world", "<NAME>", "example"),
    (
        "search",
        "Allows you to search for items using a name",
        "<SEARCHTERM>",
        "pick",
    ),
    ("set", "Mark a waypoint on the world", "<NAME>", "example"),
    (
        "setjump",
        "Sets the height that you jump",
        "<HEIGHT|reset>",
        "3",
    ),
    (
        "setspawn",
        "Sets the players spawn at their current location, or the one specified.",
        "[<X> <Y> <Z>]",
        "0 66 0",
    ),
    (
        "setspeed",
        "Sets the speed that the player moves",
        "<SPEED|reset>",
        "3",
    ),
    (
        "spawn",
        "Spawns the specified creature.",
        "<CREATURENAME> [QTY]",
        "zombie 10",
    ),
    (
        "stackcombine",
        "Combines all stacks in your inventory of the same type",
        "",
        "",
    ),
    (
        "stacklimit",
        "Turn the itemstack limit on/off. Note: does not save stacksize above 128",
        "[on|off]",
        "off",
    ),
    (
        "startup",
        "Sets the command to run on startup",
        "<COMMAND> {ARGS}",
        "macro startup",
    ),
    (
        "superheat",
        "Superheats all the specified item in your inventory",
        "[ITEMID|ITEMNAME|all]",
        "stone",
    ),
    (
        "t",
        "Teleport to X Y Z coordinates.",
        "<X> <Y> <Z>",
        "0 66 0",
    ),
    (
        "tele",
        "Teleport to X Y Z coordinates.",
        "<X> <Y> <Z>",
        "0 66 0",
    ),
    (
        "textcolor",
        "Configure the text which SPC outputs",
        "<<normal|error> <0-f|random>>|setrandom VALIDCOLORS|reset",
        "normal 9",
    ),
    (
        "time",
        "Set and get the time within minecraft.",
        "[day|night|[set|get [minute|hour|day [TIME]]]|speed <SPEED>]",
        "set hour 16",
    ),
    (
        "timeschedule",
        "Sets a time schedule which minecraft time will follow",
        "<TIME1> <TIME2>",
        "0:00 12:00",
    ),
    (
        "unbind",
        "Unbinds a key which has been bound to a command",
        "<KEYNAME|all>",
        "e",
    ),
    (
        "unbindid",
        "Unbinds a command from a keyboard key using the key id",
        "<ID>",
        "22",
    ),
    ("waterdamage", "Turns water damage on/off", "", ""),
    (
        "watermovement",
        "Turns water and lava slowdown and current effects off.",
        "",
        "",
    ),
    (
        "weather",
        "Commands to toggle various weather on/off",
        "<rain|lightning|thunder|sun>",
        "rain",
    ),
    (
        "xp",
        "Gives the player experience, in a world that has it",
        "<AMOUNT>",
        "100",
    ),
];
const GIVE: &str =
    "Gives player item, if quantity isn\u{2019}t specified maximum amount of that item";
const GIVE_SYNTAX: &str = "<ITEMCODE|ITEMNAME> [QUANTITY] [DAMAGE]";

/// java.util.Properties as SPC's Settings files keep them, in key order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Properties(pub BTreeMap<String, String>);

impl Properties {
    /// Properties.load: `key=value`, `key:value` or `key value` lines, `#` and `!` comments,
    /// backslash escapes and continued lines.
    pub fn parse(text: &str) -> Self {
        let mut map = BTreeMap::new();
        let mut lines = text.lines();
        while let Some(line) = lines.next() {
            let mut logical = line.trim_start().to_owned();
            if logical.is_empty() || logical.starts_with('#') || logical.starts_with('!') {
                continue;
            }
            while logical.ends_with('\\') && !logical.ends_with("\\\\") {
                logical.pop();
                match lines.next() {
                    Some(next) => logical.push_str(next.trim_start()),
                    None => break,
                }
            }
            let mut chars = logical.chars().peekable();
            let mut key = String::new();
            while let Some(c) = chars.next() {
                match c {
                    '\\' => key.push(unescape(&mut chars)),
                    '=' | ':' => break,
                    c if c.is_whitespace() => {
                        while chars.peek().is_some_and(|c| c.is_whitespace()) {
                            chars.next();
                        }
                        if chars.peek().is_some_and(|&c| c == '=' || c == ':') {
                            chars.next();
                        }
                        break;
                    }
                    c => key.push(c),
                }
            }
            while chars.peek().is_some_and(|c| c.is_whitespace()) {
                chars.next();
            }
            let mut value = String::new();
            while let Some(c) = chars.next() {
                if c == '\\' {
                    value.push(unescape(&mut chars));
                } else {
                    value.push(c);
                }
            }
            map.insert(key, value);
        }
        Self(map)
    }
    pub fn load(path: &Path) -> Self {
        crate::fs::read_to_string(path).map_or_else(|_| Self::default(), |text| Self::parse(&text))
    }
    /// Properties.store, without its date line.
    pub fn store(&self, header: &str) -> String {
        let mut text = format!("#{header}\n");
        for (key, value) in &self.0 {
            text.push_str(&escape(key, true));
            text.push('=');
            text.push_str(&escape(value, false));
            text.push('\n');
        }
        text
    }
    /// Settings.save: false when the file can't be written.
    pub fn save(&self, path: &Path, header: &str) -> bool {
        path.parent()
            .is_none_or(|dir| crate::fs::create_dir_all(dir).is_ok())
            && crate::fs::write(path, self.store(header)).is_ok()
    }
    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }
    pub fn set(&mut self, key: &str, value: impl Into<String>) {
        self.0.insert(key.to_owned(), value.into());
    }
    /// Settings.isEmpty: missing or blank values take the default.
    fn value(&self, key: &str) -> Option<&str> {
        self.get(key).filter(|v| !v.trim().is_empty())
    }
    fn boolean(&self, key: &str, base: bool) -> bool {
        self.value(key)
            .map_or(base, |v| v.eq_ignore_ascii_case("true"))
    }
    fn int(&self, key: &str, base: i32) -> i32 {
        self.value(key).and_then(|v| v.parse().ok()).unwrap_or(base)
    }
    fn double(&self, key: &str, base: f64) -> f64 {
        self.value(key)
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(base)
    }
    fn float(&self, key: &str, base: f32) -> f32 {
        self.value(key)
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(base)
    }
    fn character(&self, key: &str, base: char) -> char {
        self.value(key)
            .and_then(|v| v.chars().next())
            .unwrap_or(base)
    }
    fn string(&self, key: &str, base: &str) -> String {
        self.value(key).unwrap_or(base).to_owned()
    }
}

fn unescape(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> char {
    match chars.next() {
        Some('t') => '\t',
        Some('n') => '\n',
        Some('r') => '\r',
        Some('f') => '\u{c}',
        Some('u') => {
            let hex: String = (0..4).filter_map(|_| chars.next()).collect();
            u32::from_str_radix(&hex, 16)
                .ok()
                .and_then(char::from_u32)
                .unwrap_or('\u{fffd}')
        }
        Some(c) => c,
        None => '\\',
    }
}

/// Properties.saveConvert: escapes, keys' spaces, a value's leading space, and \uXXXX for
/// anything outside printable ASCII.
fn escape(text: &str, key: bool) -> String {
    let mut out = String::new();
    for (i, c) in text.chars().enumerate() {
        match c {
            ' ' if key || i == 0 => out.push_str("\\ "),
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\u{c}' => out.push_str("\\f"),
            '=' | ':' | '#' | '!' => {
                out.push('\\');
                out.push(c);
            }
            c if (' '..='~').contains(&c) => out.push(c),
            c => {
                let mut units = [0; 2];
                for unit in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{unit:04X}"));
                }
            }
        }
    }
    out
}

/// Double.toString for the numbers SPC prints and saves.
pub fn java_double(v: f64) -> String {
    if !v.is_finite() {
        return if v.is_nan() {
            "NaN".into()
        } else if v > 0. {
            "Infinity".into()
        } else {
            "-Infinity".into()
        };
    }
    let a = v.abs();
    java_number(
        a == 0. || (1e-3..1e7).contains(&a),
        format!("{v}"),
        format!("{v:e}"),
    )
}
/// Float.toString, the same way with a float's digits.
pub fn java_float(v: f32) -> String {
    if !v.is_finite() {
        return java_double(f64::from(v));
    }
    let a = v.abs();
    java_number(
        a == 0. || (1e-3..1e7).contains(&a),
        format!("{v}"),
        format!("{v:e}"),
    )
}
fn java_number(plain: bool, text: String, scientific: String) -> String {
    if plain {
        return if text.contains('.') {
            text
        } else {
            format!("{text}.0")
        };
    }
    let (mantissa, exponent) = scientific.split_once('e').expect("exponent");
    let point = if mantissa.contains('.') { "" } else { ".0" };
    format!("{mantissa}{point}E{exponent}")
}

/// DecimalFormat("#.##"): at most two places, rounding half to even, no trailing zeros, and
/// no integer digit when the whole part is zero (0.5 is ".5", but 0 is "0").
pub fn two_places(v: f64) -> String {
    let text = format!("{v:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    let (sign, digits) = text.strip_prefix('-').map_or(("", text), |d| ("-", d));
    match digits.strip_prefix('0') {
        Some(fraction) if fraction.starts_with('.') => format!("{sign}{fraction}"),
        _ => text.to_owned(),
    }
}

/// PlayerHelper's settings (spc.settings) that Oxide uses; the file's other keys are kept as
/// they are.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// previousx, previousy and previousz: where the last teleport left from, posY at the
    /// eyes.
    pub previous: DVec3,
    /// gravity: jump() gives 0.42 times this when above 1.
    pub gravity: f64,
    /// speed: moveFlying pushes this many times harder when above 1.
    pub speed: f64,
    pub fall_damage: bool,
    pub water_damage: bool,
    /// The "firedamage" key keeps Entity.isImmuneToFire.
    pub fire_immune: bool,
    pub damage: bool,
    /// lastrift: the day the time schedule last moved the clock.
    pub last_rift: i32,
    pub flying: bool,
    /// harvestitems: blocks and mobs drop items.
    pub drops: bool,
    pub mobs_frozen: bool,
    pub mob_damage: bool,
    pub infinite_items: bool,
    pub keep_items: bool,
    pub instant_kill: bool,
    pub water_movement: bool,
    pub startup: String,
    pub output: bool,
    pub prev_speed: f64,
    pub prev_gravity: f64,
    /// Not saved, as in SPC: what fly turned off.
    pub prev_fall_damage: bool,
    /// Entity.stepHeight.
    pub step_height: f32,
    /// toggledropgive: given items go in the inventory, else drop at the player.
    pub drop_give: bool,
    /// Ticks the clock moves on each tick beyond its own.
    pub time_speed: i32,
    pub text_normal: char,
    pub text_error: char,
    pub text_random: String,
    /// sfly: /flymode standard.
    pub standard_fly: bool,
    pub last_command: String,
    pub limit_stack: bool,
    /// From hour and minute, then to hour and minute.
    pub schedule: Option<[i32; 4]>,
    pub disable_commands: bool,
}

impl Default for Settings {
    /// PlayerHelper.initialise.
    fn default() -> Self {
        Self {
            previous: DVec3::splat(-1.),
            gravity: 1.,
            speed: 1.,
            fall_damage: true,
            water_damage: true,
            fire_immune: false,
            damage: true,
            last_rift: -1,
            flying: false,
            drops: true,
            mobs_frozen: false,
            mob_damage: true,
            infinite_items: false,
            keep_items: false,
            instant_kill: false,
            water_movement: true,
            startup: String::new(),
            output: true,
            prev_speed: 1.,
            prev_gravity: 1.,
            prev_fall_damage: true,
            step_height: 0.5,
            drop_give: true,
            // SPC 2.11 starts this at 1, which runs every singleplayer day twice as fast;
            // Oxide starts at normal speed.
            time_speed: 0,
            text_normal: 'f',
            text_error: '4',
            text_random: COLOURS.into(),
            standard_fly: false,
            last_command: String::new(),
            limit_stack: false,
            schedule: None,
            disable_commands: false,
        }
    }
}

impl Settings {
    /// PlayerHelper.loadSettings.
    pub fn read(s: &Properties) -> Self {
        let base = Self::default();
        let last_rift = s.int("lastrift", -1);
        Self {
            previous: DVec3::new(
                s.double("previousx", 0.),
                s.double("previousy", 0.),
                s.double("previousz", 0.),
            ),
            gravity: s.double("gravity", 1.),
            speed: s.double("speed", 1.),
            fall_damage: s.boolean("falldamage", true),
            water_damage: s.boolean("waterdamage", true),
            fire_immune: s.boolean("firedamage", false),
            damage: s.boolean("damage", true),
            last_rift,
            flying: s.boolean("fly", false),
            drops: s.boolean("harvestitems", true),
            mobs_frozen: s.boolean("mobsfrozen", false),
            mob_damage: s.boolean("mobdamage", true),
            infinite_items: s.boolean("infiniteitems", false),
            keep_items: s.boolean("keepitems", false),
            instant_kill: s.boolean("instantkill", false),
            water_movement: s.boolean("watermovement", true),
            startup: s.string("startup", ""),
            output: s.boolean("output", true),
            prev_speed: s.double("prevspeed", 1.),
            prev_gravity: s.double("prevgravity", 1.),
            step_height: s.float("stepheight", base.step_height),
            drop_give: s.boolean("toggledropgive", true),
            time_speed: s.int("timespeed", base.time_speed),
            text_normal: s.character("textcolornormal", 'f'),
            text_error: s.character("textcolorerror", '4'),
            text_random: s.string("textcolorrandom", COLOURS),
            standard_fly: s.boolean("sfly", false),
            last_command: s.string("lastcommand", ""),
            limit_stack: s.boolean("limitstack", false),
            schedule: (last_rift > -1)
                .then(|| std::array::from_fn(|i| s.int(&format!("timeschedule{i}"), 0))),
            disable_commands: s.boolean("disablecommands", false),
            ..base
        }
    }
    /// PlayerHelper.saveSettings, over what the file held.
    pub fn write(&self, s: &mut Properties) {
        let b = |v: bool| v.to_string();
        s.set("previousx", java_double(self.previous.x));
        s.set("previousy", java_double(self.previous.y));
        s.set("previousz", java_double(self.previous.z));
        s.set("gravity", java_double(self.gravity));
        s.set("speed", java_double(self.speed));
        s.set("falldamage", b(self.fall_damage));
        s.set("waterdamage", b(self.water_damage));
        s.set("firedamage", b(self.fire_immune));
        s.set("damage", b(self.damage));
        s.set("lastrift", self.last_rift.to_string());
        s.set("fly", b(self.flying));
        s.set("disablecommands", b(self.disable_commands));
        s.set("mobdamage", b(self.mob_damage));
        s.set("mobsfrozen", b(self.mobs_frozen));
        s.set("harvestitems", b(self.drops));
        s.set("infiniteitems", b(self.infinite_items));
        s.set("keepitems", b(self.keep_items));
        s.set("instantkill", b(self.instant_kill));
        s.set("watermovement", b(self.water_movement));
        s.set("startup", self.startup.clone());
        s.set("output", b(self.output));
        s.set("prevspeed", java_double(self.prev_speed));
        s.set("prevgravity", java_double(self.prev_gravity));
        s.set("stepheight", java_float(self.step_height));
        s.set("toggledropgive", b(self.drop_give));
        s.set("timespeed", self.time_speed.to_string());
        s.set("textcolornormal", self.text_normal.to_string());
        s.set("textcolorerror", self.text_error.to_string());
        s.set("textcolorrandom", self.text_random.clone());
        s.set("sfly", b(self.standard_fly));
        s.set("lastcommand", self.last_command.clone());
        s.set("limitstack", b(self.limit_stack));
        if let Some(schedule) = self.schedule {
            for (i, v) in schedule.iter().enumerate() {
                s.set(&format!("timeschedule{i}"), v.to_string());
            }
        }
    }
}

/// What a command asks of the game outside the world.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// GameSettings.difficulty.
    Difficulty(u8),
}

/// SPC's state for the singleplayer world being played.
pub struct Spc {
    /// PlayerHelper.MODDIR: mods/sppcommands under Oxide's data folder.
    dir: PathBuf,
    world: Option<PathBuf>,
    pub settings: Settings,
    /// spc.settings as it was read, keeping the keys of commands Oxide doesn't run.
    file: Properties,
    aliases: Properties,
    /// Keyboard's key number to the command it runs.
    bindings: Properties,
    /// What's typed for each command (sppcommands.properties), and back to the command.
    renames: Properties,
    names: BTreeMap<String, &'static str>,
    /// PlayerHelper.WAYPOINTS, posY at the eyes.
    pub waypoints: BTreeMap<String, [f64; 3]>,
    /// PlayerHelper.ITEMNAMES: each item's lower-case name, itemnames.properties applied.
    item_names: BTreeMap<u16, String>,
    /// HAS_STARTED_UP: the startup line and command once a run.
    started: bool,
    /// Lines for the chat, colour code first (GuiIngame.addChatMessage).
    pub lines: Vec<String>,
    random: JavaRandom,
}

impl Spc {
    pub fn new(dir: PathBuf) -> Self {
        let mut spc = Self {
            dir,
            world: None,
            settings: Settings::default(),
            file: Properties::default(),
            aliases: Properties::default(),
            bindings: Properties::default(),
            renames: Properties::default(),
            names: BTreeMap::new(),
            waypoints: BTreeMap::new(),
            item_names: BTreeMap::new(),
            started: false,
            lines: Vec::new(),
            random: JavaRandom::new(
                web_time::SystemTime::now()
                    .duration_since(web_time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_nanos() as i64),
            ),
        };
        spc.rename_from(Properties::default());
        spc
    }
    pub fn folder() -> PathBuf {
        crate::settings::root().join("mods/sppcommands")
    }

    /// A singleplayer world starts (EntityPlayerSP.initPlayerHelper and PlayerHelper's
    /// constructor): the mod's files, then the world's settings and waypoints. Returns the
    /// startup command, the first time in a run.
    pub fn open_world(&mut self, world: &Path) -> Option<String> {
        let _ = crate::fs::create_dir_all(self.dir.join("macros"));
        self.aliases = Properties::load(&self.dir.join("alias.properties"));
        self.bindings = Properties::load(&self.dir.join("bindings.properties"));
        let renames = Properties::load(&self.dir.join("sppcommands.properties"));
        self.rename_from(renames);
        self.save_renames();
        self.load_item_names();
        self.world = Some(world.to_owned());
        // PlayerHelper.loadSettings: the world's own file, else the mod folder's.
        let own = world.join("spc.settings");
        let file = if crate::fs::is_file(&own) {
            own
        } else {
            self.dir.join("spc.settings")
        };
        self.file = Properties::load(&file);
        self.settings = Settings::read(&self.file);
        self.waypoints = read_waypoints(&world.join("waypoints.dat")).unwrap_or_default();
        if std::mem::replace(&mut self.started, true) {
            return None;
        }
        self.lines.push(STARTUP_LINE.into());
        Some(self.settings.startup.clone()).filter(|s| !s.is_empty())
    }
    pub fn close_world(&mut self) {
        self.world = None;
        self.waypoints.clear();
        self.settings = Settings::default();
    }
    pub fn in_world(&self) -> bool {
        self.world.is_some()
    }
    /// `new Random().nextInt(bound)`.
    pub fn roll(&mut self, bound: u32) -> usize {
        self.random.int(bound)
    }
    pub fn macros(&self) -> PathBuf {
        self.dir.join("macros")
    }

    fn rename_from(&mut self, file: Properties) {
        self.names.clear();
        self.renames = Properties::default();
        for &(name, ..) in COMMANDS {
            let typed = file.get(name).unwrap_or(name).to_owned();
            self.names.insert(typed.clone(), name);
            self.renames.set(name, typed);
        }
    }
    fn save_renames(&self) -> bool {
        self.renames.save(
            &self.dir.join("sppcommands.properties"),
            "Single Player Commands - Rename command names: COMMANDNAME=NEWCOMMANDNAME",
        )
    }
    /// PlayerHelper.populateItemNames, with the itemnames.properties overrides.
    fn load_item_names(&mut self) {
        self.item_names = crate::item_names::ids()
            .map(|id| (id, base_item_name(id)))
            .collect();
        let path = self.dir.join("itemnames.properties");
        for (id, name) in Properties::load(&path).0 {
            if let Ok(id) = id.parse::<u16>()
                && let Some(slot) = self.item_names.get_mut(&id)
            {
                *slot = name;
            }
        }
        let mut file = Properties::default();
        for (id, name) in &self.item_names {
            file.set(&id.to_string(), name.clone());
        }
        file.save(
            &path,
            "Single Player Commands - Rename item names: ITEMID=ITEMNAME",
        );
    }

    /// The command a typed name runs (PlayerHelper.commands, lower-cased first).
    pub fn command(&self, typed: &str) -> Option<&'static str> {
        self.names.get(&typed.to_lowercase()).copied()
    }
    /// PlayerHelper.convertInput: an alias in place of the first word.
    pub fn expand(&self, input: &str) -> String {
        let mut words = input.split(' ');
        let first = words.next().unwrap_or("");
        let rest: Vec<&str> = words.collect();
        let first = self
            .aliases
            .get(first)
            .filter(|v| !v.trim().is_empty())
            .unwrap_or(first);
        format!("{first} {}", join(&rest)).trim().to_owned()
    }
    /// The command bound to a key, by Keyboard's number.
    pub fn binding(&self, code: u16) -> Option<&str> {
        self.bindings.get(&code.to_string())
    }

    /// PlayerHelper.sendMessage in the normal colour.
    pub fn say(&mut self, message: &str) {
        let colour = self.settings.text_normal;
        self.say_in(message, colour);
    }
    /// PlayerHelper.sendError.
    pub fn error(&mut self, message: &str) {
        let colour = self.settings.text_error;
        self.say_in(message, colour);
    }
    fn say_in(&mut self, message: &str, mut colour: char) {
        if !self.settings.output {
            return;
        }
        if !COLOURS.contains(colour) {
            colour = if colour.eq_ignore_ascii_case(&'r') {
                let options: Vec<char> = self.settings.text_random.chars().collect();
                if options.is_empty() {
                    'f'
                } else {
                    options[self.random.int(options.len() as u32)]
                }
            } else {
                'f'
            };
        }
        self.lines.push(format!("§{colour}{message}"));
    }

    pub fn save_settings(&mut self) {
        let Some(world) = &self.world else {
            return;
        };
        self.settings.write(&mut self.file);
        self.file.save(
            &world.join("spc.settings"),
            "Single Player Commands - Settings",
        );
    }
    /// PlayerHelper.writeWaypointsToNBT, through waypoints.dat_new and waypoints.dat_old.
    /// SPC wrote nothing once the last one went, so it came back; Oxide writes the empty
    /// list.
    pub fn save_waypoints(&self) {
        let Some(world) = &self.world else {
            return;
        };
        let list = self
            .waypoints
            .iter()
            .map(|(name, [x, y, z])| {
                Tag::Compound(vec![
                    ("Name".into(), Tag::String(name.clone())),
                    ("X".into(), Tag::Double(*x)),
                    ("Y".into(), Tag::Double(*y)),
                    ("Z".into(), Tag::Double(*z)),
                ])
            })
            .collect();
        let root = Tag::Compound(vec![("waypoints".into(), Tag::List(10, list))]);
        let Ok(bytes) = crate::nbt::write_gzip(&root) else {
            return;
        };
        let (new, old, file) = (
            world.join("waypoints.dat_new"),
            world.join("waypoints.dat_old"),
            world.join("waypoints.dat"),
        );
        if crate::fs::write(&new, bytes).is_ok() {
            let _ = crate::fs::remove_file(&old);
            let _ = crate::fs::rename(&file, &old);
            let _ = crate::fs::rename(&new, &file);
        }
    }

    /// PlayerHelper.getItemStack: `ID[:DAMAGE] [QTY] [DAMAGE]`, or a name with an optional
    /// `:DAMAGE` then the quantity and damage. No quantity gives a full stack.
    pub fn item_stack(&self, args: &[&str]) -> Option<ItemStack> {
        if args.is_empty() {
            return None;
        }
        let stack = |id: u16, count: i64, damage: i64| {
            self.item_names.contains_key(&id).then(|| ItemStack {
                id,
                count: count.clamp(0, i64::from(MAX_COUNT)) as u8,
                damage: damage.clamp(0, 32767) as u16,
                enchants: Default::default(),
            })
        };
        if args.len() == 1 {
            let (id, damage) = self.item(args)?;
            return stack(id, i64::from(crate::registry::max_stack(id)), damage);
        }
        let numeric = (|| {
            let parts = split_damage(args.first()?);
            let id: u16 = parts[0].parse().ok()?;
            self.item_names.get(&id)?;
            let count = match args.get(1) {
                Some(q) => q.parse::<i64>().ok()?,
                None => i64::from(crate::registry::max_stack(id)),
            };
            let damage = if parts.len() == 2 {
                parts[1].parse::<i64>().ok()?
            } else if let Some(d) = args.get(2) {
                d.parse::<i64>().ok()?
            } else {
                0
            };
            Some((id, count, damage))
        })();
        if let Some((id, count, damage)) = numeric {
            return stack(id, count, damage);
        }
        // The name, less a quantity (and a damage before that) at the end.
        let number = |s: &str| s.parse::<i64>().ok();
        let last = args.last().and_then(|s| number(s));
        let before = (args.len() > 2)
            .then(|| number(args[args.len() - 2]))
            .flatten();
        let (mut count, mut damage, offset) = match (last, before) {
            (Some(d), Some(q)) => (q, d, 2),
            (Some(q), None) if args.len() > 1 => (q, 0, 1),
            _ => (1, 0, 0),
        };
        let name = join(&args[..args.len() - offset]);
        let parts = split_damage(&name);
        let id = self.item_id(parts[0])?;
        if offset == 0 {
            count = i64::from(crate::registry::max_stack(id));
        }
        if parts.len() == 2 {
            damage = parts[1].trim().parse().ok()?;
        }
        stack(id, count, damage)
    }
    /// PlayerHelper.getItem: an item and damage by number or name.
    fn item(&self, args: &[&str]) -> Option<(u16, i64)> {
        if args.len() == 1 {
            let parts = split_damage(args[0]);
            if let Ok(id) = parts[0].parse::<u16>()
                && self.item_names.contains_key(&id)
            {
                return Some((id, parts.get(1).and_then(|d| d.parse().ok()).unwrap_or(0)));
            }
        }
        let name = join(args);
        let parts = split_damage(&name);
        let damage = parts
            .get(1)
            .and_then(|d| d.trim().parse().ok())
            .unwrap_or(0);
        Some((self.item_id(parts[0])?, damage))
    }
    /// ITEMNAMES.indexOf: the first item with this name. SPC so gave the placed block for
    /// "sign", "bed", "cake" and the doors; Oxide gives the item that places it.
    pub fn item_id(&self, name: &str) -> Option<u16> {
        let name = name.trim().to_lowercase();
        let named = |id: u16| self.item_names.get(&id).is_some_and(|n| *n == name);
        let first = self.item_names.keys().copied().find(|&id| named(id))?;
        let placer = self.item_names.keys().copied().find(|&id| {
            id >= 256
                && named(id)
                && crate::placement::block_item(id).is_some_and(|block| named(block.into()))
        });
        Some(placer.unwrap_or(first))
    }
    pub fn item_name(&self, id: u16) -> Option<&str> {
        self.item_names.get(&id).map(String::as_str)
    }
    /// The search command's matches: " name(id)" for each.
    pub fn search(&self, term: &str) -> String {
        let term = term.trim().to_lowercase();
        self.item_names
            .iter()
            .filter(|(_, name)| name.contains(&term))
            .map(|(id, name)| format!(" {name}({id})"))
            .collect()
    }

    /// The commands that only change SPC itself. False for one that acts on the game.
    pub fn run_own(&mut self, command: &str, split: &[&str], line: &str) -> bool {
        match command {
            "help" | "h" => self.help(split),
            "msg" => {
                if split.len() < 2 {
                    self.error(PARAM);
                } else {
                    self.say(&join(&split[1..]));
                }
            }
            "clear" => {
                for _ in 0..50 {
                    self.say("");
                }
            }
            "output" => {
                self.settings.output = !self.settings.output;
                self.save_settings();
                let on = if self.settings.output { "on" } else { "off" };
                self.say(&format!("Output now turned {on}"));
            }
            "textcolor" => self.text_colour(split),
            "alias" => self.alias(split),
            "ralias" => self.remove_alias(split),
            "rename" => self.rename(split),
            "bind" | "bindid" => self.bind(command, split),
            "unbind" | "unbindid" => self.unbind(command, split),
            "startup" => {
                if split.len() < 2 {
                    self.error(PARAM);
                } else {
                    self.settings.startup = split[1..].join(" ");
                    self.save_settings();
                    self.say("Startup command was successfully set.");
                }
            }
            "reset" => {
                self.settings = Settings {
                    last_command: std::mem::take(&mut self.settings.last_command),
                    disable_commands: self.settings.disable_commands,
                    ..Settings::default()
                };
                self.file = Properties::default();
                self.save_settings();
                self.say("Settings reset to default.");
            }
            "stacklimit" => {
                self.settings.limit_stack = match split.get(1) {
                    Some(s) if s.eq_ignore_ascii_case("on") => true,
                    Some(s) if s.eq_ignore_ascii_case("off") => false,
                    Some(_) => {
                        self.error(PARAM);
                        return true;
                    }
                    None => !self.settings.limit_stack,
                };
                let on = if self.settings.limit_stack {
                    "on"
                } else {
                    "off"
                };
                self.say(&format!("Stack size limited turned {on}"));
            }
            "timeschedule" => self.time_schedule(split),
            "search" => {
                if split.len() < 2 {
                    self.error(PARAM);
                    return true;
                }
                let found = self.search(split[1]);
                if found.is_empty() {
                    self.say("No results found");
                } else {
                    self.say(&found);
                }
            }
            "listwaypoints" | "l" => {
                if self.waypoints.is_empty() {
                    self.say("No waypoints found.");
                } else {
                    let names: String = self.waypoints.keys().map(|n| format!("{n}, ")).collect();
                    self.say(&format!("Waypoints ({}): ", self.waypoints.len()));
                    self.say(&names);
                }
            }
            "rem" => {
                if split.len() < 2 {
                    self.error(PARAM);
                    return true;
                }
                let name = rest(line);
                if self.waypoints.remove(&name).is_some() {
                    self.save_waypoints();
                    self.say(&format!("Waypoint \"{name}\" removed."));
                } else {
                    self.error("Could not find specified waypoint.");
                }
            }
            "setjump" | "setspeed" => self.set_motion(command, split),
            "falldamage" => self.toggle("Fall damage", |s| &mut s.fall_damage),
            "waterdamage" => self.toggle("Water damage", |s| &mut s.water_damage),
            "damage" => self.toggle("Damage", |s| &mut s.damage),
            "firedamage" => {
                self.settings.fire_immune = !self.settings.fire_immune;
                let on = if self.settings.fire_immune {
                    "off"
                } else {
                    "on"
                };
                self.say(&format!("Fire damage now {on}"));
                self.save_settings();
            }
            "drops" => {
                self.settings.drops = !self.settings.drops;
                let now = if self.settings.drops {
                    "now"
                } else {
                    "will not"
                };
                self.say(&format!("Blocks {now} drop items."));
                self.save_settings();
            }
            "freeze" => {
                self.settings.mobs_frozen = !self.settings.mobs_frozen;
                let now = if self.settings.mobs_frozen {
                    "now"
                } else {
                    "no longer"
                };
                self.say(&format!("All mobs are {now} frozen"));
                self.save_settings();
            }
            "mobdamage" => {
                self.settings.mob_damage = !self.settings.mob_damage;
                let on = if self.settings.mob_damage {
                    "on"
                } else {
                    "off"
                };
                self.say(&format!("Mob damage is now {on}"));
                self.save_settings();
            }
            "infiniteitems" => {
                self.settings.infinite_items = !self.settings.infinite_items;
                let now = if self.settings.infinite_items {
                    "now"
                } else {
                    "no longer"
                };
                self.say(&format!("Items are {now} infinite."));
                self.save_settings();
            }
            "keepitems" => {
                self.settings.keep_items = !self.settings.keep_items;
                let be = if self.settings.keep_items {
                    " be"
                } else {
                    " not be"
                };
                self.say(&format!("Items will{be} kept on death."));
                self.save_settings();
            }
            "instantkill" => {
                self.settings.instant_kill = !self.settings.instant_kill;
                self.save_settings();
                let on = if self.settings.instant_kill {
                    "on."
                } else {
                    "off."
                };
                self.say(&format!("Instant kill is turned {on}"));
            }
            "watermovement" => {
                self.settings.water_movement = !self.settings.water_movement;
                let on = if self.settings.water_movement {
                    "on."
                } else {
                    "off."
                };
                self.say(&format!("Liquid slowdown and current effects are {on}"));
                self.save_settings();
            }
            "longerlegs" => {
                let on = self.settings.step_height != 1.;
                self.settings.step_height = if on { 1. } else { 0.5 };
                self.say(&format!("Longer legs {}", if on { "on" } else { "off" }));
            }
            "fly" => self.fly(split),
            "flymode" => {
                if split.len() != 2 {
                    self.error(PARAM);
                } else if split[1].eq_ignore_ascii_case("standard") {
                    self.settings.standard_fly = !self.settings.standard_fly;
                    self.save_settings();
                    self.say(if self.settings.standard_fly {
                        "Standard fly mode enabled. Use /fly to turn fly on."
                    } else {
                        "Standard fly mode disabled."
                    });
                } else {
                    self.error(PARSE);
                }
            }
            _ => return false,
        }
        true
    }

    fn toggle(&mut self, what: &str, field: fn(&mut Settings) -> &mut bool) {
        let value = field(&mut self.settings);
        *value = !*value;
        let on = if *value { "on" } else { "off" };
        self.say(&format!("{what} now {on}"));
        self.save_settings();
    }

    fn help(&mut self, split: &[&str]) {
        if split.len() < 2 {
            // The typed names in order, less any renamed to start with "/".
            let names: Vec<&str> = self
                .names
                .iter()
                .filter(|(typed, _)| !typed.starts_with('/'))
                .map(|(_, &command)| command)
                .collect();
            self.say("Commands:");
            self.say(&names.join(", "));
            return;
        }
        let Some(&command) = self.names.get(split[1]) else {
            return;
        };
        let Some(&(_, description, syntax, example)) = COMMANDS.iter().find(|c| c.0 == command)
        else {
            return;
        };
        // helpMessage's tabs draw as nothing in Beta's font.
        self.say("Description:");
        self.say(description);
        self.say("Syntax:");
        self.say(&format!("{} {syntax}", split[1]));
        self.say("Example:");
        self.say(&format!("/{} {example}", split[1]));
    }

    fn text_colour(&mut self, split: &[&str]) {
        let message = if split.len() == 2 && split[1].eq_ignore_ascii_case("reset") {
            self.settings.text_normal = 'f';
            self.settings.text_error = '4';
            self.settings.text_random = COLOURS.into();
            "Text colors were reset to default.".to_owned()
        } else if split.len() != 3 {
            self.error(PARAM);
            return;
        } else {
            let colour = split[2].chars().next().unwrap_or('f');
            if split[1].eq_ignore_ascii_case("normal") {
                self.settings.text_normal = colour;
                format!("Normal text set to {colour}")
            } else if split[1].eq_ignore_ascii_case("error") {
                self.settings.text_error = colour;
                format!("Error text set to {colour}")
            } else if split[1].eq_ignore_ascii_case("setrandom") {
                self.settings.text_random = split[2].to_owned();
                format!("Random colors set to {}", split[2])
            } else {
                self.error(PARSE);
                return;
            }
        };
        self.say(&message);
        self.save_settings();
    }

    fn save_aliases(&self) {
        self.aliases.save(&self.dir.join("alias.properties"), "");
    }
    fn alias(&mut self, split: &[&str]) {
        if split.len() == 2 && split[1].eq_ignore_ascii_case("list") {
            let names: Vec<&str> = self.aliases.0.keys().map(String::as_str).collect();
            let list = if names.is_empty() {
                "None found".to_owned()
            } else {
                names.join(", ")
            };
            self.say("All aliases:");
            self.say(&list);
            return;
        }
        if split.len() < 2 || split.len() < 3 && split[1].eq_ignore_ascii_case("all") {
            self.error(PARAM);
            return;
        }
        let value = join(&split[2..]);
        self.aliases.set(split[1], value.clone());
        self.save_aliases();
        self.say(&format!(
            "Alias \"{}\" successfully assigned to: {value}",
            split[1]
        ));
    }
    fn remove_alias(&mut self, split: &[&str]) {
        if split.len() < 2 {
            self.error(PARAM);
        } else if split[1].eq_ignore_ascii_case("all") {
            self.aliases.0.clear();
            self.save_aliases();
            self.say("All aliases removed");
        } else if self.aliases.0.remove(split[1]).is_some() {
            self.save_aliases();
            self.say(&format!("Alias \"{}\" successfully removed", split[1]));
        } else {
            self.error(&format!("Could not find specified alias \"{}\"", split[1]));
        }
    }
    fn rename(&mut self, split: &[&str]) {
        if split.len() < 3 {
            self.error(PARAM);
            return;
        }
        let Some(command) = self.names.remove(split[1]) else {
            self.error("Could not find specified command.");
            return;
        };
        // Until the next world, as SPC kept it: sppcommands.properties is the lasting way.
        self.names.insert(split[2].to_owned(), command);
        self.say(&format!("Command {} renamed to {}.", split[1], split[2]));
    }

    /// Keyboard.getKeyIndex of the name, or the number for bindid.
    fn key_code(&mut self, command: &str, key: &str) -> Option<u16> {
        let code = if command == "bind" || command == "unbind" {
            crate::key_names::from_name(key).map_or(0, crate::key_names::code)
        } else {
            match key.parse::<i32>() {
                Ok(code) if code >= 0 => code.min(i32::from(u16::MAX)) as u16,
                Ok(_) => 0,
                Err(_) => {
                    self.error(PARSE);
                    return None;
                }
            }
        };
        if code == 0 && (command == "bind" || command == "unbind" || key != "0") {
            self.error("Invalid keycode.");
            return None;
        }
        Some(code)
    }
    fn save_bindings(&self) -> bool {
        self.bindings.save(
            &self.dir.join("bindings.properties"),
            "Single Player Commands - Key Bindings",
        )
    }
    /// PlayerHelper.sendBindList; an empty list says so where SPC threw.
    fn bind_list(&mut self) {
        let mut codes: Vec<u16> = self
            .bindings
            .0
            .keys()
            .filter_map(|k| k.parse().ok())
            .collect();
        codes.sort_unstable();
        if codes.is_empty() {
            self.say("No key bindings found.");
            return;
        }
        let names: Vec<&str> = codes
            .iter()
            .map(|&c| crate::key_names::key(c).map_or("null", |k| crate::key_names::name(Some(k))))
            .collect();
        self.say("Key bindings:");
        self.say(&names.join(", "));
    }
    fn bind(&mut self, command: &str, split: &[&str]) {
        if split.len() < 2 {
            self.error(PARAM);
            return;
        }
        if split[1].eq_ignore_ascii_case("list") {
            self.bind_list();
            return;
        }
        if split.len() < 3 {
            self.error(PARAM);
            return;
        }
        let Some(code) = self.key_code(command, split[1]) else {
            return;
        };
        self.bindings.set(&code.to_string(), split[2..].join(" "));
        if self.save_bindings() {
            self.say(&format!(
                "Key {} successfully bound to specified command.",
                split[1]
            ));
        } else {
            self.error(
                "Unable to save bindings to file. Key binding will work until world closes.",
            );
        }
    }
    fn unbind(&mut self, command: &str, split: &[&str]) {
        if split.len() < 2 {
            self.error(PARAM);
            return;
        }
        if split[1].eq_ignore_ascii_case("list") {
            self.bind_list();
            return;
        }
        // SPC compared the command word with "all", so this never ran there.
        if split[1].eq_ignore_ascii_case("all") {
            self.bindings.0.clear();
            if self.save_bindings() {
                self.say("All keys were successfully unbound.");
            } else {
                self.error("Unable to save bindings to file. Key bindings have been removed until world closes.");
            }
            return;
        }
        let Some(code) = self.key_code(command, split[1]) else {
            return;
        };
        if self.bindings.0.remove(&code.to_string()).is_none() {
            self.error(&format!("Could not find a binding for key {}", split[1]));
        } else if self.save_bindings() {
            self.say(&format!("Key {} was successfully unbound.", split[1]));
        } else {
            self.error(
                "Unable to save bindings to file. Key binding has been removed until world closes.",
            );
        }
    }

    fn time_schedule(&mut self, split: &[&str]) {
        if split.len() < 2 {
            self.error(PARAM);
            return;
        }
        if split[1].eq_ignore_ascii_case("reset") {
            self.settings.schedule = None;
            self.settings.last_rift = -1;
            self.say("Timeschedule reset");
            self.save_settings();
            return;
        }
        if split.len() < 3 {
            self.error(PARAM);
            return;
        }
        let clock = |s: &str| -> Option<(i32, i32)> {
            let mut parts = s.split(':');
            let hour = parts.next()?.parse().ok()?;
            let minute = parts.next()?.parse().ok()?;
            Some((hour, minute))
        };
        let (Some((from_hour, from_minute)), Some((to_hour, to_minute))) =
            (clock(split[1]), clock(split[2]))
        else {
            self.error(PARSE);
            return;
        };
        // timeschedule[2], [3] are the first time; [0], [1] the second.
        self.settings.schedule = Some([
            to_hour.clamp(0, 23),
            to_minute.clamp(0, 59),
            from_hour.clamp(0, 23),
            from_minute.clamp(0, 59),
        ]);
        self.settings.last_rift = -1;
        self.say(&format!(
            "Timeschedule set. From: {} To: {}",
            split[1], split[2]
        ));
        self.save_settings();
    }

    fn set_motion(&mut self, command: &str, split: &[&str]) {
        if split.len() < 2 {
            self.error(PARAM);
            return;
        }
        let jump = command == "setjump";
        if split[1].eq_ignore_ascii_case("reset") {
            if jump {
                self.settings.gravity = 1.;
                self.settings.fall_damage = true;
            } else {
                self.settings.speed = 1.;
            }
        } else if jump {
            let Ok(v) = split[1].parse::<f64>() else {
                self.error(PARSE);
                return;
            };
            self.settings.gravity = if v > 0. { v } else { 1. };
            self.settings.prev_gravity = self.settings.gravity;
            self.settings.fall_damage = self.settings.gravity <= 1.;
        } else {
            let Ok(v) = split[1].parse::<f32>() else {
                self.error(PARSE);
                return;
            };
            self.settings.speed = if v > 0. { f64::from(v) } else { 1. };
            self.settings.prev_speed = self.settings.speed;
        }
        if jump {
            self.say(&format!(
                "Player jump set at: {}",
                java_double(self.settings.gravity)
            ));
        } else {
            self.say(&format!(
                "Player speed set at: {}",
                java_double(self.settings.speed)
            ));
        }
        self.save_settings();
    }

    fn fly(&mut self, split: &[&str]) {
        let speed = if split.len() == 2 {
            let Ok(v) = split[1].parse::<f64>() else {
                self.error(PARSE);
                return;
            };
            v
        } else {
            -1.
        };
        let s = &mut self.settings;
        let mut fresh = true;
        let message = if split.len() == 2 {
            if speed != s.speed {
                if s.flying {
                    fresh = false;
                }
                s.flying = true;
                format!("Flying is enabled at speed {}", java_double(speed))
            } else {
                s.flying = false;
                "Flying now turned off".to_owned()
            }
        } else {
            s.flying = !s.flying;
            format!("Flying now turned {}", if s.flying { "on" } else { "off" })
        };
        if s.flying {
            if fresh {
                s.prev_speed = s.speed;
                s.prev_gravity = s.gravity;
                s.prev_fall_damage = s.fall_damage;
            }
            if speed > 0. {
                s.speed = speed;
                s.gravity = speed;
            }
            s.fall_damage = false;
        } else {
            s.fall_damage = s.prev_fall_damage;
            s.speed = s.prev_speed;
            s.gravity = s.prev_gravity;
        }
        self.say(&message);
        self.save_settings();
    }

    /// Settings' timeschedule each tick: past the end time of a day it hasn't moved, the
    /// clock goes to the start time (the next day's when it comes earlier). The new time,
    /// if any.
    pub fn scheduled_time(&mut self, time: i64) -> Option<i64> {
        let schedule = self.settings.schedule?;
        let [minute, hour, day] = clock(time);
        if self.settings.last_rift == day
            || !(hour > schedule[2] || hour >= schedule[2] && minute > schedule[3])
        {
            return None;
        }
        // The end time is the next day's when it comes before the start. SPC compared the end
        // minute with the start hour, so 20:00 to 20:15 skipped a day.
        let next = i64::from(
            schedule[0] < schedule[2] || schedule[0] == schedule[2] && schedule[1] < schedule[3],
        );
        self.settings.last_rift = day;
        self.save_settings();
        Some(
            (i64::from(day) + next) * 24000
                + i64::from(schedule[0] % 24 * 1000)
                + (f64::from(schedule[1] % 60) / 60. * 1000.) as i64,
        )
    }
}

/// PlayerHelper.getTime: minute, hour and day.
pub fn clock(time: i64) -> [i32; 3] {
    [
        ((time % 1000) as f64 / 1000. * 60.) as i32,
        (time / 1000 % 24) as i32,
        (time / 1000 / 24) as i32,
    ]
}
/// PlayerHelper.printCurrentTime's line.
pub fn time_line(time: i64) -> String {
    let [minute, hour, day] = clock(time);
    format!("Day: {day} at {hour:02}:{minute:02}")
}

/// PlayerHelper.join over the whole slice: the words with single spaces, trimmed.
pub fn join(words: &[&str]) -> String {
    words.join(" ").trim().to_owned()
}
/// What follows the command word, as `s.substring(n).trim()` took it for the command's own
/// name (and SPC's short names got wrong).
pub fn rest(line: &str) -> String {
    line.trim()
        .split_once(' ')
        .map_or("", |(_, rest)| rest)
        .trim()
        .to_owned()
}
/// `s.trim().split(" ")`: empty words between double spaces, none at the end.
pub fn java_split(line: &str) -> Vec<&str> {
    let mut words: Vec<&str> = line.trim().split(' ').collect();
    while words.len() > 1 && words.last() == Some(&"") {
        words.pop();
    }
    words
}

/// PlayerHelper.addItemStackToInv: with the stack limit, InventoryPlayer's own; without it,
/// onto the first equal stack whatever its size (up to what Oxide's stacks hold), else into
/// the first empty main slot. Whether it all went in; the rest stays in `stack`.
pub fn add_to_inventory(
    slots: &mut [Option<ItemStack>; 45],
    stack: &mut ItemStack,
    limit: bool,
) -> bool {
    if limit {
        return crate::local_world::give(slots, stack);
    }
    let order: Vec<usize> = (36..45).chain(9..36).collect();
    for &i in &order {
        if let Some(s) = &mut slots[i]
            && s.id == stack.id
            && s.damage == stack.damage
        {
            let n = stack.count.min(MAX_COUNT.saturating_sub(s.count));
            s.count += n;
            stack.count -= n;
            if stack.count == 0 {
                return true;
            }
        }
    }
    if let Some(&i) = order.iter().find(|&&i| slots[i].is_none()) {
        slots[i] = Some(*stack);
        stack.count = 0;
    }
    stack.count == 0
}
/// `split("(\\^|:)")`, dropping trailing empty parts as Java does.
fn split_damage(text: &str) -> Vec<&str> {
    let mut parts: Vec<&str> = text.split(['^', ':']).collect();
    while parts.len() > 1 && parts.last() == Some(&"") {
        parts.pop();
    }
    parts
}

/// StringTranslate.translateNamedKey(Item.getItemName()), lower case: the item's base name,
/// without its damage. Subtyped items with no name of their own have none.
fn base_item_name(id: u16) -> String {
    let base = match id {
        6 => "sapling",
        17 => "wood",
        18 => "leaves",
        35 => "wool",
        263 => "coal",
        31 | 32 | 43 | 44 | 93 | 94 | 351 => "",
        _ => {
            return crate::item_names::name(ItemStack {
                id,
                count: 1,
                damage: 0,
                enchants: Default::default(),
            })
            .unwrap_or("")
            .trim()
            .to_lowercase();
        }
    };
    base.to_owned()
}

/// PlayerHelper.readWaypointsFromNBT.
fn read_waypoints(path: &Path) -> Option<BTreeMap<String, [f64; 3]>> {
    let bytes = crate::fs::read(path).ok()?;
    let root = crate::nbt::read_gzip(&bytes).ok()?;
    Some(
        root.list("waypoints")
            .iter()
            .map(|w| {
                (
                    w.string("Name").to_owned(),
                    [w.double("X"), w.double("Y"), w.double("Z")],
                )
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests;
