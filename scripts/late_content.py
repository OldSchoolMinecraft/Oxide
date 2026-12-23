"""Cuts data/late-content.json from DumpLateContent.java's output for Release 1.0 and Beta 1.8.1.

usage: python -I late_content.py <1.0.json> <b1.8.1.json> <beta-reference.json> <out>

Every number is what the game's own classes gave. The English names are Oxide's list below.
"""
import json
import sys

new, old, beta = (json.load(open(path, encoding="utf8")) for path in sys.argv[1:4])
NAMES = {
    97: "Silverfish Stone", 98: "Stone Bricks", 99: "Huge Brown Mushroom", 100: "Huge Red Mushroom",
    101: "Iron Bars", 102: "Glass Pane", 103: "Melon", 104: "Pumpkin Stem", 105: "Melon Stem",
    106: "Vines", 107: "Fence Gate", 108: "Brick Stairs", 109: "Stone Brick Stairs", 110: "Mycelium",
    111: "Lily Pad", 112: "Nether Brick", 113: "Nether Brick Fence", 114: "Nether Brick Stairs",
    115: "Nether Wart Plant", 116: "Enchantment Table", 117: "Brewing Stand", 118: "Cauldron",
    119: "End Portal", 120: "End Portal Frame", 121: "End Stone", 122: "Dragon Egg",
    360: "Melon Slice", 361: "Pumpkin Seeds", 362: "Melon Seeds", 363: "Raw Beef", 364: "Steak",
    365: "Raw Chicken", 366: "Cooked Chicken", 367: "Rotten Flesh", 368: "Ender Pearl",
    369: "Blaze Rod", 370: "Ghast Tear", 371: "Gold Nugget", 372: "Nether Wart", 373: "Potion",
    374: "Glass Bottle", 375: "Spider Eye", 376: "Fermented Spider Eye", 377: "Blaze Powder",
    378: "Magma Cream", 379: "Brewing Stand", 380: "Cauldron", 381: "Eye of Ender",
    382: "Glistering Melon",
}
# The rule that gives each block and item.
GROUPS = {
    "content.stone_bricks": [97, 98, 109],
    "content.brick_stairs": [108],
    "content.panes": [101, 102],
    "content.fence_gates": [107],
    "content.melons": [103, 104, 105, 360, 361, 362],
    "content.huge_mushrooms": [99, 100],
    "content.vines": [106],
    "content.lily_pads": [111],
    "content.mycelium": [110],
    "content.meats": [363, 364, 365, 366, 367],
    "content.nether_brick": [112, 113, 114],
    "content.nether_wart": [115, 372],
    "content.monster_items": [369, 370, 371, 375, 377, 378],
    "content.ender_items": [368, 381],
    "content.end_blocks": [119, 120, 121, 122],
    "content.records": list(range(2258, 2267)),
    "mechanics.enchanting": [116],
    "mechanics.brewing": [117, 118, 373, 374, 376, 379, 380, 382],
}
GROUP = {id: key for key, ids in GROUPS.items() for id in ids}
known = {b["id"] for b in beta["blocks"]} | {i["id"] for i in beta["items"]}
early = {b["id"] for b in old["blocks"]} | {i["id"] for i in old["items"]}
hand = dict(new["by_hand"])
record = {i: n for i, n in zip(range(2258, 2267), "blocks chirp far mall mellohi stal strad ward 11".split())}

blocks = []
for b in new["blocks"]:
    if b["id"] in known:
        continue
    blocks.append({
        "id": b["id"], "name": NAMES[b["id"]], "group": GROUP[b["id"]],
        "since": "b1.8.1" if b["id"] in early else "1.0",
        **{k: b[k] for k in ("hardness", "resistance", "opaque", "solid", "opacity", "light",
                             "slip", "ticks", "sound", "volume", "pitch", "min", "max", "tiles", "drops")},
        "by_hand": hand[b["id"]],
    })
items = []
for i in new["items"]:
    if i["id"] < 256 or i["id"] in known:
        continue
    items.append({
        "id": i["id"], "name": NAMES.get(i["id"], "Music Disc"), "group": GROUP[i["id"]],
        "since": "b1.8.1" if i["id"] in early else "1.0",
        **{k: i[k] for k in ("max_stack", "max_damage", "subtypes", "full3d", "icon", "use", "duration")},
        **{k: i[k] for k in ("heal", "saturation", "meat") if k in i},
        **({"record": record[i["id"]]} if i["id"] in record else {}),
    })


def recipe(r):
    return json.dumps([r["w"], r["h"], r["in"], r["out"]])


def beta_recipe(r):
    cells = [None if c is None else [c["id"], 1, c.get("damage", 0)] for c in r["ingredients"]]
    out = r["output"]
    return json.dumps([r.get("width") or 0, r.get("height") or 0, cells, [out["id"], out["count"], out.get("damage", 0)]])


had = {beta_recipe(r) for r in beta["recipes"]}
early_recipes = {recipe(r) for r in old["recipes"]}
recipes = []
for r in new["recipes"]:
    # The blocks of ore, which Beta 1.7.3 has too, in a loop of its own.
    if recipe(r) in had or r["out"][0] in (22, 41, 42, 57):
        continue
    ids = [c[0] for c in r["in"] if c] + [r["out"][0]]
    groups = sorted({GROUP[i] for i in ids if i in GROUP})
    if r["out"] == [44, 3, 4]:
        groups = ["content.brick_stairs"]
    elif r["out"][0] == 282:
        groups = ["content.stew_any_order"]
    assert groups, r
    recipes.append({"w": r["w"], "h": r["h"], "in": r["in"], "out": r["out"], "groups": groups,
                    "since": "b1.8.1" if recipe(r) in early_recipes else "1.0"})
smelted = {s["input"] for s in beta["smelting"]}
early_smelting = {s[0] for s in old["smelting"]}
smelting = [{"in": i, "out": o, "groups": [GROUP[i]] if i in GROUP else ["content.ore_smelting"],
             "since": "b1.8.1" if i in early_smelting else "1.0"} for i, o in new["smelting"] if i not in smelted]
late = {b["id"] for b in blocks}
tools = [t for t in new["tools"] if t[1] in late]
fire = [f for f in new["fire"] if f[0] in late]
beta_damage = {i["id"]: i["max_damage"] for i in beta["items"]}
durability = [[i["id"], i["max_damage"]] for i in new["items"]
              if i["id"] in beta_damage and i["max_damage"] != beta_damage[i["id"]]]
with open(sys.argv[4], "w", encoding="utf8", newline="\n") as out:
    parts = {"blocks": blocks, "items": items, "recipes": recipes, "smelting": smelting}
    out.write('{\n"format": 1,\n"source": "Release 1.0 client classes; since from Beta 1.8.1\'s",\n')
    for name, rows in parts.items():
        out.write(f'"{name}": [\n' + ",\n".join(json.dumps(r) for r in rows) + "\n],\n")
    out.write(f'"tools": {json.dumps(tools)},\n"fire": {json.dumps(fire)},\n"durability": {json.dumps(durability)}\n}}\n')
print(len(blocks), len(items), len(recipes), len(smelting), len(tools))
for r in recipes:
    print(r["w"], r["h"], [c and [c[0], c[2]] for c in r["in"]], r["out"], r["groups"], r["since"])
