# Oxide v1.1.4

## What's new?

- **Oxide players:** A player on the Oxide client has a white Ω before their name, on servers that run the HydraProtocol plugin.
- **Bulk crafting:** Shift-click the crafting result to repeat the same recipe until you run out of materials or inventory space. ([#14](https://github.com/OldSchoolMinecraft/Oxide/issues/14))
- **Furnace shortcuts:** Shift-click smeltable items into the input slot and fuel into the fuel slot. ([#22](https://github.com/OldSchoolMinecraft/Oxide/issues/22))

## Bug fixes

- Fixed oversized item stacks splitting incorrectly when shift-clicked on servers.
- Fixed unnecessary CPU use while waiting for the window to redraw, notably on Wayland. The F3 panel now shows Oxide's CPU usage as a share of total CPU capacity, with main-thread usage listed separately. ([#23](https://github.com/OldSchoolMinecraft/Oxide/issues/23))
- Fixed chat links not opening when the server broke a long address over two chat lines. Either piece now opens the whole address.
- Fixed tall grass standing in the middle of its block. It is now set off to one side and a little into the ground, as in Beta. Flowers stay in the middle, as in Beta.
- Fixed MobDisguise's player disguise (`/md p <name>`) not showing on your own player. In third person you now wear that player's skin, as you already wore a mob's, and `/md` gives you your own back.
- Fixed dropped and held grass blocks keeping bright sides in the dark.
- Fixed dropped slabs, stairs and fences being lit the same on every side.
- Fixed the double slab having no name in the item list. It is now called Double Step.

## Notes

- Server owners: update HydraProtocol to show the Ω badge beside other Oxide players. Older plugin versions won't show the badge.
