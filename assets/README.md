# Assets

## Default textures

The "Default" texture pack is not stored in this repository or compiled into the
executable. On launch the client makes sure the data folder holds a copy:

- `<data folder>/assets/textures.zip` from https://os-mc.net/files/oxide/assets/textures.zip
- `<data folder>/assets/textures.json` from https://os-mc.net/files/oxide/assets/textures.json

`textures.json` records the bundle's provenance and its `bundle_sha256`; a cached zip
that matches it is used without any network access. To publish new default art, upload
a ZIP with PNGs at the same archive paths (for example `terrain.png`, `font/default.png`,
`gui/items.png`, and `mob/char.png`) plus a `textures.json` with its SHA-256. Terrain
must be square, 256–4096 pixels, with 16 by 16 tiles. Clients that already have a valid
copy keep it; delete `<data folder>/assets` to fetch the new one.

If the download fails, or the client was started with `--offline`, the title screen is
replaced by a missing-textures screen. It offers to open the texture pack folder and
continues as soon as a pack containing `terrain.png` is added. The screen draws with a
built-in font and buttons, so it needs no game art.

For testing without the default pack, use `--assets <ZIP, JAR, game folder, terrain.png>`
or select a texture pack. Partial overrides keep the default pack's images where they
have none. `--preview-colors` explicitly selects the diagnostic palette. Tests that
compare against the real textures are skipped until the default pack has been
downloaded once (run the client, or point `OXIDE_HOME` at a data folder that has it).

## Pet textures

The cats', the rabbits', the parrots', the Aether animals', the enderman's and the ender
dragon's textures and Herobrine's skin are downloaded the same way, and with them Mr Chonks's
coat, which is Oxide's own (`pets/mr_chonks.png` here), by
`crates/oxide-client/src/entity/pet/download.rs`, on a thread of its own at launch:

- `<data folder>/pets/textures.zip` from https://os-mc.net/files/oxide/assets/pets.zip
- `<data folder>/pets/textures.json` from https://os-mc.net/files/oxide/assets/pets.json

The archive keeps each texture where the data folder does (`cat/black.png`,
`aether/sheepuff.png`, `dragon/dragon.png`, `rabbit/brown.png`), and `pets.json` names its
SHA-256 as
`bundle_sha256`. The client
copies out only the textures the folder lacks, so a player's own are never replaced, and it
asks the server only while one is missing: once the folder is complete, launches make no
request. A texture that is missing from the archive too costs one request for `pets.json`
per launch, and `pets.zip` is fetched again when that names a new archive.

The client has a `pets.json` of its own too, compiled in from `pets/pets.json` here: the
manifest of the archive it was built with. It follows that one when the server gives it no
`pets.json`, or one that names no archive, so `pets.zip` alone on the server is enough for
the clients built with it. The server's `pets.json` is still the one followed when it is
there, and is how clients already released come to a later archive: without it they refuse
an archive other than the one they were built with.

To publish the textures, build the pair from a folder laid out as `pets` is and upload both
files:

    python scripts/build-pet-textures.py <pets folder> [output folder]

The script writes `pets.json` to `pets/pets.json` here as well; commit that with the upload,
so that the next client built is built with the archive on the server.

Mr Chonks's coat goes into the archive as `cat/mr_chonks.png` from `pets/mr_chonks.png` here,
whatever the folder given has under that name: to change his coat, change that file and build
the pair again.

Upload `pets.zip` before `pets.json`, so that the manifest never names an archive that is not
there yet. Changing a texture on the server does not change it for players who already have
it; they delete the file from `pets` to fetch it again.

A pet added later has textures no player has yet, so every client asks for the new archive on
its next launch; the dragon's two textures, the rabbits' eight, the parrots' five, the
enderman's two, Herobrine's skin and Mr Chonks's coat are fetched that way. Until the server
has an archive with the new texture in it, that pet is drawn in plain colors. The red dragon
needs no file: it is painted from the ender dragon's.

The archive also carries what the patted say that Beta has no sound for, filed the same way
and fetched the same way: twenty-nine sounds under `sounds/` (`sounds/cat/purr1.ogg` to
`purr3.ogg`, `sounds/enderman/idle1.ogg` to `idle5.ogg`, `sounds/happy_ghast/ambient1.ogg` to
`ambient14.ogg` and `sounds/ghastling/ambient1.ogg` to `ambient7.ogg`; `pets.json` counts
them as `ogg_count`). The script packs those the folder has. A folder gets them from a
Minecraft installation with `oxide-client --pet-textures <a launcher's Minecraft 1.21.6+
JAR>`, which copies them out of the launcher's `assets` beside the JAR. Until the server's
archive has them, a patted cat and enderman are silent, a happy ghast moans as Beta's ghast
does, and every client asks for `pets.json` once a launch.

The happy ghast a patted mini ghast turns into has no texture to publish: its face is
Oxide's own, kept in the client as the thirty-two pixels that differ from Beta's ghast
(`pet::ghast::FACE`), and painted over whatever ghast texture is in use.

The dogs are not in the archive and must not be put there: they are the Better Dogs resource
pack's models and textures, whose author keeps all rights to them. They are in debug builds
only (`pet::dog::ENABLED`), where the pack is brought in by hand
(`--pet-textures <the pack's folder or ZIP>`, into `pets/dog`); a release build has no dogs
and reads nothing from that folder.

The web build downloads none of these, so Mr Chonks's coat is compiled into it; the other
builds have it only from the archive.

## Bundled texture packs

`texturepacks/` holds packs embedded in the executable by
`crates/oxide-client/src/assets/bundled_packs.rs`. They are always listed right after
Default in the Texture Packs screen, and selecting one copies it into the texture pack
folder. To add one, put its ZIP here, declare a `BundledPack` for it in `bundled_packs.rs`
and add it to `ALL`; only bundle packs whose authors allow redistribution.

- `texturepacks/legacypack.zip`: Legacypack 2026 (32x) by SpaceFrontier, redistributed
  with the author's permission (`redistribution.txt` in the archive). The missing-textures
  screen's "Use LegacyPack" button selects it, so the game can start with no connection.

## Other files

Release packages contain only the executable and README.txt. The client downloads
the sounds, music and records into `audio/resources` in its data folder on first
launch, unless a local copy or a custom sound path is found.

`oxide-logo.png` is the custom Oxide title artwork supplied by the user. It is
embedded separately, retains its source transparency, and is selected through
Options > Oxide Settings > Logo: Oxide PNG.

`discord-presence.png` is the picture a Discord presence shows. It is not built into the
client: it is uploaded to Oxide's Discord application as the Rich Presence art asset named
`oxide`, which every activity asks for by that name (`net/discord.rs`).

`title-splashes.txt` holds the title screen's splash lines.
