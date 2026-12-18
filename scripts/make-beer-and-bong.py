#!/usr/bin/env python3
"""Puts the props into assets/emotes/beer_drinking.json and bong_smoking.json.

The emotes' movement is Leo's, made in Blockbench: their keys move a bone called `beer` and one
called `bong`. The models here are drawn to fit those keys: the mug's handle and the bong's neck
are where the left hand is as it carries them, and their rims come to the mouth. To use others,
export them with a bone of the same name and replace the clip's `geometry` and `texture`.

Run from the repository root. With a folder as its argument it also writes each model there as
`<name>.geo.json` and `<name>.png`, as Blockbench and the client's `emotes/models` have them.
"""
import base64
import json
import struct
import sys
import zlib
from pathlib import Path

SIDE = 64


def png(pixels):
    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    raw = b"".join(b"\x00" + b"".join(bytes(pixel) for pixel in row) for row in pixels)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", SIDE, SIDE, 8, 6, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


class Prop:
    """One bone of cubes, each with its own place on the texture."""

    def __init__(self, name, pivot):
        self.name, self.pivot, self.cubes = name, pivot, []
        self.pixels = [[(0, 0, 0, 0)] * SIDE for _ in range(SIDE)]
        self.at, self.row = [0, 0], 0

    def cube(self, origin, size, colour, **more):
        """`colour(face, x, y, w, h)` is the colour of a pixel of a face, y down from its top."""
        w, h, d = size
        wide, high = 2 * (w + d), h + d
        if self.at[0] + wide > SIDE:
            self.at, self.row = [0, self.at[1] + self.row], 0
        u, v = self.at
        assert v + high <= SIDE, "the texture is full"
        self.at[0] += wide
        self.row = max(self.row, high)
        # ModelBox's layout, unfolded from (u, v).
        faces = {
            "east": (u, v + d, d, h),
            "north": (u + d, v + d, w, h),
            "west": (u + d + w, v + d, d, h),
            "south": (u + d + w + d, v + d, w, h),
            "up": (u + d, v, w, d),
            "down": (u + d + w, v, w, d),
        }
        for face, (x0, y0, fw, fh) in faces.items():
            for y in range(fh):
                for x in range(fw):
                    self.pixels[y0 + y][x0 + x] = (*colour(face, x, y, fw, fh), 255)
        self.cubes.append({"origin": origin, "size": size, "uv": [u, v], **more})

    def geometry(self):
        return {
            "format_version": "1.12.0",
            "minecraft:geometry": [
                {
                    "description": {
                        "identifier": f"geometry.oxide.{self.name}",
                        "texture_width": SIDE,
                        "texture_height": SIDE,
                    },
                    "bones": [{"name": self.name, "pivot": self.pivot, "cubes": self.cubes}],
                }
            ],
        }


def plain(colour, top=None, under=None):
    def paint(face, x, y, w, h):
        return {"up": top or colour, "down": under or colour}.get(face, colour)

    return paint


FOAM, FOAM_SHADE = (250, 246, 232), (232, 224, 200)
BEER, BEER_LIGHT, BEER_DARK = (222, 146, 26), (244, 184, 62), (184, 108, 14)
GLASS, GLASS_LIGHT, GLASS_DARK = (206, 222, 226), (236, 246, 248), (164, 186, 194)


def mug(face, x, y, w, h):
    if face == "up":
        return FOAM
    if face == "down":
        return GLASS_DARK
    if y == h - 1:
        return GLASS
    # Foam down to a ragged edge, then beer behind the glass's ribs, with a shine on one.
    if y < (2, 3, 2, 2, 3, 2)[x % 6]:
        return FOAM if y < 2 else FOAM_SHADE
    return (BEER_DARK, BEER, BEER_LIGHT, BEER, BEER, BEER_DARK)[x % 6]


def foam(face, x, y, w, h):
    return FOAM_SHADE if (x * 3 + y * 5) % 7 == 0 or face == "down" else FOAM


beer = Prop("beer", [7.3, 4.4, -2.8])
beer.cube([4.3, 13.5, -11.4], [6, 6, 6], mug)
beer.cube([4.3, 19, -11.4], [6, 1, 6], foam, inflate=0.3)
handle = plain(GLASS, GLASS_LIGHT, GLASS_DARK)
beer.cube([6.3, 17.2, -5.4], [2, 1, 2], handle)
beer.cube([6.3, 14.2, -5.4], [2, 1, 2], handle)
beer.cube([6.3, 14.2, -3.4], [2, 4, 1], handle)

GREEN, GREEN_LIGHT, GREEN_DARK = (74, 168, 96), (142, 220, 156), (40, 112, 62)
WATER, WATER_LIGHT = (58, 124, 132), (96, 168, 172)
EMBER, ASH, HERB = (255, 138, 34), (92, 84, 70), (86, 122, 46)


def chamber(face, x, y, w, h):
    if face in ("up", "down"):
        return GREEN_LIGHT if face == "up" else GREEN_DARK
    if y >= h - 2:
        return WATER_LIGHT if (x + y) % 4 == 0 else WATER
    return GREEN_LIGHT if x == 1 else GREEN


def tube(face, x, y, w, h):
    if face in ("up", "down"):
        return GREEN_DARK
    return GREEN_LIGHT if x == 0 else GREEN


def bowl(face, x, y, w, h):
    if face == "up":
        return (EMBER, HERB, ASH, EMBER)[x % 2 + 2 * (y % 2)]
    return GREEN_DARK


bong = Prop("bong", [0, 8, -9])
rim = plain(GREEN_LIGHT, GREEN_DARK, GREEN)


def mouth(face, x, y, w, h):
    # Its opening is what its player sees of it, in first person.
    if face == "up":
        return (18, 40, 26) if (x, y) == (1, 1) else GREEN
    return rim(face, x, y, w, h)


bong.cube([-2.5, 2, -11.5], [5, 4, 5], chamber)
bong.cube([-1.5, 6, -10.5], [3, 1, 3], rim)
bong.cube([-1, 7, -10], [2, 7, 2], tube)
bong.cube([-1.5, 13.5, -10.5], [3, 1, 3], mouth)
bong.cube([-0.5, 4, -12], [1, 4, 1], plain(GREEN_DARK), pivot=[0, 4.5, -11.5], rotation=[45, 0, 0])
bong.cube([-1, 6.5, -15], [2, 2, 2], bowl)

# Held once it is out, as the cigarette is, and chosen again from where it goes to the mouth.
held = {"hold": True, "replay": True, "cancel_on_move": False, "first_person": True}
CLIPS = [
    ("beer_drinking", "Drink beer", beer, {**held, "loop_start": 22.5}, []),
    (
        "bong_smoking",
        "Bong",
        bong,
        {**held, "loop_start": 20},
        [
            # The bowl as it is drawn on, and the breath let out after.
            {"kind": "smoke", "on": "bong.bong", "at": [0, 9, -14], "from": 22, "to": 36, "every": 3},
            {
                "kind": "smoke",
                "on": "head",
                "at": [0, 25.5, -6.5],
                "from": 38,
                "to": 49,
                "every": 1,
                "velocity": [0, 0.2, -0.7],
            },
        ],
    ),
]



def written(clip):
    """The clip as JSON, a line to each field and to each bone's channel."""
    fields = []
    for key, value in clip.items():
        if key == "bones":
            bones = [
                f"    {json.dumps(bone)}: {{\n"
                + ",\n".join(f"      {json.dumps(c)}: {json.dumps(k)}" for c, k in channels.items())
                + "\n    }"
                for bone, channels in value.items()
            ]
            fields.append('  "bones": {\n' + ",\n".join(bones) + "\n  }")
        else:
            fields.append(f"  {json.dumps(key)}: {json.dumps(value)}")
    return "{\n" + ",\n".join(fields) + "\n}\n"


if __name__ == "__main__":
    folder = Path(sys.argv[1]) if len(sys.argv) > 1 else None
    for file, name, prop, options, particles in CLIPS:
        geometry, texture = prop.geometry(), png(prop.pixels)
        if folder:
            folder.mkdir(parents=True, exist_ok=True)
            (folder / f"{prop.name}.geo.json").write_text(json.dumps(geometry, indent=1), "utf-8")
            (folder / f"{prop.name}.png").write_bytes(texture)
        path = Path("assets/emotes") / f"{file}.json"
        if not path.exists():
            print(f"{path} is not there yet")
            continue
        clip = json.loads(path.read_text("utf-8"))
        clip.update(name=name, **options)
        clip["models"] = {
            prop.name: {
                "geometry": geometry,
                "texture": base64.b64encode(texture).decode("ascii"),
            }
        }
        clip.pop("particles", None)
        if particles:
            clip["particles"] = particles
        # The keys last, as the other clips have them.
        clip["bones"] = clip.pop("bones")
        path.write_bytes(written(clip).encode("utf-8"))
        print(f"wrote {path}")
