#!/usr/bin/env python3
"""Puts the props into assets/emotes/beer_drinking.json and bong_smoking.json.

The emotes are Leo's friend's, made in Blockbench. Their animations move a bone called `beer` and
one called `bong`, whose models are projects of their own (assets/emotes/models), each made about
the origin. `AT` is where the animations have them: the place their bone's pivot was at. It is
worked out from the keys, through which the left hand stays on the mug's handle, or the bong's
tube, and the bong's rim comes to the mouth.

Run from the repository root. With a folder as its argument it also writes each model there as
`<name>.geo.json` and `<name>.png`, as the client's `emotes/models` has them.
"""
import base64
import json
import sys
from pathlib import Path

AT = {"beer": [7, 5, -3], "bong": [-4, 4.75, -10]}


class Prop:
    """A Blockbench project's one group as a bone of Bedrock geometry."""

    def __init__(self, name):
        self.name = name
        project = json.loads((Path("assets/emotes/models") / f"{name}.bbmodel").read_text("utf-8"))
        [group] = project["groups"]
        [texture] = project["textures"]
        self.texture = base64.b64decode(texture["source"].split(",", 1)[1])
        self.size = [texture["uv_width"], texture["uv_height"]]
        # Blockbench counts x the other way from the geometry it exports.
        x, y, z = group["origin"]
        move = [to - at for to, at in zip(AT[name], [-x, y, z])]
        placed = lambda point: [round(p + m, 4) for p, m in zip(point, move)]
        self.cubes = []
        for cube in project["elements"]:
            assert cube["box_uv"] and not cube.get("mirror_uv"), cube["name"]
            low, high = cube["from"], cube["to"]
            out = {
                "origin": placed([-high[0], low[1], low[2]]),
                "size": [h - l for h, l in zip(high, low)],
                "uv": cube.get("uv_offset", [0, 0]),
            }
            if cube.get("inflate"):
                out["inflate"] = cube["inflate"]
            if any(cube.get("rotation", [0])):
                x, y, z = cube["origin"]
                out["pivot"] = placed([-x, y, z])
                x, y, z = cube["rotation"]
                out["rotation"] = [-x, -y, z]
            self.cubes.append(out)

    def geometry(self):
        return {
            "format_version": "1.12.0",
            "minecraft:geometry": [
                {
                    "description": {
                        "identifier": f"geometry.oxide.{self.name}",
                        "texture_width": self.size[0],
                        "texture_height": self.size[1],
                    },
                    "bones": [{"name": self.name, "pivot": AT[self.name], "cubes": self.cubes}],
                }
            ],
        }


beer, bong = Prop("beer"), Prop("bong")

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
            {"kind": "smoke", "on": "bong.bong", "at": [-4.8, 5.8, -10], "from": 22, "to": 36, "every": 3},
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
        geometry, texture = prop.geometry(), prop.texture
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
