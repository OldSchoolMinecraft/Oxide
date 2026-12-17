"""Writes Better Night Sky's visitor: the saucer and the cow it takes, as Bedrock geometry
(`.geo.json`, which `oxide.assets.model` reads) with their pictures, all drawn here from
nothing (no game texture is used).

    python scripts/make-visitor-models.py

Each part the mod moves by itself is a model of its own, made about the point it turns on:
the saucer's hull, its spinning rim, its glass dome and one door of its hatch; the cow's
body, head and a leg (drawn four times). Units are the model's pixels, 16 to a block, Y up
from the model's own origin; the cow faces -Z (north). The disc of the saucer is squares
turned about the vertical by 22.5 or 45 degrees, which together are near enough round.
Squares that overlap share flat-coloured tops and undersides, so where they lie in one
plane nothing flickers.
"""

import json
import random
from pathlib import Path

from PIL import Image

OUT = Path(__file__).resolve().parent.parent / "mods" / "better-night-sky" / "assets" / "visitor"
SIDE = 64
FACES = ("north", "south", "east", "west", "up", "down")


def cube(origin, size, faces, turn=0.0, pivot=None):
    """A cube with each of its six faces drawn from a rectangle of the picture:
    `faces` maps a face to (u, v, width, height), or `all` to one rectangle for all."""
    uv = {}
    for face in FACES:
        u, v, w, h = faces.get(face, faces.get("all"))
        uv[face] = {"uv": [u, v], "uv_size": [w, h]}
    out = {"origin": list(origin), "size": list(size), "uv": uv}
    if turn:
        x, y, z = origin
        sx, sy, sz = size
        out["rotation"] = [0, turn, 0]
        out["pivot"] = pivot or [x + sx / 2, y + sy / 2, z + sz / 2]
    return out


def disc(side, low, high, faces, turns):
    """A layer of the saucer: squares `side` across about the vertical axis, from `low`
    to `high`, each turned by one of `turns`."""
    half = side / 2
    return [
        cube((-half, low, -half), (side, high - low, side), faces, turn, [0, low, 0])
        for turn in turns
    ]


def model(name, cubes):
    return {
        "format_version": "1.12.0",
        "minecraft:geometry": [
            {
                "description": {
                    "identifier": f"geometry.better_night_sky.{name}",
                    "texture_width": SIDE,
                    "texture_height": SIDE,
                },
                "bones": [{"name": f"visitor_{name}", "pivot": [0, 0, 0], "cubes": cubes}],
            }
        ],
    }


def fill(image, rect, color):
    u, v, w, h = rect
    for x in range(u, u + w):
        for y in range(v, v + h):
            image.putpixel((x, y), color)


def shade(color, by):
    return tuple(max(0, min(255, round(c * by))) for c in color[:3]) + (255,)


ROUND = [0, 22.5, 45, 67.5]
OCTAGON = [0, 45]


def saucer():
    # The hull: its belly, the lip over the rim, the deck and the pilot under the dome.
    hull = Image.new("RGBA", (SIDE, SIDE), (0, 0, 0, 255))
    metal = (150, 158, 170)
    band = (0, 0, 32, 8)
    for x in range(32):
        for y in range(8):
            seam = x % 8 == 0 or y == 0 or y == 7
            hull.putpixel((x, y), shade(metal, 0.72 if seam else 1.0 - 0.04 * (y % 3)))
    flat_top, flat_under = (0, 8, 8, 8), (8, 8, 8, 8)
    fill(hull, flat_top, shade(metal, 1.05))
    fill(hull, flat_under, shade(metal, 0.85))
    # The pilot: a grey-green body and a large head with two black eyes on its front.
    skin = (128, 196, 120, 255)
    pilot_body, pilot_side, pilot_face = (16, 8, 8, 8), (24, 8, 8, 8), (32, 8, 8, 8)
    fill(hull, pilot_body, shade(skin, 0.7))
    fill(hull, pilot_side, skin)
    fill(hull, pilot_face, skin)
    for x, y in [(33, 11), (34, 11), (34, 12), (37, 11), (38, 11), (37, 12)]:
        hull.putpixel((x, y), (10, 12, 16, 255))
    hull.putpixel((35, 14), shade(skin, 0.6))
    hull.putpixel((36, 14), shade(skin, 0.6))
    sides = {"north": band, "south": band, "east": band, "west": band, "up": flat_top, "down": flat_under}
    cubes = (
        disc(56, -5, 0, sides, OCTAGON)
        + disc(80, 5, 8, sides, OCTAGON)
        + disc(56, 8, 12, sides, OCTAGON)
        + [
            cube((-3, 12, -2), (6, 5, 4), {"all": pilot_body}),
            cube((-4, 17, -3.5), (8, 7, 7), {"all": pilot_side, "north": pilot_face}),
        ]
    )
    write("hull", model("hull", cubes), hull)

    # The rim, which spins: dark ports and bright panels round its side.
    rim = Image.new("RGBA", (SIDE, SIDE), (0, 0, 0, 255))
    side = (0, 0, 48, 5)
    for x in range(48):
        for y in range(5):
            if 1 <= y <= 3 and x % 12 in (4, 5, 6, 7):
                color = (24, 30, 44, 255) if y != 1 else (60, 74, 100, 255)
            elif x % 12 == 0:
                color = shade(metal, 0.6)
            else:
                color = shade(metal, 1.1 if y == 0 else 0.92)
            rim.putpixel((x, y), color)
    top, under = (0, 8, 8, 8), (8, 8, 8, 8)
    fill(rim, top, shade(metal, 0.98))
    fill(rim, under, shade(metal, 0.8))
    faces = {"north": side, "south": side, "east": side, "west": side, "up": top, "down": under}
    # Sixteen lamps round its side, one on the middle of each face of the squares, in four
    # colours by turns: the mod flashes a few at a time over them, running round.
    colors = [(230, 70, 70), (235, 200, 60), (80, 220, 120), (80, 180, 235)]
    for i, color in enumerate(colors):
        fill(rim, (16 + 4 * i, 8, 4, 4), color + (255,))
    lamps = []
    for i in range(16):
        lamp = {"all": (16 + 4 * (i % 4), 8, 4, 4)}
        if i == 0:
            lamps.append(cube((-1.5, 1, -49), (3, 3, 1), lamp))
        else:
            lamps.append(cube((-1.5, 1, -49), (3, 3, 1), lamp, i * 22.5, [0, 0, 0]))
    write("rim", model("rim", disc(96, 0, 5, faces, ROUND) + lamps), rim)

    # The dome: pale glass, drawn seen-through by the mod.
    dome = Image.new("RGBA", (SIDE, SIDE), (0, 0, 0, 255))
    glass = (0, 0, 16, 16)
    for x in range(16):
        for y in range(16):
            dome.putpixel((x, y), (170, 230, 255, 255) if (x + y) % 7 else (235, 250, 255, 255))
    all_glass = {"all": glass}
    cubes = disc(40, 12, 22, all_glass, ROUND) + disc(28, 22, 27, all_glass, OCTAGON) + disc(14, 27, 30, all_glass, OCTAGON)
    write("dome", model("dome", cubes), dome)

    # One door of the hatch: the half of a square 24 across on +X, under the belly.
    hatch = Image.new("RGBA", (SIDE, SIDE), (0, 0, 0, 255))
    plate = (0, 0, 12, 24)
    for x in range(12):
        for y in range(24):
            hatch.putpixel((x, y), shade(metal, 0.45 if x == 11 or y % 6 == 0 else 0.62))
    write("hatch", model("hatch", [cube((0, -1.5, -12), (12, 1.5, 24), {"all": plate})]), hatch)


def cow():
    random.seed(1947)
    picture = Image.new("RGBA", (SIDE, SIDE), (0, 0, 0, 255))
    hide, white, pink = (76, 52, 36, 255), (232, 226, 214, 255), (226, 152, 150, 255)

    def coat(rect, patches):
        u, v, w, h = rect
        fill(picture, rect, hide)
        for _ in range(patches):
            cx, cy, r = random.uniform(u, u + w), random.uniform(v, v + h), random.uniform(1.6, 3.6)
            for x in range(u, u + w):
                for y in range(v, v + h):
                    if (x + 0.5 - cx) ** 2 + ((y + 0.5 - cy) * 1.2) ** 2 < r * r:
                        picture.putpixel((x, y), white)
        for x in range(u, u + w):
            for y in range(v, v + h):
                if random.random() < 0.08:
                    picture.putpixel((x, y), shade(picture.getpixel((x, y)), 0.88))

    # The body, 10 wide, 10 high and 16 long, about its middle.
    east, west, top, under, front, back = (0, 0, 16, 10), (16, 0, 16, 10), (32, 0, 10, 16), (42, 0, 10, 16), (0, 10, 10, 10), (10, 10, 10, 10)
    for rect, patches in [(east, 3), (west, 3), (top, 3), (front, 1), (back, 2)]:
        coat(rect, patches)
    fill(picture, under, shade(hide, 0.8))
    udder = (52, 0, 6, 6)
    fill(picture, udder, pink)
    body = [
        cube((-5, -5, -8), (10, 10, 16), {"east": east, "west": west, "up": top, "down": under, "north": front, "south": back}),
        cube((-2, -6, 2), (4, 1, 5), {"all": udder}),
    ]
    write("cow_body", model("cow_body", body), None)

    # The head, hung from the neck at the origin and reaching forward (-Z): a white blaze,
    # dark eyes, a pink muzzle and two short horns.
    face, nape, cheek_e, cheek_w, crown, chin = (0, 20, 8, 8), (8, 20, 8, 8), (16, 20, 6, 8), (22, 20, 6, 8), (28, 20, 8, 6), (36, 20, 8, 6)
    for rect in (nape, cheek_e, cheek_w, crown):
        coat(rect, 1)
    fill(picture, chin, shade(hide, 0.8))
    fill(picture, face, hide)
    for x in range(3, 5):
        for y in range(0, 6):
            picture.putpixel((x, 20 + y), white)
    for x, y in [(1, 3), (6, 3)]:
        picture.putpixel((x, 20 + y), (12, 10, 10, 255))
        picture.putpixel((x, 20 + y - 1), white)
    muzzle, horn = (44, 20, 6, 6), (50, 20, 4, 4)
    fill(picture, muzzle, pink)
    picture.putpixel((45, 22), (120, 60, 60, 255))
    picture.putpixel((48, 22), (120, 60, 60, 255))
    fill(picture, horn, (220, 214, 196, 255))
    head = [
        cube((-4, -3, -6), (8, 8, 6), {"north": face, "south": nape, "east": cheek_e, "west": cheek_w, "up": crown, "down": chin}),
        cube((-2, -3, -7), (4, 3, 1), {"all": muzzle}),
        cube((-5, 3, -4), (1, 3, 1), {"all": horn}),
        cube((4, 3, -4), (1, 3, 1), {"all": horn}),
    ]
    write("cow_head", model("cow_head", head), None)

    # A leg, hung from the hip at the origin: the coat above white socks and dark hooves.
    leg_side, leg_top, hoof = (0, 32, 4, 12), (8, 32, 4, 4), (12, 32, 4, 4)
    for x in range(4):
        for y in range(12):
            color = hide if y < 7 else white if y < 10 else (40, 34, 30, 255)
            picture.putpixel((x, 32 + y), color)
    fill(picture, leg_top, hide)
    fill(picture, hoof, (40, 34, 30, 255))
    leg = [cube((-2, -12, -2), (4, 12, 4), {"all": leg_side, "up": leg_top, "down": hoof})]
    write("cow_leg", model("cow_leg", leg), None)
    picture.save(OUT / "cow.png")


def glows():
    # A soft round light, for the lamps' halos, the open hatch and the beam's foot.
    glow = Image.new("RGBA", (32, 32))
    for x in range(32):
        for y in range(32):
            far = ((x - 15.5) ** 2 + (y - 15.5) ** 2) ** 0.5 / 16
            light = max(0.0, 1 - far) ** 2
            glow.putpixel((x, y), (255, 255, 255, round(255 * light)))
    glow.save(OUT / "glow.png")
    # The beam's side: bright at the top and in the middle of its width, fading downward
    # and to its edges.
    beam = Image.new("RGBA", (16, 64))
    for x in range(16):
        for y in range(64):
            across = 1 - abs(x - 7.5) / 8
            down = 1 - 0.55 * y / 63
            streak = 0.85 + 0.15 * ((x * 7 + y // 6) % 3 == 0)
            beam.putpixel((x, y), (255, 255, 255, round(255 * min(1, across ** 0.7 * down * streak))))
    beam.save(OUT / "beam.png")


def write(name, geometry, picture):
    (OUT / f"{name}.geo.json").write_text(json.dumps(geometry, indent=1) + "\n", newline="\n")
    if picture is not None:
        picture.save(OUT / f"{name}.png")


if __name__ == "__main__":
    OUT.mkdir(parents=True, exist_ok=True)
    saucer()
    cow()
    glows()
    print("written to", OUT)
