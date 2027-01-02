<p align="center">
  <img src="assets/oxide-logo.png" alt="Oxide" width="420">
</p>

<h3 align="center">Minecraft Beta 1.7.3, rebuilt as a native Rust client</h3>

<p align="center">
  <b><a href="https://github.com/OldSchoolMinecraft/Oxide/releases/latest">Download for Windows, Linux or macOS</a></b><br>
  <a href="docs/PLAYER_GUIDE.md">Player guide</a> ·
  <a href="docs/PLAYER_GUIDE.md#controls">Controls</a> ·
  <a href="docs/MODDING.md">Modding</a>
</p>

Oxide aims to look and play like the original, and is tested against data taken from the Java game.
It needs no Java, and the download is about 10 MB. Import your old Beta worlds, or join Beta 1.7.3,
Beta 1.1_02 and Alpha 1.2.6 servers.

![A Beta 1.7.3 server in Oxide](docs/images/gameplay.png)

## Play it today

<table>
  <tr>
    <td width="50%" align="center"><img src="docs/images/creative-inventory.jpg" alt="The Creative inventory"><br><b>Creative mode</b>, with Beta's own blocks</td>
    <td width="50%" align="center"><img src="docs/images/recipes.jpg" alt="The recipe for a sticky piston"><br><b>HowManyItems</b> for looking up recipes</td>
  </tr>
  <tr>
    <td width="50%" align="center"><img src="docs/images/map.jpg" alt="The large map"><br><b>Minimap</b>, large map and waypoints: the <a href="mods/oxide-minimap">Oxide Minimap</a> mod</td>
    <td width="50%" align="center"><img src="docs/images/pet.jpg" alt="Mr Chonks the cat beside the player"><br><b>32 pets</b>, including Mr Chonks</td>
  </tr>
  <tr>
    <td width="50%" align="center"><img src="docs/images/emote-wheel.jpg" alt="The emote wheel"><br><b>25 emotes</b>: hold <b>B</b></td>
    <td width="50%" align="center"><img src="docs/images/gameplay-beta-11_02.png" alt="A Beta 1.1_02 server in Oxide"><br><b>Older servers</b> too: this is Beta 1.1_02</td>
  </tr>
</table>

You also get HD texture packs, skins and cloaks, Minecraft 1.6.4's translations, controller support,
SinglePlayerCommands and [more](docs/PLAYER_GUIDE.md#more-features). Other Oxide players see your pet
and emotes on servers that run HydraProtocol.
The emote wheel keeps mouse scrolling and adds clickable page controls, a persistent page
organizer, and per-emote shortcuts. See [emote controls](docs/PLAYER_GUIDE.md#emotes).

## New in v1.2.0

<table>
  <tr>
    <td width="50%" align="center"><img src="docs/images/view-16-chunks.jpg" alt="The view at 16 chunks"><br>Beta's furthest view, <b>16 chunks</b></td>
    <td width="50%" align="center"><img src="docs/images/view-128-chunks.jpg" alt="The same view at 128 chunks"><br>The same spot at <b>128 chunks</b>, in singleplayer</td>
  </tr>
  <tr>
    <td width="50%" align="center"><img src="docs/images/mod-better-weather.jpg" alt="Pink clouds at sunset"><br>The <b>BetterWeather</b> mod</td>
    <td width="50%" align="center"><img src="docs/images/mod-better-night-sky.jpg" alt="A total eclipse among the stars"><br>The <b>Better Night Sky</b> mod</td>
  </tr>
</table>

- **Lua mods:** install any of the nine in [`mods/`](mods) from **Mods > Get Mods...**, or [write your own](docs/MODDING.md).
- **[Raytraced audio](docs/PLAYER_GUIDE.md#raytraced-audio):** walls muffle, caves echo and rain drums on the roof.
- **[Voice chat](docs/PLAYER_GUIDE.md#voice-chat):** hear players from where they stand, on HydraProtocol servers.

## First launch

Extract the archive and run `oxide-client`. Oxide downloads the textures and sounds it is missing.
To play offline, choose the built-in Legacypack or [your own files](docs/PLAYER_GUIDE.md#launch-options).

Discord status is on by default and can show your world name or server address.
Turn it off under **Options > Oxide Settings > Discord Status**.

## Build from source

With [stable Rust](https://rustup.rs) installed:

```bash
git clone -b dev https://github.com/OldSchoolMinecraft/Oxide.git
cd Oxide
cargo run --release --locked -p oxide-client
```

[Development checks and the web build](docs/PLAYER_GUIDE.md#development) are in the guide.

## Credits and licence

Contributors, mods and music are credited under **Options > Oxide Settings > Credits**.
Oxide is licensed under the [GPL v3](LICENSE) and is not affiliated with Mojang or Microsoft.

> [!NOTE]
> Development is AI-assisted. Experienced programmers review and test the final product.
