# Oxide v1.1.2

## What's new?

- **Creative mode:** Singleplayer worlds can be made in Creative mode with the new **Game Mode** button on Create New World, or switched with `/gamemode`. Blocks break at a click, nothing you use is used up, a double tap of jump flies, and the inventory key opens the Creative inventory, which holds Beta 1.7.3's blocks and items.
- **Creative Menu:** **Options > Oxide Settings > Creative Menu** chooses between release 1.6.4's Creative inventory, with its tabs and search, and release 1.0's single list.
- **Languages:** **Options > Language** lists release 1.6.4's languages and draws the menus, container titles and item names in the one you choose. Oxide's own screens stay in English.
- **Discord status:** Discord shows that you are playing Oxide: in the menus, in singleplayer with the world's name, or in multiplayer with the server's address. **Options > Oxide Settings > Discord Status** turns it off.
- **Pets screen:** **Options > Oxide Settings > Pets...** shows every pet as it looks in the world. Click one to have it, type its name, click a colour to colour the name, and set its age.
- **New pets:** Eight rabbits, five parrots that dance while music plays, Mr Chonks the cat, a mini enderman, a mini Herobrine, a mini ender dragon, a red dragon, and Mini Me, who wears your skin and plays your emotes with you.
- **Livelier pets:** A pet waiting beside you now looks at nearby mobs and players, takes a stroll and then settles down.
- **Pets in multiplayer:** Other Oxide players see your pet and its name on servers that run the HydraProtocol plugin.
- **New emotes:** Club Dance, Gangnam Style, Hip Hop, Party Dance, Head Pop and Smoking. Head Pop and Smoking hold until you sneak or play another emote, and you can walk about with them; choose Smoking again for another puff.
- **Emotes in first person:** Smoking and Sit are seen through your own eyes instead of turning the camera round.
- **More emote files:** Player Animation Library emote files now work in the `emotes` folder, as Emotecraft's do.
- **Server list:** The Multiplayer screen is laid out as release 1.6.4's server list is, and keeps the Legacy Tracker's icons, featured servers and player lists.
- **Item Tooltips:** **Options > Oxide Settings > Item Tooltips** chooses how item names are drawn on every screen: Classic is Beta 1.7.3's box, Modern is release 1.6.4's.
- **Dropped Items:** **Options > Oxide Settings > Dropped Items** chooses between Beta's flat dropped items and 3D ones that turn as dropped blocks do.
- **Classic Walk:** **Options > Oxide Settings > Classic Walk** gives your player the classic walking animation. Other Oxide players see it on servers that run the HydraProtocol plugin.
- **Sleeves in first person:** Your empty hand now shows the second layer of your skin's arm.
- **Video Settings hints:** Every option on the Video Settings screen says what it does while the pointer is on it.
- **Performance:** Singleplayer worlds with many mobs, arrows and dropped items run faster, and the Far Lands load with less stutter.

## Bug fixes

- Fixed mob spawners doing nothing in singleplayer. The cage now shows the mob the spawner makes, and a spawner you place makes pigs, as in Beta.
- Fixed sand and gravel hanging in the air for the first seconds of a new world.
- Fixed blocks being placed where a mob, a boat or a minecart stands.
- Fixed tall grass, torches and other blocks that break at once not breaking on every click.
- Fixed the clock showing an empty ring with texture packs whose clock has no face, Faithful x64 among them.
- Fixed gaps along the edges of held and dropped items with HD texture packs.
- Fixed stars showing as holes in screenshots taken at sunset.
- Fixed long emote names being cut short on the wheel: the name of the emote you point at is now written in full.
- Fixed the underside of an emote's models, such as the hat's, being drawn back to front.

## Notes

- Discord status is on by default and names your world or the server you are on. Turn it off under Oxide Settings if you would rather not share that. Discord's desktop app must be running on the same computer.
- Languages, the Creative inventory's textures and the pets' textures are downloaded the first time they are needed. `--offline` stops this; the Creative inventory and the pets are then drawn in plain colours.
- Server owners: other players' pets, Classic Walk and staff flight need an up-to-date HydraProtocol plugin. Staff flight is now given by the server's own `oxide.staff.flight` permission.
- Existing worlds, settings and texture packs are kept, and so is the pet you chose.
