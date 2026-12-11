"""Build Oxide's English-to-key index from release 1.6.4's en_US.lang.

Usage: build_lang_index.py <en_US.lang> <oxide src dir> <vanilla-inventory.json> <out.tsv>

Every string Oxide already shows (string literals in its sources, and Beta's item names)
that is also a value in en_US.lang is written with the key 1.6.4 translates it by. Nothing
of en_US.lang that Oxide does not already contain is written.
"""
import json
import re
import sys
from pathlib import Path

lang_path, src_dir, inventory_path, out_path = sys.argv[1:5]

# value -> keys, in file order
by_value = {}
for line in Path(lang_path).read_text(encoding="utf-8").splitlines():
    if not line or line.startswith("#") or "=" not in line:
        continue
    key, value = line.split("=", 1)
    by_value.setdefault(value, []).append(key)

# Which key wins when several share an English text: the menus first, then names.
UI_ORDER = [
    "gui.", "menu.", "options.", "selectWorld.", "createWorld.", "multiplayer.",
    "selectServer.", "addServer.", "controls.", "key.", "deathScreen.", "container.",
    "inventory.", "itemGroup.", "gameMode.", "language", "texturePack.", "resourcePack.",
    "connect.", "disconnect.", "stat.", "achievement.", "demo.", "chat.", "death.",
    "tile.", "item.", "entity.",
]
ITEM_ORDER = ["tile.", "item.", "entity."] + UI_ORDER


def pick(keys, order):
    def rank(key):
        for i, prefix in enumerate(order):
            if key.startswith(prefix):
                return i
        return len(order)
    # Descriptions and the like are not names.
    keys = [k for k in keys if not k.endswith(".desc")] or keys
    return min(keys, key=lambda k: (rank(k), keys.index(k)))


literal = re.compile(r'"((?:[^"\\]|\\.)*)"')
strings = set()
for path in Path(src_dir).rglob("*.rs"):
    if path.name == "tests.rs" or "tests" in path.parts:
        continue
    for match in literal.finditer(path.read_text(encoding="utf-8")):
        text = match.group(1)
        if "\\" in text or "{" in text:
            # A format string: only its fixed "Label: " part can be a label.
            head = text.split(": ", 1)[0]
            if head != text and "{" not in head and "\\" not in head:
                strings.add(head)
            continue
        strings.add(text)
        if ": " in text:
            head, tail = text.split(": ", 1)
            strings.add(head)
            strings.add(tail)
        if text.endswith("..."):
            strings.add(text[:-3])

items = set()
inventory = json.loads(Path(inventory_path).read_text(encoding="utf-8"))
for item in inventory["items"]:
    for name in item["names"]:
        if name:
            items.add(name)

# Keys that only share a word with something Oxide says: Realms, fireworks, enchantments,
# skulls and the translation test. Resource packs are 1.6.4's name for what Beta calls texture
# packs: its words for them would rename Beta's, so Oxide's stay in English.
SKIP = ("mco.", "translation.test", "enchantment.", "item.fireworksCharge.", "item.skull.",
        "item.fireworks.", "potion.", "commands.", "demo.", "book.", "entity.generic",
        "resourcePack.", "options.resourcepack")
# The frame rate limit's name is "Performance" in 1.6.4's American English and "Max Framerate"
# in other languages. Oxide's Performance screen is not that option, and keeps its own name.
SKIP_KEYS = {"options.framerateLimit"}
for value in list(by_value):
    kept = [k for k in by_value[value] if not k.startswith(SKIP) and k not in SKIP_KEYS]
    if kept and "%" not in value:
        by_value[value] = kept
    else:
        del by_value[value]

# Beta's wording where it is not 1.6.4's: the item is the same.
OVERRIDES = {
    "Sapling": "tile.sapling.oak.name",
    "Wooden Stairs": "tile.stairsWood.name",
    "Jack 'o' Lantern": "tile.litpumpkin.name",
    "Normal": "options.difficulty.normal",
}
lower = {}
for value, keys in by_value.items():
    lower.setdefault(value.lower(), []).extend(keys)


def find(text):
    """The keys of the value `text` is, exactly or but for its capitals."""
    if text in by_value:
        return by_value[text]
    # A label, not a key's name or a command's word: it starts with a capital and is not
    # all capitals.
    if len(text) > 3 and text[0].isupper() and not text.isupper():
        return lower.get(text.lower())
    return None


index = {}
for text in sorted(strings):
    keys = find(text)
    # One or two characters match too much by accident (ON and OK are kept).
    if keys and (len(text) > 2 or text in ("ON", "OK")):
        index[text] = pick(keys, UI_ORDER)
for text in sorted(items):
    keys = find(text)
    if keys:
        index[text] = pick(keys, ITEM_ORDER)
for text, key in OVERRIDES.items():
    if text in strings or text in items:
        index[text] = key

missing = sorted(name for name in items if name not in index)
inexact = sorted(text for text in index if text not in by_value and text not in OVERRIDES)
print("matched but for capitals:", "; ".join(inexact))
with open(out_path, "w", encoding="utf-8", newline="\n") as out:
    for text in sorted(index):
        out.write(f"{text}\t{index[text]}\n")

print(f"{len(index)} strings indexed; {len(items)} item names, {len(missing)} without a 1.6.4 twin:")
for name in missing:
    print("  ", name)
