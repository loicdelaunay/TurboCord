#!/usr/bin/env python3
"""Regenerates assets/emoji.tsv from an unpacked `emojibase-data` npm package (MIT).

usage: python3 -I emoji.py <path/to/package> > assets/emoji.tsv

Columns: emoji, group, tones (1 when the five skin tones exist), shortcodes,
English name, English keywords, French name, French keywords.
"""
import json
import sys

MAX_VERSION = 16  # newer emoji are missing from most system fonts
TONES = "\U0001F3FB\U0001F3FC\U0001F3FD\U0001F3FE\U0001F3FF"

root = sys.argv[1]
load = lambda path: json.load(open(f"{root}/{path}", encoding="utf-8"))
english, french = load("en/data.json"), {e["hexcode"]: e for e in load("fr/data.json")}
codes = [load(f"en/shortcodes/{name}.json") for name in ("joypixels", "iamcal", "github", "emojibase")]


def toned(emoji, tone):
    rest = emoji[1:].removeprefix("\uFE0F")
    return emoji[0] + tone + rest


for e in english:
    if e.get("group") in (None, 2) or e["version"] > MAX_VERSION:
        continue
    fr = french[e["hexcode"]]
    short = []
    for table in codes:
        found = table.get(e["hexcode"], [])
        short += [c for c in ([found] if isinstance(found, str) else found) if c not in short]
    skins = [s["emoji"] for s in e.get("skins", []) if isinstance(s.get("tone"), int)]
    tones = skins == [toned(e["emoji"], t) for t in TONES]
    words = lambda x: " ".join(x.get("tags", []))
    row = [e["emoji"], str(e["group"]), str(int(tones)), " ".join(short), e["label"], words(e), fr["label"], words(fr)]
    assert not any("\t" in c or "\n" in c for c in row)
    print("\t".join(row))
