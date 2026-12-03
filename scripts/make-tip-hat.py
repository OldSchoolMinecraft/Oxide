#!/usr/bin/env python3
"""Writes assets/emotes/tip_hat.json: the built-in emote that brings a model with it.

The hat is a Bedrock geometry (as Blockbench exports) and a 64x32 texture, both inside the
clip, as a clip another player sends carries them. Run from the repository root.
"""
import base64
import json
import struct
import zlib

WIDTH, HEIGHT = 64, 32


def png(pixels):
    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    raw = b"".join(
        b"\x00" + b"".join(bytes(pixels[y][x]) for x in range(WIDTH)) for y in range(HEIGHT)
    )
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", WIDTH, HEIGHT, 8, 6, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def box_uv(u, v, w, h, d):
    """ModelBox's layout: the rectangles of a w by h by d box unfolded from (u, v)."""
    return {
        "east": (u, v + d, d, h),
        "north": (u + d, v + d, w, h),
        "west": (u + d + w, v + d, d, h),
        "south": (u + d + w + d, v + d, w, h),
        "up": (u + d, v, w, d),
        "down": (u + d + w, v, w, d),
    }


pixels = [[(0, 0, 0, 0)] * WIDTH for _ in range(HEIGHT)]


def paint(rect, colour, speckle=0):
    x0, y0, w, h = rect
    for y in range(y0, y0 + h):
        for x in range(x0, x0 + w):
            shade = ((x * 7 + y * 13) % 5 - 2) * speckle
            pixels[y][x] = tuple(max(0, min(255, c + shade)) for c in colour) + (255,)


FELT, FELT_TOP, FELT_DARK = (34, 34, 40), (46, 46, 54), (22, 22, 27)
BAND, BAND_DARK = (168, 36, 36), (128, 26, 26)

brim = box_uv(0, 0, 10, 1, 10)
crown = box_uv(0, 11, 6, 6, 6)
band = box_uv(24, 11, 6, 1, 6)
for face, rect in brim.items():
    paint(rect, {"up": FELT_TOP, "down": FELT_DARK}.get(face, FELT), 2)
for face, rect in crown.items():
    paint(rect, {"up": FELT_TOP, "down": FELT_DARK}.get(face, FELT), 2)
for face, rect in band.items():
    paint(rect, BAND_DARK if face in ("up", "down") else BAND, 3)

geometry = {
    "format_version": "1.12.0",
    "minecraft:geometry": [
        {
            "description": {
                "identifier": "geometry.oxide.top_hat",
                "texture_width": WIDTH,
                "texture_height": HEIGHT,
            },
            "bones": [
                {
                    # The file has no head of its own: the hat rides on the player's.
                    "name": "hat_base",
                    "parent": "head",
                    "pivot": [0, 32, 0],
                    "cubes": [
                        {"origin": [-5, 32, -5], "size": [10, 1, 10], "uv": [0, 0]},
                        {"origin": [-3, 33, -3], "size": [6, 6, 6], "uv": [0, 11]},
                        {"origin": [-3, 33, -3], "size": [6, 1, 6], "uv": [24, 11], "inflate": 0.2},
                    ],
                }
            ],
        }
    ],
}


def keys(*entries):
    return [
        {"t": t, "v": v, **({"ease": ease} if ease else {})} for t, v, ease in entries
    ]


clip = {
    "format": 1,
    "name": "Tip hat",
    "length": 46,
    "cancel_on_move": False,
    "models": {
        "hat": {
            "geometry": geometry,
            "texture": base64.b64encode(png(pixels)).decode("ascii"),
            "attach": "head",
        }
    },
    "bones": {
        "right_arm": {
            "rot": keys(
                (0, [0, 0, 0], None),
                (8, [-150, -18, 0], "in_out"),
                (34, [-150, -18, 0], None),
                (46, [0, 0, 0], "in_out"),
            ),
            "bend": keys(
                (0, 0, None),
                (8, 62, "in_out"),
                (14, 48, "in_out"),
                (26, 48, None),
                (34, 62, "in_out"),
                (46, 0, "in_out"),
            ),
        },
        "head": {
            "rot": keys(
                (0, [0, 0, 0], None),
                (14, [0, 0, 0], None),
                (20, [14, 0, 0], "in_out"),
                (26, [14, 0, 0], None),
                (34, [0, 0, 0], "in_out"),
            ),
        },
        "hat": {
            "pos": keys(
                (8, [0, 0, 0], None),
                (14, [0, -3, -1], "in_out"),
                (26, [0, -3, -1], None),
                (34, [0, 0, 0], "in_out"),
            ),
            "rot": keys(
                (8, [0, 0, 0], None),
                (14, [-18, 0, 0], "in_out"),
                (26, [-18, 0, 0], None),
                (34, [0, 0, 0], "in_out"),
            ),
        },
    },
}

with open("assets/emotes/tip_hat.json", "w", encoding="utf-8", newline="\n") as out:
    json.dump(clip, out, indent=1)
    out.write("\n")
print("wrote assets/emotes/tip_hat.json")
