# Oxide player guide

[Download Oxide](https://github.com/OldSchoolMinecraft/Oxide/releases) · [Build from source](../README.md#build-from-source)

- [Launch options](#launch-options) and [controls](#controls)
- [Emotes](#emotes) and [pets](#pets)
- [Creative mode](#creative-mode) and [server list](#server-list)
- [Item tooltips](#item-tooltips), [music and sounds](#music-and-sounds), [languages](#languages) and [Discord](#discord)
- [Raytraced audio](#raytraced-audio) and [voice chat](#voice-chat)
- [More features](#more-features) and [development](#development)

## Launch options

Oxide opens on its [main menu](images/main-menu.png).
Run `oxide-client --help` (`oxide-client.exe --help` on Windows) for all options.
If you use Cargo, put the options after `--`.

```bash
cargo run --release --locked -p oxide-client -- --username Alex
```

| Option | What it does |
| --- | --- |
| `--username Name` | Sets your player name. Without it, Oxide asks for one before the main menu and offers the last one you typed |
| `--server host:port` | Joins a server directly |
| `--graphics-backend vulkan` | Selects `auto`, `vulkan`, `dx12`, `opengl` or `metal` |
| `--assets path` | Uses textures from a Beta game folder, JAR or ZIP |
| `--pet-textures path` | Imports [pet textures and sounds](#pet-textures-and-sounds) |
| `--sounds path` | Uses sounds from a legacy `resources` folder |
| `--mute` | Turns sound off |
| `--offline` | Disables downloads of textures, sounds and languages |

Oxide downloads the default textures (about 450 KB) once. For sounds and music,
it checks beside the executable and in your existing Minecraft installation.
If it finds none, it downloads about 26 MB and plays sounds as they arrive.
Offline, you can use the built-in Legacypack or your own texture pack.

## Controls

| Key | Action |
| --- | --- |
| WASD, Space, Shift | Move, jump, sneak |
| Left / right mouse | Mine or attack / place or use |
| 1–9, mouse wheel | Select hotbar slot |
| E, Q | Inventory, drop item |
| T, / | Chat, command |
| Tab (hold) | List the players online |
| Tab (in chat) | Complete a player's name; press again for the next |
| Left Ctrl | Zoom |
| B (hold) | Emote wheel: move the mouse to pick, let go to play; scroll or use arrows to turn pages; Manage arranges slots and shortcuts |
| M, Z, X, C | Minimap settings, zoom, large map, add waypoint, with the [Oxide Minimap mod](../mods/oxide-minimap/README.md) |
| O, R, U | Item list, recipes, uses (in a container) |
| F1, F2, F3, F5 | Hide HUD, screenshot, debug screen, camera view |
| F6 | 360 camera on or off: the mouse circles the camera all the way round you, over the top and under, and you keep facing the way you were |

Keys can be changed under **Options > Controls**. **More Keys** there has the second page:
the function keys and the hotbar's. Game controllers work too.
The **Sensitivity** slider under **Options** matches Beta 1.7.3 Java's mouse
look curve and ranges from **\*yawn\*** to **HYPERSPEED!!!**.

## Emotes

Hold **B** for the emote wheel. Other Oxide players see your emotes on servers that run
HydraProtocol.

The wheel opens on its first page, which holds the emotes you use most; every other emote is
on the pages after it. Mouse-wheel scrolling still turns pages, including multiple notches.
You can also click **< / >** in the middle, or press **Left / Right** or **Page Up / Page Down**.
Trackpad swipes turn one page after a deliberate movement; continuing momentum does not race
through pages. Pause briefly before another swipe. Dragging slots still works as before.

Click **Manage** in the wheel (or press **Enter**) for an organizer that stays open after you
release B. Click an emote, navigate to any page, then click its destination: occupied slots swap,
and empty slots receive it. An extra **New page** is available while an emote is selected.
**Cancel selection** leaves it in place. **Move page < / >** moves the entire page, and
**Make first** sets the page that opens with the wheel. **Undo move** reverses recent slot or
page moves. Changes save automatically; **Done** or **Escape** closes the organizer.

Each emote has a **Bind key** button. Click it and press a key for direct access during gameplay,
without opening the wheel. Existing game controls, mod keys, SinglePlayerCommands bindings and
other emote shortcuts are protected from conflicts. **Escape** cancels binding; **Delete** or
**Backspace** clears it. Shortcuts stay with their emotes when pages move, ignore key repeat,
and do not activate while typing in menus or chat. If a game control later takes a shortcut's
key, that game control wins; choose another emote key in Manage.

Some emotes are held when they end, such as a drink or a smoke. You can walk and crouch with
them. Choose the same emote again for another sip or puff, and tap your Sneak key to put it away.

### Emote editor (debug builds)

The emote editor is a developer's tool: it is only in
builds made without `--release`. Right click an emote on the wheel to open it in the editor,
or right click an empty slot for a new one. In the editor:

- Click a limb on the player (or its name on the left) to choose it; drag in the view to turn
  the camera, scroll to move it in and out.
- Drag a value on the right sideways to change it (Shift for fine steps, the mouse wheel for
  whole steps, right click to reset). Each change sets a key at the playhead. Limbs and the
  torso bend in the middle as well as turn.
- Drag along the timeline to move the playhead, or drag a key to move it in time.
- Space plays, the arrow keys step, Delete removes the chosen limb's keys at the playhead,
  Ctrl+C / Ctrl+V copy and paste a pose, Ctrl+Z / Ctrl+Y undo and redo, Ctrl+S saves.

- **Import** converts another program's animation to fit the player: a binary `.fbx` or a
  `.glb` (binary glTF; its first animation) put in the `emotes` folder, or dropped on the
  window. The skeleton's joints are found by name
  (Unreal, Mixamo, 3ds Max Biped and Blender-style names are known) and its motion is refitted to the
  player's proportions and bends. Blockbench's own bending player (`right_arm` with
  `right_arm_bend` under it) is read as it is, but export it as animation JSON where you can:
  Blockbench can write an `.fbx` with the motion missing. **Blend end to start**, under **Clip**, closes a motion that
  does not quite loop.

Emotes are saved as `.json` files in the `emotes` folder of the client's data folder, and files
dropped there (Emotecraft's and Player Animation Library's too) appear among the wheel's emotes
the next time it opens. The
file format is described at the top of `crates/oxide-client/src/entity/emote.rs`.

### Custom models

An emote can bring models with it: a hat, something in the hand, a chair.
Make the model in [Blockbench](https://www.blockbench.net) as a *Bedrock Entity*, export its
geometry (`name.geo.json`) and texture (`name.png`), and put both in `emotes/models`. In the
editor choose **Add model**, then what it rides on (the head, a hand, the hips, ...). A model
is drawn where it was made, over a player standing at the origin, so model it over Blockbench's
player and it will sit right. Groups named after the player's own (`head`, `rightArm`,
`right_forearm`, ...) ride that part by themselves. The model's own groups can be keyed like
limbs. Textures are drawn at up to 64 by 64 pixels; larger ones are scaled down.

## Pets

**Options > Oxide Settings > Pets...** opens the Pets screen. Every kind of pet is there in a
grid, drawn as it looks in the world: click one to have it, or **OFF** for none. A kind that
comes in several coats (the cats, the rabbits, the parrots) shows them in a row under the
grid, to click the one you want. Beside the grid the one you chose turns about under its
name, at its true size against the others. Under them are its name and **Pet Age**.

### Pet types

The pets are the tuxedo, tabby and siamese cats and the ocelot of Minecraft 1.6.4, backported
with that release's model, a pig, a sheep, a cow, a chicken, and a mini ghast. **Pet Age**
makes yours a young one, drawn as 1.6.4 draws young animals (a young mini ghast is simply
smaller). The pet follows you: it walks after you, runs when you
get ahead, swims, jumps up blocks, and appears beside you again when it is left far behind. A
cat also creeps beside you while you sneak, and sits down when you stand still for a few
seconds; a chicken flutters down from a height. The mini ghast does not walk at all: it flies
after you and hovers beside your shoulder, bobbing, and rises over what is in its way. It keeps
out to your side: it does not fly into you or settle over your head, and it backs away when you
walk at it.

A fifth cat is Oxide's own: **Mr Chonks**. He is white with a few blobs of ginger on his
back, ginger over the top of his head and down to his green eyes with a white blaze between,
ginger ears, and a tail ringed ginger and white. His model is his own too: the cat's, with a
body half as wide again, legs set wider under it and a thicker tail. He does everything the other cats do. His coat is
Oxide's own (`assets/pets/mr_chonks.png`), and is downloaded with the other pets' textures.

Four more are animals of the Aether mod, drawn as the mod's models draw them: the **Flying
Pig** (the phyg) and the **Flying Cow**, which are mini and fly as the mini ghast does, beating
their wings, and the **Sheepuff** and the **Aerbunny**, which walk, and puff up and float down
when they fall.

Eight are rabbits, as Minecraft 1.8.9 has them, drawn with that release's model: brown, white,
black, black and white, gold, and salt and pepper, and with them **Toast** and the **Killer
Bunny**, which is as gentle a pet as the rest. A rabbit does not walk: it follows you in hops,
low ones beside you and long bounds when you get ahead, and leaps up a block that is in its
way. A young one keeps its full-sized head on a body half the size.

Five are parrots, as Minecraft 1.12 has them, drawn with that release's model: red, blue,
green, cyan and grey. A parrot flies beside your shoulder, beating its wings. While there is
music to hear, it comes down to the ground beside you and dances, as Minecraft's parrots do
by a jukebox: its head rocking and the whole bird circling. Music is a record playing in a
jukebox within 32 blocks, or the game's own music, at a volume above nothing. It flies up
again to follow you when you move off, and when the music ends.

**Dogs** are in debug builds only: a release build has none, on its Pets screen or beside
anyone. They are a resource pack's, the Better Dogs pack by MrBlueYeti, whose models and
textures are its author's, so they are neither part of Oxide nor downloaded by it; in a debug
build you bring the pack in yourself. Drop its folder or its ZIP on the Pets screen, or start
Oxide once with
`--pet-textures <the pack's folder or ZIP>`. A **Dog** square then joins the grid. There are
over a hundred dogs, so they have a screen of their own, which that square opens: **Dogs**.
On its left are the pack's breeds by name (labs, huskies, corgis, pugs, dalmatians and more
than thirty others), a screen's worth at a time; the mouse wheel and the two arrows beside
the list go through them. Click a breed, and its colors are in a row under the list, each
drawn as it looks: click the one you want. The chosen dog turns under its name on the right.
**Done**, or Escape, goes back to the Pets screen for its name and age. A dog is
drawn with the pack's own model for its breed and moves as the pack has it move, ears, tail
and tongue. It follows you as a cat does, sits down beside you when you stay, and sits with
its head on one side when you pat it. Without the pack there are no dogs: none on the Pets
screen, and another player's dog is drawn only if you have the pack too. The pack's glowing
eyes, collars and wolf armor are not drawn.

Three walk upright, all at half their size. **Mini Me** is you over again: the player's own
model in your own skin, just under a block tall. When you play an emote it plays the same
one, begun at the same moment, so the two of you keep time, and it stops when you stop. The
**Mini Herobrine** is the same model in Herobrine's skin. With **Pet Age** on Young either is
the baby: its body half the size again, under a head nearly as large as before. The **Mini
Enderman** is Minecraft 1.6.4's enderman, drawn with that release's model: long thin limbs
that swing half as far as yours, a jaw under its head, and eyes that glow in the dark. Purple
portal particles drift into it, two every tick, as they do into Minecraft's enderman; they
follow the **Particles** setting.

Two are dragons. The **Mini Ender Dragon** is Minecraft 1.6.4's ender dragon at an eighth of
its size, drawn with that release's model: it beats its wings, slower the faster it flies,
works its jaw, banks into its turns, and its neck and tail curve along the way it has come.
Its eyes glow in the dark. The **Red Dragon** is the dragon Minecraft never got: the same
model in red, with horn-colored bones and amber eyes. Both fly beside you as the mini ghast
does, and a young one is smaller.

### Pet names

Use **Name** to display a name above your pet. Type it on the Pets screen, and click one
of the sixteen colors under it to color what you type next: that puts `&` and the color's
digit where the cursor is, as chat colors are written, so `&6Sir &bTom` shows a gold "Sir" and
an aqua "Tom", and `&r` goes back to white. The digits are `0` to `9` and `a` to `f`. The
picture shows the name as it will look over the pet while you type. Leave it empty for none.

### Patting a pet

Sneak and right-click a pet with an empty hand to pat it: your arm swings, it
turns to look at you, and hearts rise about it as they do about an animal in love in later
Minecraft: seven at once, and one more every half second while you hold the button. A pig, a
sheep, a cow, a chicken, a flying pig, a flying cow, a sheepuff or a dog answers with Beta's
own sound for it. A cat purrs and a mini enderman makes an enderman's sound; Beta has neither,
so those are a later Minecraft's (see [Pet textures and sounds](#pet-textures-and-sounds)), and are heard once you
have them. Some make more of it:

- a cat or a dog sits down and holds its head on one side;
- a rabbit hops where it is;
- a chicken beats its wings;
- a sheepuff and an aerbunny puff up;
- a **mini ghast turns into a happy ghast**, grown or young: its tears are gone, its brows
  are up and it smiles, its tentacles are the short ones of Minecraft 1.21.6's happy ghast,
  and it has that ghast's voice (a young one a ghastling's). It stays one for half a minute
  after its last pat. The face is Oxide's own, painted over the ghast's own texture, so it
  needs no file and a texture pack's ghast wears it too. Without the happy ghast's sounds
  it moans as Beta's ghast does.

Every pet can be patted but the two that are people, Mini Me and the Mini Herobrine, and the
parrots, which are on the wing. Another player's pet can be patted as well as your own.
Without sneaking, or with something in your hand, the click does what it always did, so a pet
in the way never stops you building or eating. Other players see your arm swing and, where
they see your pet at all, your own cat or dog sit, rabbit hop or ghast turn happy, but not the
hearts.

A pet cannot be hurt, and it is your own client that moves it. On servers that run
HydraProtocol other Oxide players see it beside you, with its name; on any other server only
you do.

### Pet textures and sounds

The cats', the rabbits', the enderman's and the dragon's textures
are Minecraft's and the Aether animals' are the Aether mod's; none is part of Oxide, and nor
is Herobrine's skin. Nor are the sounds the patted make that Beta has none for: a cat's purr,
an enderman's idle sound, and a happy ghast's and a ghastling's voices. On launch the client
downloads what it does not have into `pets` in its data folder (`pets/cat`, `pets/rabbit`,
`pets/parrot`, `pets/aether`, `pets/dragon`, `pets/enderman`, `pets/herobrine` and
`pets/sounds`), as it downloads the default textures. Mr Chonks's coat, which is Oxide's
own, comes with them. A file already there is never replaced, so your own drawings stay, and
`--offline` downloads nothing.

The sounds are `cat/purr1.ogg` to `purr3.ogg`, `enderman/idle1.ogg` to `idle5.ogg`,
`happy_ghast/ambient1.ogg` to `ambient14.ogg` and `ghastling/ambient1.ogg` to `ambient7.ogg`
in `pets/sounds`. `--pet-textures <a Minecraft JAR>` copies them, where the JAR is one a
launcher installed (Minecraft 1.21.6 or later has them all), out of that launcher's assets
beside it (the Minecraft launcher's, MultiMC's or Prism's `assets` folder).

Without the download, the first time a pet is shown the client looks for the cats' in the
versions the Minecraft launcher has installed (releases 1.2 to 1.13 first, which have the cats
as 1.6.4 drew them). To choose the source yourself, start the client once with
`--pet-textures <path>`, or drop the file on the Pets screen: a Minecraft 1.2 or
later JAR or a resource pack ZIP for the cats, the enderman and the dragon (1.8 or later has
the rabbits too, and 1.12 or later the parrots), the Aether mod's ZIP (Aether 1.02 for Beta
1.7.3) for its animals.

### Custom pet textures

The cats' four files are `ocelot.png`, `black.png`, `red.png` and `siamese.png`, 64 by 32
pixels each (larger ones are scaled down), and your own drawings in their place work too. A
pet with no texture is drawn in plain colors. Mr Chonks's coat is `mr_chonks.png`, beside
them in `pets/cat` and laid out the same way: your own drawing in its place repaints him.

The rabbits' eight files are `brown.png`, `white.png`, `black.png`, `white_splotched.png`,
`gold.png`, `salt.png`, `toast.png` and `caerbannog.png`, 64 by 32 pixels each as the cats'
are.

The parrots' five files are `parrot_red_blue.png`, `parrot_blue.png`, `parrot_green.png`,
`parrot_yellow_blue.png` and `parrot_grey.png`, 32 pixels square each.

The enderman's two files are `enderman.png` and `enderman_eyes.png` (what of it glows), 64 by
32 each. Herobrine's is `herobrine.png`, a player's skin: 64 pixels square as skins have been
since release 1.8, or 64 by 32 as they were before. Any skin put there under that name is
worn by the pet; without one it wears the default skin.

The dragon's two files are `dragon.png` and `dragon_eyes.png` (what of it glows), 256 pixels
square. The red dragon has no file of Minecraft's: it is the ender dragon's texture painted
red. To give it a texture of your own, put a `red.png` in `pets/dragon`, laid out as
`dragon.png` is, and a `red_eyes.png` for its glow if you want another.

## Creative mode

**Create New World** has a **Game Mode** button: Survival or Creative. A world already made
changes with `/gamemode creative` and `/gamemode survival` (or `/gamemode` alone, which
switches to the other). The mode is kept in the world's `level.dat` as `GameType`, as release
1.6.4 keeps it; Java Beta 1.7.3 ignores it.

Creative mode is 1.6.4's, in Beta's world:

- Nothing hurts you but falling out of the world and `/kill`, and monsters leave you alone.
  The health, air and armour bars are hidden.
- Blocks break at a click and drop nothing; held, another breaks every few ticks. A sword in
  the hand breaks nothing.
- What you use is not used up: blocks, food, buckets, tools. The bow needs no arrows.
- Tap jump twice to fly: jump rises, sneak sinks, and landing ends the flight.
- You reach 5 blocks instead of 4, and the middle mouse button takes the block you look at.
- The inventory key opens the Creative inventory: 1.6.4's tabs (Building Blocks, Decoration
  Blocks, Redstone, Transportation, Miscellaneous, Foodstuffs, Tools, Combat, Materials), a
  search, and your own inventory with a slot that destroys what is put in it. Only Beta
  1.7.3's blocks and items are in it, in 1.6.4's tabs and order. Click an item to take one,
  Shift-click for a stack, a number key to put a stack in that hotbar slot.

The screen is laid out as 1.6.4 lays it out and drawn from 1.6.4's own textures: its tabs
(Brewing's place stays empty), backgrounds and scroll bar. Those are Mojang's and are not part
of Oxide: the first time the screen is opened the client fetches them from Mojang's servers,
out of 1.6.4's 5 MB jar, into `creative` in its data folder. Until they are there, and with
`--offline`, the same screen is drawn from flat colors.

**Options > Oxide Settings > Creative Menu** chooses between that screen (**1.6.4**) and
release 1.0's (**1.0**): one list of every block and item, eight across and nine down, with
a scroll bar beside it and your hotbar under it, and nothing else. It has no tabs, no search
and none of your other slots. The list is 1.0's own, in 1.0's order, with only what Beta
1.7.3 has. Click an item to take one, Shift-click for a stack; click it again for one more,
right-click for one less. It behaves as 1.0's does, quirks and all: it tells an item by its
kind alone, so red wool held over white wool is one more red; Shift-click does nothing on
the hotbar; and what you hold when you shut it is thrown, not kept. It is drawn from 1.0's
own `allitems.png`, fetched from Mojang's servers out of 1.0's jar the first time it is
opened, and from flat colors until then.

What 1.6.4 keeps out of its tabs is out here too (fire, fluids, the monster spawner, and the
like); HowManyItems and `/give` still have them. A monster spawner you place makes pigs, as
in Beta, where pigs can spawn: on grass in the light.

## Server list

**Multiplayer** is laid out as Minecraft 1.6.4's server list is: its title, slots 36 pixels
high in a list 220 wide, the one you chose in a grey box, and under the list its two rows of
buttons where 1.6.4 has them. Each slot has the server's name, a line of what it says of
itself with the players at its right, and its address under that.

What the Legacy Tracker knows of a server is kept in that shape. Its icon is at the slot's
left, and a featured server has a gold star and name. Point at the player count for the list
of players (scroll it with the wheel). The bars at the slot's top right are how the tracker
fares for that server, which a note says when you point at them: all five for a server it
lists, three for its last answer kept from before, none for one it does not list, and crossed
out when it cannot be reached. The arrow beside a slot opens the server's full description
under it, with **Auto Login...** for that server.

After the featured servers and your own come the servers that are online now, run the
HydraProtocol plugin and have chosen to be listed. They come and go as they start and stop, so
to keep one, add it with **Add server**. Server owners turn this on with
`server-list.enabled` in the plugin's config.

## Playing with friends

You can open a singleplayer world to friends, who join it straight from their own Oxide. No
server is needed: your game runs the world for everybody. Each of you needs the same version
of Oxide with this feature. The browser version cannot host or join.

**To host**, open your world, press Escape and choose **Open to Friends**, beside **Mods...**, then
**Open World**. Nothing has to be filled in. Oxide first looks for a way to let friends in, which
can take some seconds; then press **Copy Invite** and send it to your friends privately: whoever has
it can try to join. **New Invite** makes the old one worthless. The screen lists your guests, whom
you can kick or ban. A ban also ends the invites given out before it, so copy the new one for
the others. The world stays open until you press **Stop Hosting** or leave it, and it does not
pause while it is open.

**To join**, choose **Multiplayer > Join a Friend**, paste the invite and press **Join**. If the
connection drops, your game tries to go back by itself a few times. The host's world keeps your
place and inventory for the next visit. It knows you by a key your game keeps, not by your
name, so a new installation of Oxide starts you afresh.

### Your IP address

A host chooses the kind of connection under **Open to Friends > Connection...**. A guest is only
asked when the invite names a relay, or when Relay Only was chosen before.

- **Connection: Direct** is the usual choice. You and the other side see each other's IP
  address, as may anybody the invite is passed on to. An IP address tells roughly where you are
  and can be used to attack your connection, so only play with people you trust.
- **Connection: Relay Only** sends everything through a relay. The players do not see each
  other's address, but whoever runs the relay sees everybody's, and that may be the host. What
  is said between the games is encrypted, so the relay cannot read it.

With a direct connection and no relay, Oxide's meeting server (`micro.os-mc.net`, UDP port 25571)
sees the addresses of host and guests as well. It uses them only to tell the two games of each
other, forgets them within a minute or so of last hearing from them, and never carries or sees the
game. Relay Only does not use it.

Oxide says this before you first host or join.

### When a direct connection does not work

Oxide asks your router to let guests in (UPnP and NAT-PMP). Where it will not, the meeting server
tells both games of each other at the same moment, so that each opens its own router to the other
("hole punching"). That works with most home routers without changing anything on them.

It often does not work if one of the two is on a network that gives every connection a new port, as
some mobile, company and shared provider networks do. Then either turn on UPnP in the host's router
or use a relay, through which everything goes. **Oxide has no relay of its own**: somebody has to run
one and give its address to the host, who types it into **Relay address** under **Connection...**.
The invite carries it to the guests.

If the meeting server cannot be reached, the host's screen says so and why the router stayed shut.

The relay is a small program for a computer with a public address. Build and run it with:

```bash
cargo run --release -p oxide-p2p --bin oxide-relay
```

It listens on UDP port 25571, which must be open in the firewall. `--help` lists its limits.
With `--introduce-only` it is a meeting server instead, as the one Oxide uses.

### Mods

A world's mods go along with it. Before you enter, Oxide shows which mods the world needs, with
their versions and sizes, and nothing is downloaded or run until you press **Allow and Join**.
They are checked against what the host listed, kept in `mods/cache`, and run in the same
sandbox as any other mod, only while you are in that world. If one needs another version of
Oxide, you are told so instead of joining.

Mods that change only your own game, such as Better Leaves or Better Night Sky, can be switched
on and off at any time under **Mods...** in the pause menu, whether you host or visit. Those that
go with the world or can change it are marked **Locked** there until you leave the world or stop
hosting.

### What is different from a server

- The whole party is in one dimension: when the host takes a portal, everybody goes along.
- A modded machine's own screen opens only for the host.
- Guests see a mod's blocks, but not always the shape they take in one place, such as a pipe's.
- Oxide does not check guests for flying. Kick or ban whoever spoils the game.

## Item tooltips

**Options > Oxide Settings > Item Tooltips** chooses how the name of the item under the pointer
is drawn, on every screen that names one: your inventory, chests and the other containers,
the Creative inventory, HowManyItems and its recipes, and the Pets screen's notes. The other
notes that appear under the pointer are drawn in the same box: the list of players when you
point at a server's player count, and the hints of the Video Settings and Performance
screens, where every option says what it does while the pointer is on it. A hint is beside
the pointer and follows it, as a button's tooltip does in later Minecraft: a little to its
right and above it, or to its left where the screen ends.

- **Classic** is Beta 1.7.3's: the name in white on a plain dark box.
- **Modern** is release 1.6.4's: a dark box with a purple edge, turned to the pointer's other
  side rather than left to run off the screen.

It is Classic until you change it, the Creative inventory's included: its search still adds
the item's tab on a line under the name.

## Music and sounds

**Options > Music & Sounds...** is release 1.8.9's screen: a master volume, and under it a
volume for each kind of sound.

| Slider | What it turns down |
| --- | --- |
| Master Volume | Everything but voice chat, which has its own volume; the menus' clicks have only this one |
| Music | The game's own music |
| Jukebox/Noteblocks | Records and note blocks |
| Weather | Rain and thunder |
| Blocks | Placing and breaking, doors, pistons, fire, water, explosions |
| Hostile Creatures | Monsters |
| Friendly Creatures | Animals, wolves and pets; also bows, footsteps and the knocking of a block being mined, as in 1.8.9 |
| Players | Players being hurt, splashes, items picked up |
| Ambient/Environment | Cave sounds, and the looping sounds of mods |

Volumes set with the older **Music** and **Sound** sliders are carried over.

## Raytraced audio

**Options > Oxide Settings > Raytraced Audio...** is **OFF** until you turn it on: off, every
sound is played as Beta 1.7.3 plays it. On, the sounds of the world are heard through the
blocks around you:

- **What is in the way muffles.** A sound behind a wall is quieter and duller, by what the wall
  is made of and how thick it is. Wool and sponge muffle most, then stone, dirt and sand, then
  planks, then glass; leaves and fences hardly at all, and torches, flowers and signs not at
  all. Six blocks of stone leave next to nothing.
- **Sound finds the way round.** Through an open door, a window with no glass in it or round
  the bend of a tunnel a sound comes clearer than through the wall, and from the side the
  opening is on. A shut door keeps it out; opening it lets it in. Going behind a corner or in
  under a roof dulls a sound by degrees, not all at once.
- **Rooms ring.** A cave or a stone hall echoes, longer the bigger it is; a wooden house rings
  less, a room lined with wool not at all, and neither does the open. Each sound's first
  echoes come as soon as the nearest walls would send them back, and the highs die away
  before the lows.
- **Rain is heard through the roof you stand under.** Boards drum, glass patters, stone dulls
  it and wool all but silences it; it comes in at doors and windows, and not at all deep
  underground. Under a mod's weather, as BetterWeather's, rain is heard from as far off as it
  is drawn, fainter the further away.
- **Music** rings in caves and halls as the sounds around you do, is dulled under water, and
  plays as it always has in the open.
- **Under water** everything is dull, and little passes the surface either way. Rain on the
  water over your head is heard as a low patter.

It applies to the sounds that have a place: blocks, footsteps, mobs, doors, rain, note blocks
and the record in a jukebox, and to the game's music. The menus' clicks and the mods' own
looping sounds other than rain are left as they are. Turning it on takes effect for the sounds that start afterwards.

While it is on, its screen has a slider for each part. 100% is as Oxide works it out from the
blocks around you; Echoes starts there, and the other three start at 200%. A change is heard at once, in the sounds already playing too:

| Slider | What it changes |
| --- | --- |
| Echoes (OFF to 400%) | How loud the first echoes off the nearest walls are: most of what a small room or a tunnel sounds like |
| Reverb (OFF to 400%) | How loud the ringing after them is: most of what a cave or a large hall sounds like |
| Reverb Length (50% to 300%) | How long it goes on ringing |
| Muffling (OFF to 200%) | How much walls and water take from the sounds behind them; rain is not changed by it |

## Voice chat

On a server with the HydraProtocol plugin (1.5 or later), Oxide players can talk to each other.
Open **Options > Oxide Settings > Voice Chat...**:

- **Mode.** In **Push to Talk** you are heard only while you hold **V**. In **Voice Activation**
  you are heard whenever you are louder than the **Activation Level**. The thin bar under that
  slider shows your microphone's level and turns green when you would be heard.
- **Test Microphone** plays your voice back to you as the others will hear it. It works without
  a server.
- **Microphone** and **Voice Output** choose your devices. Click to go through them.
- **Mute Microphone** stops you being heard, and you still hear the others. **N** does the
  same in game. Both keys can be changed on the screen.
- **Voice Chat: OFF** turns it all off: you hear no one, and your microphone is never opened.
- **Players...** lets you mute anyone or turn their voice up or down. This is remembered by
  their name.

Voices come from where the player stands. They fade with distance and stop beyond the
server's range (48 blocks unless the server changes it). With Raytraced Audio on, walls muffle
them as they do any other sound. While a player talks, a green speaker takes the place of
the Ω over their head, and their name is listed in the corner of the screen.

Server owners can set the range and quality, require the `oxide.voice.speak` permission, or
mute a player with `/hydranet mute <player>`.

## Languages

**Options > Language...** lists release 1.6.4's languages. Choosing one draws the menus, the
containers' titles and the items' names in it. Oxide's own additions (Oxide Settings, the
emotes, pets) have no translation in 1.6.4 and stay in English.

The translations are Mojang's and are not part of Oxide. The first time the list or a
language is wanted, the client downloads it from Mojang's servers into `lang` in its data
folder (a language is about 100 KB; 1.6.4's Unicode font, for the letters Beta's font does
not have, is fetched once with the list, out of 1.6.4's 5 MB jar). Every file is checked against
the SHA-1 Mojang names it by. With `--offline` nothing is fetched; the files can be put there
by hand instead: `languages.json` (1.6.4's `pack.mcmeta`), `xx_XX.lang`, and
`font/glyph_sizes.bin` with `font/unicode_page_xx.png`.

Languages written in other letters (Russian, Greek, Chinese, Japanese, Korean and the rest)
are drawn in 1.6.4's Unicode font, and Hebrew and Arabic right to left, Arabic with its
letters joined.

## Discord

Oxide tells the Discord app on the same computer what you are doing: in the menus, playing
singleplayer (Survival or Creative, and in the Nether) or playing multiplayer.
**Options > Oxide Settings > Discord Status** is **ON** or **OFF**. On, it also names the
world or the server's address; turn it off to show nothing.

A presence is shown as a Discord application, whose name is the "Playing" title. The picture
is the application's Rich Presence art asset named `oxide` (`assets/discord-presence.png`),
or its icon if it has no asset of that name. Oxide has its own application, so there is
nothing to set up. To show another, make one at <https://discord.com/developers/applications>
and build with `OXIDE_DISCORD_APP_ID` set to its ID; the same variable at run time, or a
`discord-app-id.txt` in the data folder holding the ID, overrides the build's. The file is
looked for again every fifteen seconds.

Discord itself must be running on the same computer, with sharing your activity turned on in
its Activity Privacy settings. A build made with an empty ID and given none has nothing to
show, whatever Discord Status says: Oxide Settings then says so under its buttons.

## More features

- **Worlds:** **Import...** on the Select World screen copies in a world from Java Beta.
- **Crafting:** Shift-click a result to craft it until you run out of materials or room.
  In a furnace, Shift-click puts smeltable items and fuel in their own slots. In your
  inventory, it puts armour on if you wear nothing there yet. It is always the Shift key,
  wherever you have put Sneak.
- **Hotbar keys in a container:** point at a slot and press 1–9 to swap it with that hotbar slot.
  If both hold the same item, the hotbar's stack is filled up from the other.
- **Built-in mods:** HowManyItems and SinglePlayerCommands. `/help` in a
  singleplayer world lists the commands.
- **Minimap:** a mod since it left the client. Install **Oxide Minimap** from **Mods > Get Mods...**;
  it goes on from the options, keys and waypoints you had. Rei's Minimap is there too.
- **Lua mods:** the title screen's **Mods** button switches them on and off. See the
  [modding guide](MODDING.md#installing-a-mod).
- **Video Settings:** the hand's field of view, brightness, smooth zoom, cloud height, GUI scale,
  VSync, fullscreen, 3D anaglyph and the graphics backend. **FOV** itself is under **Options**.
- **Performance:** [render distance and full detail](CONTROLS_AND_OXIDE_SETTINGS.md#render-distance-and-full-detail),
  frame limit, low latency, particles, clouds and entity shadows.
- **Multiplayer Settings:** the chat's size, width, height, opacity and colors, and whether links
  can be clicked.
- **Oxide Settings:** 3D dropped items, the classic walking animation, the title screen's logo,
  **Chat Omega** and **Invert Front View**, which turns the mouse's up and down round in the
  camera view that faces you.
- **Statistics and achievements** are on the pause menu.
- **Other Oxide players** have a white Ω on servers that run HydraProtocol: before their name
  over their head, and before their head in the player list. Your own row in the list has it on
  any server. Turn on **Chat Omega** in Oxide Settings to also start Oxide players' chat messages
  with it.
- **Player list:** hold **Tab** to see who is online, each with their head. Beta servers do not
  send a player list, so only servers that run HydraProtocol show everyone; on other servers the
  list shows the players near you. On HydraProtocol servers the bars at the end of each row show
  that player's connection: five green bars under 150 ms, fewer and then yellow and red as it gets
  slower, and grey bars where the server cannot measure it (players not on Oxide). Flight speed
  (hold and scroll) moved from Tab to **G**.
- **Controllers** work in game and in the menus.

## Development

```bash
cargo fmt -p oxide-client -- --check
cargo test --locked --workspace --all-targets
cargo clippy --locked -p oxide-client --all-targets --no-deps -- -D warnings
```

The [web build](../scripts/build-web.sh) runs in a browser and supports touch controls.
