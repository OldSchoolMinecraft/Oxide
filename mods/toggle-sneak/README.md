# ToggleSneak

A key that turns sneaking on and off. While it is on, the sneak key works the other way
round: holding it stands you up. Opening chat or the inventory leaves you sneaking.

This is a port to Oxide's Lua mod API of **ToggleSneak 1.1.1 for Minecraft Beta 1.7.3 by
Melanchrom**, a ModLoader mod. The behaviour is the original's. None of its code or files is
here: the original was Java against Minecraft's classes, and this is 20 lines of Luau
against `oxide`.

## Install

Copy this folder into `mods/local/` in Oxide's data folder (`%LOCALAPPDATA%\OxideClient` on
Windows, `~/.local/share/oxide-client` on Linux, `~/Library/Application Support/OxideClient`
on macOS), so that `mods/local/toggle-sneak/mod.json` exists, and start the client.
`/mods` in chat lists what is loaded.

## Key

The toggle starts on **G**. The original used Left Control, which is Oxide's Zoom key.
Change it in chat:

```
/mods bind toggle-sneak toggle LCONTROL
```

Keys go by Beta's names (`R`, `LCONTROL`, `CAPITAL`, `F6`); `none` leaves it without a key.
A key the game or another mod already uses is refused, so free it first.

## Differences from the original

- The default key, as above.
- When the toggle is off the mod leaves the sneak control to the game, rather than setting
  it from the key each tick. What the player gets is the same.

## Credit and licence

The original mod is Melanchrom's, and its readme reserves its distribution to its author.
This port shares no code with it, but if you publish it, credit the original and check
with its author first.
