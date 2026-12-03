<p align="center">
  <img src="assets/oxide-logo.png" alt="Oxide" width="420">
</p>

##
A native Rust client for **Minecraft Beta 1.7.3**, that aims to look and play like the original, with some QoL improvements.

<p align="center">
  <img src="docs/images/main-menu.png" alt="The main menu" width="1040">
  <br>
  <img src="docs/images/gameplay.png" alt="In-game" width="1040">
  <br>
  <img src="docs/images/gameplay-beta-11_02.png" alt="In-game" width="1040">
</p>

## Features

- **Multiplayer** on Beta 1.7.3, 1.1_02 & Alpha 1.2.6 servers, with a server browser, saved servers
  and optional auto login.
- **Singleplayer** with Beta world generation, mobs, redstone, pistons, the
  Nether and McRegion saves. Java Beta worlds can be
  imported.
- **Built-in mods:** Rei's Minimap, HowManyItems and SinglePlayerCommands.
- **Texture packs**, including HD packs.
- **Skins and cloaks**, including slim (Alex) skins.
- **Performance options**, zoom, FOV and brightness sliders, and an F3
  performance panel.
- **Windows, Linux and macOS** on DirectX 12, Vulkan, Metal or OpenGL, plus a
  web build with touch controls.

## Download

Ready-made builds for Windows, Linux and macOS are on the
[releases page](https://github.com/OldSchoolMinecraft/Oxide/releases).

## Build from source

You need a current stable [Rust toolchain](https://rustup.rs) with edition 2024 support.

```bash
cargo run --release --locked -p oxide-client
```

This opens the main menu. Useful options:

| Option | What it does |
| --- | --- |
| `--username Name` | Sets your player name (default `Oxide_Explorer`) |
| `--server host:port` | Joins a server directly |
| `--graphics-backend vulkan` | Picks `auto`, `vulkan`, `dx12`, `opengl` or `metal` |
| `--assets path` | Uses textures from a Beta game folder, JAR or ZIP |
| `--sounds path` | Uses sounds from a legacy `resources` folder |
| `--mute` | Turns sound off |
| `--offline` | Never downloads textures or sounds |

The default textures are not in the source tree either: the client downloads them
once (about 450 KB) into its data folder and shows them as the "Default" texture pack.
Without a connection, or with `--offline`, it asks you to add a texture pack instead.
Sounds and music are not included in the source tree;
the client looks for them beside the executable and in your existing Minecraft
installation. If it finds none, it downloads them once (about 26 MB) into its data
folder, and they play as they arrive.

## Controls

| Key | Action |
| --- | --- |
| WASD, Space, Shift | Move, jump, sneak |
| Left / right mouse | Mine or attack / place or use |
| 1–9, mouse wheel | Select hotbar slot |
| E, Q | Inventory, drop item |
| T, / | Chat, command |
| Left Ctrl | Zoom |
| B (hold) | Emote wheel: move the mouse to pick, let go to play; scroll to turn the page, drag an emote to move it |
| M, X, C | Minimap settings, large map, add waypoint |
| O, R, U | Item list, recipes, uses (in a container) |
| F1, F2, F3, F5 | Hide HUD, screenshot, debug screen, camera view |

Keys can be changed under **Options > Controls**. Game controllers work too.

## Emotes

Hold **B** for the emote wheel. Other Oxide players see your emotes on servers that run
HydraProtocol.

The wheel opens on its first page, which holds the emotes you use most; every other emote is
on the pages after it. Scroll to turn the page: the middle of the wheel shows which one you are
on. To rearrange, press an emote and drag it onto another slot; scroll while holding it to drop
it on another page.

**Making your own (debug builds).** The emote editor is a developer's tool: it is only in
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
  player's proportions and bends. **Blend end to start**, under **Clip**, closes a motion that
  does not quite loop.

Emotes are saved as `.json` files in the `emotes` folder of the client's data folder, and files
dropped there (Emotecraft's too) appear among the wheel's emotes the next time it opens. The
file format is described at the top of `crates/oxide-client/src/entity/emote.rs`.

**Custom models.** An emote can bring models with it: a hat, something in the hand, a chair.
Make the model in [Blockbench](https://www.blockbench.net) as a *Bedrock Entity*, export its
geometry (`name.geo.json`) and texture (`name.png`), and put both in `emotes/models`. In the
editor choose **Add model**, then what it rides on (the head, a hand, the hips, ...). A model
is drawn where it was made, over a player standing at the origin, so model it over Blockbench's
player and it will sit right. Groups named after the player's own (`head`, `rightArm`,
`right_forearm`, ...) ride that part by themselves. The model's own groups can be keyed like
limbs. Textures are drawn at up to 64 by 64 pixels; larger ones are scaled down.

## Development checks

```bash
cargo fmt -p oxide-client -- --check
cargo test --locked --workspace --all-targets
cargo clippy --locked -p oxide-client --all-targets --no-deps -- -D warnings
```

## Credits

Oxide Client is not affiliated with Mojang or Microsoft. In-game credits for
contributors, Rei's Minimap, Minecraft and its music are under
**Options > Oxide Settings > Credits**.

> [!NOTE]
> Development is AI-assisted, but the final product is reviewed and tested by experienced human programmers.

