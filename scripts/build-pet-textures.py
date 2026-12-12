#!/usr/bin/env python3
"""Build pets.zip and pets.json, the pets' textures the client downloads on launch.

Give it a folder laid out as the client's own `pets` folder is: `cat/` with the four coats,
`aether/` with the Aether animals' six sheets, `dragon/` with the ender dragon's two,
`rabbit/` with the rabbits' eight, `enderman/` with the enderman's two, `herobrine/` with
Herobrine's skin and `parrot/` with the parrots' five; and `sounds/` with the sounds the
patted make (`sounds/cat/purr1.ogg` and the rest). The happy ghast has no file: the client
paints its face over the ghast's own texture.
The dogs are not packed: `dog/` is a resource pack's, whose author keeps all rights to it.
Mr Chonks's coat is Oxide's own: it is taken from assets/pets/mr_chonks.png in this
repository, and not from the folder.
Upload the two files it writes to
https://os-mc.net/files/oxide/assets/ (see assets/README.md).
pets.json is written to assets/pets/pets.json in this repository as well: the client compiles
that copy in, and follows it when the server has no pets.json. Commit it with the upload.
"""
import argparse
import hashlib
import json
from pathlib import Path
import struct
import sys
import zipfile

PROJECT = Path(__file__).resolve().parents[1]
# The names crates/oxide-client/src/entity/pet.rs reads (Coat::file, Sheet::file,
# dragon::FILES, rabbit::Fur::file, upright's ENDERMAN_FILES and HEROBRINE_FILE, and
# parrot::Plumage::file).
TEXTURES = {
    "cat": ["ocelot.png", "black.png", "red.png", "siamese.png", "mr_chonks.png"],
    "aether": [
        "Mob_FlyingPigBase.png",
        "Mob_FlyingCowBase.png",
        "Mob_FlyingPigWings.png",
        "sheepuff.png",
        "sheepuff_fur.png",
        "aerbunny.png",
    ],
    "dragon": ["dragon.png", "dragon_eyes.png"],
    "rabbit": [
        "brown.png",
        "white.png",
        "black.png",
        "white_splotched.png",
        "gold.png",
        "salt.png",
        "toast.png",
        "caerbannog.png",
    ],
    "enderman": ["enderman.png", "enderman_eyes.png"],
    "herobrine": ["herobrine.png"],
    "parrot": [
        "parrot_red_blue.png",
        "parrot_blue.png",
        "parrot_green.png",
        "parrot_yellow_blue.png",
        "parrot_grey.png",
    ],
}
# What the patted say that Beta has no sound for (sounds::SETS in entity/pet/sounds.rs): a
# folder under `sounds`, the files' stem and how many there are, numbered from 1.
SOUNDS = {
    "cat": ("purr", 3),
    "enderman": ("idle", 5),
    "happy_ghast": ("ambient", 14),
    "ghastling": ("ambient", 7),
}
# The textures that are Oxide's own, and where this repository keeps them: these are packed
# from here, whatever the folder given has under their names.
OWN = {"cat/mr_chonks.png": PROJECT / "assets/pets/mr_chonks.png"}
# The copy of pets.json the client compiles in (BUILT_IN_JSON in entity/pet/download.rs).
BUILT_IN = PROJECT / "assets/pets/pets.json"
PNG = b"\x89PNG\r\n\x1a\n"
MAX_TEXTURE = 4 * 1024 * 1024


def size(data):
    """A PNG's width and height, from its header."""
    if data[:8] != PNG or data[12:16] != b"IHDR":
        return None
    return struct.unpack(">II", data[16:24])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pets", type=Path, help="A folder laid out as the client's pets folder is")
    parser.add_argument(
        "output",
        type=Path,
        nargs="?",
        default=PROJECT / "target/pet-textures",
        help="Where pets.zip and pets.json are written (default: target/pet-textures)",
    )
    args = parser.parse_args()
    files, absent = [], []
    for kind, names in TEXTURES.items():
        for name in names:
            path = OWN.get(f"{kind}/{name}", args.pets / kind / name)
            if not path.is_file():
                absent.append(f"{kind}/{name}")
                continue
            data = path.read_bytes()
            dimensions = size(data)
            if dimensions is None:
                parser.error(f"{path} is not a PNG")
            width, height = dimensions
            if kind == "dragon":
                if width != height or width % 256 or not 256 <= width <= 1024:
                    parser.error(f"{path} is {width} by {height}: a dragon's texture is 256 square, or a multiple up to 1024")
            elif kind == "parrot":
                if width != height or width % 32 or not 32 <= width <= 1024:
                    parser.error(f"{path} is {width} by {height}: a parrot's texture is 32 square, or a multiple")
            elif kind == "herobrine":
                if width % 64 or not 64 <= width <= 1024 or height not in (width, width // 2):
                    parser.error(f"{path} is {width} by {height}: a skin is 64 square or 64 by 32, or a multiple")
            elif width < 64 or width != height * 2:
                parser.error(f"{path} is {width} by {height}: a pet's texture is 64 by 32, or a multiple")
            if len(data) > MAX_TEXTURE:
                parser.error(f"{path} is larger than the client reads ({MAX_TEXTURE} bytes)")
            files.append((f"{kind}/{name}", data))
    if not files:
        parser.error(f"{args.pets} has no pet textures in its folders")
    textures = len(files)
    for kind, (stem, count) in SOUNDS.items():
        for number in range(1, count + 1):
            name = f"sounds/{kind}/{stem}{number}.ogg"
            path = args.pets / name
            if not path.is_file():
                absent.append(name)
                continue
            data = path.read_bytes()
            if data[:4] != b"OggS":
                parser.error(f"{path} is not an Ogg sound")
            if len(data) > MAX_TEXTURE:
                parser.error(f"{path} is larger than the client reads ({MAX_TEXTURE} bytes)")
            files.append((name, data))
    args.output.mkdir(parents=True, exist_ok=True)
    bundle = args.output / "pets.zip"
    with zipfile.ZipFile(bundle, "w", compression=zipfile.ZIP_DEFLATED) as output:
        for name, data in files:
            # A fixed date, so the same textures always make the same archive.
            entry = zipfile.ZipInfo(name, date_time=(1980, 1, 1, 0, 0, 0))
            entry.compress_type = zipfile.ZIP_DEFLATED
            entry.external_attr = 0o644 << 16
            output.writestr(entry, data)
    digest = hashlib.sha256(bundle.read_bytes()).hexdigest()
    manifest = args.output / "pets.json"
    text = (
        json.dumps(
            {
                "purpose": "Pet textures: the cats' and Mr Chonks's, the Aether animals', the ender dragon's, the rabbits', the enderman's, the parrots' and Herobrine's skin; and the sounds the patted make that Beta has none for",
                "png_count": textures,
                "ogg_count": len(files) - textures,
                "bundle_sha256": digest,
                "files": [name for name, _ in files],
            },
            indent=2,
        )
        + "\n"
    )
    manifest.write_text(text)
    BUILT_IN.write_text(text)
    print(f"{textures} textures and {len(files) - textures} sounds in {bundle} ({bundle.stat().st_size} bytes)")
    print(f"bundle_sha256 {digest} in {manifest}")
    print(f"and in {BUILT_IN}, which the client compiles in: commit it")
    for name in absent:
        if name.startswith("sounds/"):
            print(f"warning: {name} is not there; that pet is patted without it", file=sys.stderr)
        else:
            print(f"warning: {name} is not there; that pet is drawn in plain colors", file=sys.stderr)


if __name__ == "__main__":
    main()
