# Oxide v1.2.0

## What's new?

- **Lua mods:** Oxide now runs mods. Open **Mods** from the title screen or the pause menu, then **Get Mods...** to install one with a click. Eight are ready to try:
  - **BetterWeather:** clouds with depth, and rain that falls only under the clouds that bring it.
  - **Better Night Sky:** real stars and planets, moon phases, comets, eclipses and the odd visitor.
  - **BetterLight:** coloured light, with a soft glow around torches, lava and lamps.
  - **Better Leaves:** bushier trees with falling leaves.
  - **Rei's Minimap**, **Cave Sounds** (on servers), **ToggleSneak** and **NoFog**.
- **Write your own mods:** The [modding guide](https://github.com/OldSchoolMinecraft/Oxide/blob/main/docs/MODDING.md) covers the API, which may still change between releases.
- **See up to 128 chunks in singleplayer:** Land far away is drawn in less detail. Servers keep Beta's render distances.
- **Raytraced audio:** Walls muffle sounds, caves echo and rain drums on the roof. It is off by default: turn it on under **Options > Oxide Settings > Raytraced Audio...**
- **Voice chat (experimental):** Hear nearby players from where they stand. Hold **V** to talk. The server needs HydraProtocol 1.5 or later.
- **Player list:** Hold **Tab** to see who is online, with their heads and connection bars. Servers without an up-to-date HydraProtocol plugin show only the players near you.
- **Name completion:** Press **Tab** in chat to complete a player's name.
- **Music & Sounds screen:** Separate volumes for music, records, weather, blocks, creatures, players and ambience.
- **Five new emotes**, making 22.
- **Chat Omega:** An option in Oxide Settings that puts the Ω before Oxide players' chat messages. It is off by default.

## Changes

- Flight speed (hold and scroll) moved from **Tab** to **G**, as Tab now opens the player list.
- Servers can choose which emotes they allow. Oxide tells you in chat when one is refused.

## Fixes

- You can now hear other players placing blocks on servers.
- Water, lava and leaf updates no longer redraw parts of the world that look the same, so new worlds finish drawing sooner.
- `oldschoolminecraft.net` is now recognised as the same server as `os-mc.net` in the server list.
