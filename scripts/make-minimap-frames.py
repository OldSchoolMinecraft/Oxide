"""Draws the frames of the oxide-minimap mod's maps (mods/oxide-minimap/assets).

A frame is a rim of bevelled graphite lit from the upper left, 1.5 GUI units wide, about a map
64 units a side. It is drawn once for each size a GUI unit can have in pixels, so that it lies
pixel for pixel on the screen: `round-N.png` whole, and `square-N.png` as its two corners with
one unit between them, which the mod stretches. `disc.png` is the round map's mask.

    python scripts/make-minimap-frames.py      (needs Pillow)
"""

from math import hypot
from pathlib import Path

from PIL import Image

OUT = Path(__file__).resolve().parent.parent / "mods/oxide-minimap/assets"
SCALES = range(1, 9)
RIM = 2  # units of the picture outside the map, on each side


def smoothstep(low, high, x):
    t = min(max((x - low) / (high - low), 0), 1)
    return t * t * (3 - 2 * t)


def mix(a, b, t):
    return [x + (y - x) * t for x, y in zip(a, b)]


def sign(x):
    return (x > 0) - (x < 0)


def rim(x, y, radius, soft, is_round):
    """The rim's colour and alpha at a place from the map's middle, in units."""
    ax, ay = abs(x), abs(y)
    if is_round:
        away = max(hypot(x, y), 0.01)
        distance = away - radius
        normal = (x / away, y / away)
    else:
        straight = max(ax, ay) - radius
        chamfer = (ax + ay - 2 * radius + 2) * 0.7071068
        distance = max(straight, chamfer)
        if chamfer > straight:
            normal = (sign(x) * 0.7071068, sign(y) * 0.7071068)
        else:
            normal = (sign(x), 0) if ax > ay else (0, sign(y))
    edge = 1 - smoothstep(1.5 - soft, 1.5 + soft, distance)
    inner = 1 - smoothstep(-soft, soft, distance)
    light = min(max(0.54 - (normal[0] * 0.22 + normal[1] * 0.43), 0), 1)
    bevel = smoothstep(0, 0.5, distance) * (1 - smoothstep(0.9, 1.45, distance))
    metal = mix((0.30, 0.38, 0.40), (0.74, 0.82, 0.83), light)
    color = mix((0.11, 0.15, 0.18), metal, bevel)
    return [round(v * 255) for v in (*color, edge * (1 - inner))]


def frame(scale, radius, is_round):
    side = round((radius + RIM) * 2 * scale)
    image = Image.new("RGBA", (side, side))
    for py in range(side):
        for px in range(side):
            x, y = ((p + 0.5) / scale - radius - RIM for p in (px, py))
            color = rim(x, y, radius, 0.5 / scale, is_round)
            if color[3]:
                image.putpixel((px, py), tuple(color))
    return image


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    for scale in SCALES:
        frame(scale, 32, True).save(OUT / f"round-{scale}.png", optimize=True)
        # Corners of 8 units and one between: a map of 13.
        frame(scale, 6.5, False).save(OUT / f"square-{scale}.png", optimize=True)
    disc = Image.new("RGBA", (512, 512))
    for y in range(512):
        for x in range(512):
            if hypot(x - 255.5, y - 255.5) <= 256:
                disc.putpixel((x, y), (255, 255, 255, 255))
    disc.save(OUT / "disc.png", optimize=True)


if __name__ == "__main__":
    main()
