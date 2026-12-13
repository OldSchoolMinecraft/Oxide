# ToggleSneak

Makes the sneak key a switch: press it and you sneak until you press it again. Opening
chat or the inventory leaves you sneaking.

It follows the key you have given Sneak under **Options > Controls**, whatever that is.
There is no key of its own to bind.

This is a port to Oxide's Lua mod API of **ToggleSneak 1.1.1 for Minecraft Beta 1.7.3 by
Melanchrom**, a ModLoader mod. None of its code or files is here: the original was Java
against Minecraft's classes, and this is 30 lines of Luau against `oxide`.

## Install

Copy this folder into `mods/local/` in Oxide's data folder (`%LOCALAPPDATA%\OxideClient` on
Windows, `~/.local/share/oxide-client` on Linux, `~/Library/Application Support/OxideClient`
on macOS), so that `mods/local/toggle-sneak/mod.json` exists, and start the client.
`/mods` in chat lists what is loaded.

To hold the key to sneak again, switch the mod off: `/mods disable toggle-sneak`, or the
Mods screen.

## Differences from the original

- The original had a separate Toggle Sneak key (Left Control by default) beside the sneak
  key, and while the toggle was on the sneak key worked the other way round: holding it
  stood you up. Since 1.2.0 of this port the sneak key itself is the switch and there is no
  second key. Versions before that kept the separate key, on G.
- Sneaking is switched off when you join a world, as well as when the client starts.

## Credit and licence

The original mod is Melanchrom's, and its readme reserves its distribution to its author.
This port shares no code with it, but if you publish it, credit the original and check
with its author first.
