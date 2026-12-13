<p align="center">
  <img src="assets/oxide-logo.png" alt="Oxide" width="420">
</p>

Oxide is a native Rust client for **Minecraft Beta 1.7.3** on Windows, Linux and macOS.
Play solo or join a Beta 1.7.3, Beta 1.1_02 or Alpha 1.2.6 server.

**[Download Oxide](https://github.com/OldSchoolMinecraft/Oxide/releases)** · [Player guide](docs/PLAYER_GUIDE.md) · [Controls](docs/PLAYER_GUIDE.md#controls)

![Minecraft Beta 1.7.3 running in Oxide](docs/images/gameplay.png)

[Main menu](docs/images/main-menu.png) · [Beta 1.1_02 gameplay](docs/images/gameplay-beta-11_02.png)

## Features

- Play Survival or Creative, or import a world from Java Beta.
- Browse and save servers with optional automatic login.
- Use the built-in Rei's Minimap, HowManyItems and SinglePlayerCommands.
- Customise your game with HD texture packs, skins, cloaks and language options.
- Hold **B** for emotes or choose a pet in **Options > Oxide Settings > Pets**. Other Oxide players can see both on HydraProtocol servers.

## First launch

Extract the archive and run `oxide-client` (`oxide-client.exe` on Windows).
Oxide downloads missing textures and sounds. To play offline, choose the built-in
Legacypack or supply your own texture pack. See [launch options](docs/PLAYER_GUIDE.md#launch-options).

Discord Rich Presence is on by default and can show your world name or server address.
Turn it off under **Options > Oxide Settings > Discord Status**.

## Build from source

Install [stable Rust](https://rustup.rs) with edition 2024 support, then run this command from the repository root.

```bash
cargo run --release --locked -p oxide-client
```

The [web build](scripts/build-web.sh) also supports touch controls.

<details>
<summary>Development checks</summary>

```bash
cargo fmt -p oxide-client -- --check
cargo test --locked --workspace --all-targets
cargo clippy --locked -p oxide-client --all-targets --no-deps -- -D warnings
```

</details>

## Credits

See **Options > Oxide Settings > Credits** for contributors, mods and music.
Oxide is not affiliated with Mojang or Microsoft.

> [!NOTE]
> Development is AI-assisted. Experienced programmers review and test the final product.
