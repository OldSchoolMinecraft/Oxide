# Oxide v1.1.4

## What's new?

- **Oxide players:** A player on the Oxide client has a white Ω before their name, on servers that run the HydraProtocol plugin.

## Bug fixes

- Fixed chat links not opening when the server broke a long address over two chat lines. Either piece now opens the whole address.
- Fixed tall grass standing in the middle of its block. It is now set off to one side and a little into the ground, as in Beta. Flowers stay in the middle, as in Beta.
- Fixed MobDisguise's player disguise (`/md p <name>`) not showing on your own player. In third person you now wear that player's skin, as you already wore a mob's, and `/md` gives you your own back.
- Fixed dropped and held grass blocks keeping bright sides in the dark.
- Fixed dropped slabs, stairs and fences being lit the same on every side.
- Fixed the double slab having no name in the item list. It is now called Double Step.

## Notes

- Server owners: the Ω needs an up-to-date HydraProtocol plugin to show for every Oxide player. With an older plugin it shows only for players who have a pet or Classic Walk on.
