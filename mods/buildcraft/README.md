# BuildCraft

Pipes that carry items, liquids and power, with gates and wires; redstone, steam and
combustion engines; oil, fuel, tanks, pumps, mining wells, the refinery, the quarry, the auto
workbench, the hopper and the flood gate; the laser and assembly table. Singleplayer only.

This is a port to Oxide's Lua mod API of **BuildCraft 4.2.2 for
Minecraft 1.6.4** (by SpaceToad and the BuildCraft team). The rules and the numbers are the
original's, read from its classes; its code is not here. Its textures are, under `assets/`,
under the Minecraft Mod Public License (`BUILDCRAFT_LICENSE.txt`).

Needs Oxide with mod API 0.11.

## Install

Copy this folder into `mods/local/` in Oxide's data folder (`~/.local/share/oxide-client` on
Linux, `%LOCALAPPDATA%\OxideClient` on Windows, `~/Library/Application Support/OxideClient`
on macOS), so that `mods/local/buildcraft/mod.json` exists. Or try it without installing:
`oxide-client --mod-dev mods/buildcraft`.

## What is here

- **Gears** (wooden, stone, iron, gold, diamond) and the **wrench**, with BuildCraft's
  recipes.
- **Transport pipes**: wooden, cobblestone, stone, sandstone, iron, golden and void, eight
  from a row of material with glass between (void: ink sac, glass, redstone).
  - Items travel at BuildCraft's speeds: they slow down in most pipes, less in stone, and a
    golden pipe speeds them up fourfold. At each pipe's middle an item picks at random one
    of the ways on it can go, never back; with none, it drops out.
  - Pipes join pipes and chests, furnaces and dispensers. Wooden pipes don't join wooden
    pipes, and stone and cobblestone don't join each other. Sandstone pipes join only
    pipes.
  - A pipe puts what it carries into a chest (both halves of a double chest), a dispenser,
    or a furnace: from above into what it smelts, from the sides into its fuel (fuel only).
    What doesn't fit goes back up the pipe.
  - The **wooden pipe** pulls from the inventory it faces when an engine powers it: one
    item a stroke from the redstone engine. The face it pulls from is drawn solid; the
    wrench turns it to the next inventory beside it. From a furnace's top it pulls what is
    to be smelted, from the bottom what it made.
  - The **iron pipe** lets items out one side only, drawn open; the wrench, or each change
    of redstone power, turns it to the next side it joins.
  - The **void pipe** destroys what reaches its middle.
  - A pipe with more than 64 stacks in it bursts.
  - Breaking a pipe drops what is in it.
  - The **diamond pipe** sorts: use it to open its filters, six rows of nine, a row for each
    side (down, up, north, south, west, east). Click an item in your bag to pick it, then a
    filter slot to set it; right-click a slot to clear it. An item goes out a side whose
    filters hold it, or else a side with no filters at all.
  - The **obsidian pipe** picks up items lying in front of its one open side, up to four
    blocks away, for a joule a block, when an engine powers it; and what falls into it, for
    nothing.
  - The **lapis pipe** paints the items through it its colour; the wrench changes the colour
    (back while sneaking). The **daizuli pipe** sends items of its colour out of the side it
    faces and no others; the wrench turns it, and changes its colour while sneaking.
- **Engines**, each turning to face a pipe or machine beside it when placed (the wrench turns
  it to the next one). While redstone powers one it strokes, faster as it heats (its trunk
  goes from blue through green and yellow to red), and each stroke hands its power on.
  - The **redstone engine** gains a minimum joule each sixteen ticks; a stroke gives about
    one, enough for a wooden pipe or a pump.
  - The **steam engine** burns what a furnace burns, keeping itself about three eighths
    full; up to 100 joules a stroke. Use it with fuel in hand to load its slot, or open its
    screen and click fuel in your bag; pipes feed it too.
  - The **combustion engine** burns oil (3 MJ a tick) or fuel (6 MJ a tick) and is cooled by
    water; up to 500 a stroke. Use it with a bucket, or click a bucket in your bag on its
    screen; pumps and refineries beside it fill it.
  - An engine that overheats (full, with nothing drawing on it, or a combustion engine with
    no water) breaks and drops itself.
- **Oil and fuel**: liquids that flow as water does, slower, and are moved by buckets of their
  own. Oil wells (a pool deep down, a column up to a lake on the surface) and lakes come up as
  the world is made, most often in deserts and taiga.
- **Tank**: holds 16 buckets; tanks stacked are one, filled from the bottom. Use it with a
  full bucket to pour in, an empty one to take out, or anything else to hear what it holds.
- **Pump**: lowers its tube to the liquid below it and draws a bucket of it every 16 ticks for
  10 MJ, from the top of the lake down, into tanks, engines and refineries beside it.
  Redstone stops it. Water from a lake of nine sources or more is not used up.
- **Mining well**: digs straight down for 64 MJ a block (an engine must give 100 at once: a
  steam or combustion engine), leaving mining pipe; what it digs goes into a chest beside it,
  else into a pipe, else out of its top. Breaking it takes its pipe away.
- **Refinery**: makes fuel of oil, a thousandth of a bucket for each 12 MJ. Fill it with a
  bucket or a pump; take fuel out with a bucket, or it hands it to a tank or a combustion
  engine beside it.
- **Waterproof pipes** (wooden, cobblestone, stone, sandstone, iron, golden, emerald and void),
  each a transport pipe with pipe sealant (green dye): they carry 250 mB in each of seven
  sections at BuildCraft's rates (golden and emerald 40 mB a tick). A wooden one draws from
  the tank or machine it faces while an engine powers it; an iron one lets out one side;
  void destroys; sandstone takes only from pipes. Pipes join tanks, pumps, refineries and
  combustion engines, and the liquid shows in them.
- **Kinesis pipes** (wooden, cobblestone, stone, iron, golden, diamond and quartz), each a
  transport pipe with redstone: a wooden one takes power from engines, the rest carry it to
  machines as BuildCraft does, to what each asks for, and burst into smoke when overloaded
  (they stop for a while). The wrench changes an iron one's limit, 2 to 128 MJ a tick.
- The **emerald pipe** pulls only what its nine filters hold (or anything with none), in
  turn or blocking; the **emzuli pipe** has four filters, each with a paint, and a gate turns
  them on; the **quartz pipe** slows items less than lapis.
- **Gates** on any pipe: use the pipe with a gate in hand to put it on. Simple, iron AND and
  OR, golden and diamond gates, autarchic ones that pulse. Use the pipe with nothing to open
  the gate's screen: click a trigger slot to go through what the pipe and what is beside it
  can tell (redstone, an inventory or a tank empty, full, with room or holding something,
  an engine's heat, a machine at work or not, items or liquid or power going through, a wire
  lit), right click to go back; the same on actions (redstone out, a wire lit, a machine on
  or off, an iron pipe's side, a lapis pipe's colour, the pulser). A trigger's parameter
  slot takes the item you pick in your bag. Sneak with an empty hand to take the gate and
  wires off.
- **Pipe wires** (red, blue, green and yellow): use a pipe with one to lay it on; lit
  wires carry a signal along their pipes to the gates on them.
- **Quarry**: frames the 11 by 5 by 11 box behind it, clearing what is in the way, 25 MJ a
  frame, its builder robot lasering each piece in, then digs every block inside it down to
  bedrock with its arm, 64 MJ a block. What it digs goes into a chest beside it, else a
  pipe, else out. Breaking it takes its frame away; the wrench has it build the frame
  again. It loses 2 MJ a tick, as in BuildCraft: redstone engines (0.05 MJ a tick each)
  cannot run it; steam or combustion engines can. Engines give only to a wooden kinesis
  pipe or a machine they face, so each engine needs its own wooden kinesis pipe into the
  line.
- **Auto workbench**: set its grid on its screen; it crafts what the grid makes from what
  pipes bring in, one every 256 ticks' work, and pipes draw what it made. A click on what
  the grid would make lets it use the last of each stack.
- **Hopper**: four slots that let one item at a time down into the inventory below.
- **Flood gate**: fills the hole under it, the lowest layer first, from its 2000 mB tank;
  pipes or a bucket fill the tank. Redstone stops it; the wrench has it look for the hole
  again.
- **Laser**: faces away from the block it was put against and gives up to 4 MJ a tick to
  an assembly table within five blocks in front of it, drawn as a beam.
- **Assembly table**: put things in its twelve slots (or pipe them in) and click the
  recipes it may make to plan them; the lasers' power makes them in turn. It makes the
  chipsets, the gates and the pipe wires.
- Everything is in **HowManyItems** with its recipes.

## For other mods

The items have BuildCraft's numbers and names, so another mod finds them with
`oxide.items.find("Iron Gear")` or `oxide.items.list("buildcraft")`, and the liquids with
`oxide.blocks.info(232).liquid`.

## Not yet

Facades, the plug, the builders and architect table, the advanced crafting table, the stripes
and structure pipes; oil springs as blocks of their own.

## Differences

- Every pipe is one block (230), the engines another (231), oil 232 and 233, fuel 234 and 235,
  the tank 236, the pump 237, the mining well 238 and its pipe 239, the refinery 240:
  BuildCraft's own block numbers were 1500 and up, which Beta's worlds can't hold. The items
  keep BuildCraft's numbers.
- The waterproof pipes are block 241, the kinesis pipes 242, the quarry 243, its frame 244,
  the auto workbench 245, the hopper 246, the flood gate 247, the laser 248 and the assembly
  table 249.
- Beta has no emerald, nether quartz, ender pearl or iron bars: the emerald pipe is made of
  diamond and gold, the emzuli pipe of a lapis block and gold, the quartz pipe of
  glowstone; glowstone dust stands for the ender pearl in the pulsating chipset, and iron
  ingots for iron bars in the flood gate.
- The quarry's box is always the default one; no landmarks.
- Wires and gates are drawn simply, as a plate on the pipe's open sides and a thin line
  for each wire.
- A mod's screen is not a container: on the pipes', engines' and machines' screens a click
  on your bag picks an item, and a click on a slot then moves it in (one with a right
  click); a click on a full slot with nothing picked gives what is in it back.
- Engines break rather than explode, as there is no explosion for a mod to make.
- The tank and refinery tell what they hold in the chat; BuildCraft draws the refinery as a
  model and shows a screen for its filters.
- Items in a pipe are saved where they entered it, not where they were when the world was
  saved.
