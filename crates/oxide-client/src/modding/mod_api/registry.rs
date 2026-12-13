//! The API's one list: every function a mod can call, the feature it belongs to, and what it
//! does. `oxide.has` answers from it, the type definitions and the reference page are
//! written from it, and a test fails when the list and the installed API disagree.

#[cfg(test)]
use crate::modding::{mod_events::EVENTS, mod_pack::API_VERSION};

// The types and the descriptions are read by the test that writes the API's files.
#[cfg_attr(not(test), allow(dead_code))]
pub struct Entry {
    /// The function's name under `oxide`, such as `player.set_sneaking`.
    pub name: &'static str,
    /// Its Luau type.
    pub signature: &'static str,
    /// The feature it belongs to; empty for what no server can block.
    pub feature: &'static str,
    pub doc: &'static str,
}

const fn entry(
    name: &'static str,
    signature: &'static str,
    feature: &'static str,
    doc: &'static str,
) -> Entry {
    Entry {
        name,
        signature,
        feature,
        doc,
    }
}

pub const API: &[Entry] = &[
    entry(
        "has",
        "(name: string) -> boolean",
        "",
        "Whether this client has a feature (`\"ui\"`) or a function (`\"player.set_sneaking\"`). Lets a mod do without what an older client lacks.",
    ),
    entry(
        "blocked",
        "(feature: string) -> string?",
        "",
        "The server's reason for blocking a feature, or nil when it is not blocked. Nothing is blocked yet: servers cannot send blocks until the mod protocol exists.",
    ),
    entry(
        "events.on",
        "(event: string, handler: (...any) -> ()) -> number",
        "",
        "Calls `handler` at each `event`. Returns a handle for `events.off`. The events are listed below.",
    ),
    entry(
        "events.off",
        "(handle: number) -> boolean",
        "",
        "Stops a handler. True if it was listening.",
    ),
    entry(
        "timer.after",
        "(seconds: number, callback: () -> ()) -> number",
        "",
        "Calls `callback` once, `seconds` from now. Returns a handle for `timer.cancel`.",
    ),
    entry(
        "timer.every",
        "(seconds: number, callback: () -> ()) -> number",
        "",
        "Calls `callback` every `seconds`, at most twenty times a second. Returns a handle for `timer.cancel`.",
    ),
    entry(
        "timer.cancel",
        "(handle: number) -> boolean",
        "",
        "Stops a timer. True if it was waiting.",
    ),
    entry(
        "timer.now",
        "() -> number",
        "",
        "Seconds since the client's mods started. It only goes forward.",
    ),
    entry(
        "log.info",
        "(...any) -> ()",
        "",
        "Writes a line to the mod's log (`/mods log`). `print` does the same.",
    ),
    entry(
        "log.warn",
        "(...any) -> ()",
        "",
        "Writes a warning to the mod's log.",
    ),
    entry(
        "log.error",
        "(...any) -> ()",
        "",
        "Writes an error to the mod's log. It does not stop the mod.",
    ),
    entry(
        "storage.get",
        "(key: string) -> any",
        "storage",
        "The value saved under `key`, or nil.",
    ),
    entry(
        "storage.set",
        "(key: string, value: any) -> ()",
        "storage",
        "Saves a plain value (numbers, text, booleans, tables of those) under `key`; nil deletes it. A mod holds 256 keys and 1 MiB. Raises an error past either.",
    ),
    entry(
        "storage.delete",
        "(key: string) -> ()",
        "storage",
        "Forgets `key`.",
    ),
    entry(
        "storage.keys",
        "() -> { string }",
        "storage",
        "Every key the mod has saved.",
    ),
    entry(
        "client.version",
        "() -> string",
        "client.read",
        "The client's version, such as `1.1.2`.",
    ),
    entry(
        "client.platform",
        "() -> string",
        "client.read",
        "`windows`, `linux` or `macos`.",
    ),
    entry(
        "client.username",
        "() -> string",
        "client.read",
        "The player's name.",
    ),
    entry(
        "client.window_size",
        "() -> (number, number)",
        "client.read",
        "The window's width and height in pixels.",
    ),
    entry(
        "client.gui_size",
        "() -> (number, number)",
        "client.read",
        "The window's width and height in GUI units, which HUD layers draw in.",
    ),
    entry(
        "client.screen",
        "() -> string?",
        "client.read",
        "The name of the screen that is open (`chat`, `pause`, `inventory`, `menu`, ...), or nil while the player has control of the game.",
    ),
    entry(
        "client.in_world",
        "() -> boolean",
        "client.read",
        "Whether the player is in a world.",
    ),
    entry(
        "client.singleplayer",
        "() -> boolean",
        "client.read",
        "Whether that world is a singleplayer one.",
    ),
    entry(
        "client.server",
        "() -> string?",
        "client.read",
        "The address of the server joined, or nil.",
    ),
    entry(
        "input.bind",
        "(binding: { id: string, name: string?, default: string? }, pressed: () -> ()) -> ()",
        "input",
        "Gives the mod a key the player can change. `pressed` is called when the key goes down while the player has control of the game. `default` is a key by Beta's name (`R`, `LCONTROL`, `F6`); if something else already has that key the binding starts without one.",
    ),
    entry(
        "input.is_down",
        "(name: string) -> boolean",
        "input",
        "Whether one of the mod's bindings is held, or one of the game's controls: `forward`, `back`, `left`, `right`, `jump`, `sneak`. A control reads as the player holds it, before any mod's override, and as released while a screen is open.",
    ),
    entry(
        "input.key",
        "(id: string) -> string?",
        "input",
        "The name of the key a binding has now, or nil if it has none.",
    ),
    entry(
        "player.position",
        "() -> (number?, number?, number?)",
        "player.read",
        "The player's feet: x, y, z. Nothing outside a world, as with every `player` read.",
    ),
    entry(
        "player.look",
        "() -> (number?, number?)",
        "player.read",
        "Yaw and pitch in degrees.",
    ),
    entry(
        "player.velocity",
        "() -> (number?, number?, number?)",
        "player.read",
        "Blocks a tick: x, y, z.",
    ),
    entry(
        "player.on_ground",
        "() -> boolean?",
        "player.read",
        "Whether the player stands on something.",
    ),
    entry(
        "player.health",
        "() -> number?",
        "player.read",
        "Half hearts, 20 when full.",
    ),
    entry(
        "player.dimension",
        "() -> number?",
        "player.read",
        "0 in the overworld, -1 in the Nether.",
    ),
    entry(
        "player.sneaking",
        "() -> boolean?",
        "player.read",
        "Whether the player is sneaking, a mod's override included.",
    ),
    entry(
        "player.set_sneaking",
        "(sneaking: boolean?) -> ()",
        "player.move",
        "Holds the sneak control down (true) or up (false) whatever the player's key does, until it is called again; nil gives the control back. It stays held while a screen is open. If several mods hold it, the one that said so last wins.",
    ),
    entry(
        "chat.print",
        "(text: string) -> ()",
        "",
        "Adds a line to the player's own chat. Nothing is sent. `§` colour codes work.",
    ),
    entry(
        "chat.send",
        "(text: string) -> boolean",
        "chat.send",
        "Sends a line of chat as the player: at most 100 characters, 5 lines in 10 seconds. The player sees which mod sent it. False if it was not sent.",
    ),
    entry(
        "ui.hud",
        "(name: string, draw: (d: Canvas) -> ()) -> ()",
        "ui",
        "Adds a HUD layer, or replaces the mod's layer of that name. `draw` is called every frame the HUD is shown.",
    ),
    entry(
        "ui.remove_hud",
        "(name: string) -> boolean",
        "ui",
        "Removes a HUD layer. True if there was one.",
    ),
];

/// What the events give their handlers, in the order of `EVENTS`.
#[cfg(test)]
pub const EVENT_DOCS: [(&str, &str, &str); 5] = [
    (
        "tick",
        "()",
        "A twentieth of a second of play. Not sent outside a world or while singleplayer is paused.",
    ),
    (
        "frame",
        "(seconds: number)",
        "A frame is about to be drawn, `seconds` after the last.",
    ),
    (
        "join",
        "(world: { singleplayer: boolean, server: string? })",
        "The player entered a world.",
    ),
    ("leave", "()", "The player left the world."),
    (
        "chat",
        "(text: string)",
        "A line of chat arrived from the server (feature `chat.read`). Passwords in it are blanked.",
    ),
];

/// The canvas a HUD layer draws with.
#[cfg(test)]
pub const CANVAS: [(&str, &str, &str); 5] = [
    (
        "text",
        "(self: Canvas, x: number, y: number, text: string, color: number?, options: { shadow: boolean? }?) -> ()",
        "Draws text in the game's font with its shadow, in `0xRRGGBB` (white if left out). `§` colour codes work.",
    ),
    (
        "rect",
        "(self: Canvas, x: number, y: number, width: number, height: number, color: number?, alpha: number?) -> ()",
        "Fills a rectangle; `alpha` from 0 to 1.",
    ),
    (
        "measure",
        "(self: Canvas, text: string) -> number",
        "The width `text` would be drawn at.",
    ),
    ("width", "number", "The window's width in GUI units."),
    ("height", "number", "The window's height in GUI units."),
];

/// Whether this client has a feature or a function by this name.
pub fn has(name: &str) -> bool {
    API.iter()
        .any(|entry| entry.name == name || (!entry.feature.is_empty() && entry.feature == name))
        || name == "chat.read"
}

/// `oxide.d.luau`: the API's types, for an editor's completion and checking.
#[cfg(test)]
pub fn definitions() -> String {
    let mut text = format!(
        "-- The Oxide mod API, version {}.{}. Written by the client from its API list\n\
         -- (crates/oxide-client/src/modding/mod_api/registry.rs); do not edit it by hand.\n\n",
        API_VERSION.0, API_VERSION.1
    );
    text.push_str("export type Canvas = {\n");
    for (name, signature, doc) in CANVAS {
        text.push_str(&format!("\t-- {doc}\n\t{name}: {signature},\n"));
    }
    text.push_str("}\n\ndeclare oxide: {\n");
    text.push_str("\tapi: { major: number, minor: number, version: string },\n");
    text.push_str("\tmod: { id: string, name: string, version: string },\n");
    let mut namespace = "";
    for entry in API {
        let (space, function) = entry.name.split_once('.').unwrap_or(("", entry.name));
        if space != namespace {
            if !namespace.is_empty() {
                text.push_str("\t},\n");
            }
            if !space.is_empty() {
                text.push_str(&format!("\t{space}: {{\n"));
            }
            namespace = space;
        }
        let indent = if space.is_empty() { "\t" } else { "\t\t" };
        text.push_str(&format!(
            "{indent}-- {}\n{indent}{function}: {},\n",
            entry.doc, entry.signature
        ));
    }
    if !namespace.is_empty() {
        text.push_str("\t},\n");
    }
    text.push_str("}\n");
    text
}

/// The reference table of docs/MODDING.md, between its markers.
#[cfg(test)]
pub fn reference() -> String {
    let mut text = String::from("| Function | Feature | What it does |\n| --- | --- | --- |\n");
    for entry in API {
        text.push_str(&format!(
            "| `oxide.{}{}` | {} | {} |\n",
            entry.name,
            entry.signature.replace('|', "\\|"),
            if entry.feature.is_empty() {
                "none".to_owned()
            } else {
                format!("`{}`", entry.feature)
            },
            entry.doc.replace('|', "\\|")
        ));
    }
    text.push_str("\n| Event | Handler | When |\n| --- | --- | --- |\n");
    for (name, signature, doc) in EVENT_DOCS {
        debug_assert!(EVENTS.contains(&name));
        text.push_str(&format!("| `{name}` | `{signature}` | {doc} |\n"));
    }
    text.push_str("\n| Canvas | Type | What it does |\n| --- | --- | --- |\n");
    for (name, signature, doc) in CANVAS {
        let call = if signature.starts_with('(') { ':' } else { '.' };
        text.push_str(&format!("| `d{call}{name}` | `{signature}` | {doc} |\n"));
    }
    text
}
