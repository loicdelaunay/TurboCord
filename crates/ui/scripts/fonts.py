"""Makes crates/ui/assets/fonts out of the packages of Fontsource: three weights, Latin only.

    fonts.py <folder with x/<font>/package, from npm> <output>

Needs fonttools and brotli. None of these fonts reserves its name; check the licence of another one.
"""
import pathlib
import sys
from fontTools.ttLib import TTFont
from fontTools.merge import Merger, Options
from fontTools import subset
src, out = map(pathlib.Path, sys.argv[1:3])
FONTS = [("inter","Inter"),("geist","Geist"),("manrope","Manrope"),("plus-jakarta-sans","Plus Jakarta Sans"),("dm-sans","DM Sans"),("figtree","Figtree"),("outfit","Outfit"),("poppins","Poppins"),("nunito","Nunito"),("space-grotesk","Space Grotesk"),("atkinson-hyperlegible-next","Atkinson Hyperlegible Next")]
out.mkdir(parents=True, exist_ok=True); tmp = src/"tmp"; tmp.mkdir(exist_ok=True)
total = 0
for key, family in FONTS:
    package = src/"x"/key/"package"
    for weight, style in [(400,"Regular"),(500,"Medium"),(700,"Bold")]:
        parts = []
        for part in ["latin","latin-ext"]:
            f = TTFont(package/"files"/f"{key}-{part}-{weight}-normal.woff2"); f.flavor = None
            for table in ["fvar","gvar","avar","STAT","MVAR","HVAR","meta","DSIG"]:
                if table in f: del f[table]
            p = tmp/f"{part}.ttf"; f.save(p); parts.append(str(p))
        for drop in [["GSUB"], ["GSUB", "GPOS", "GDEF"]]:
            try:
                font = Merger(Options(drop_tables=drop)).merge(parts); font.save(tmp/"try.ttf"); font = TTFont(tmp/"try.ttf"); break
            except Exception as e:
                print(key, weight, "without", drop, "only:", repr(e)[:110])
        names = font["name"]; names.names = [n for n in names.names if n.nameID in (0,5,13,14)]
        legacy = family if style != "Medium" else f"{family} Medium"
        values = {1: legacy, 2: "Bold" if style=="Bold" else "Regular", 3: f"{family} {style} (TurboCord subset)", 4: f"{family} {style}", 6: f"{family.replace(' ','')}-{style}", 16: family, 17: style}
        for n, v in values.items():
            names.setName(v, n, 3, 1, 0x409)
        o = font["OS/2"]; o.usWeightClass = weight
        o.fsSelection = (o.fsSelection & ~0x61) | (0x20 if style=="Bold" else 0x40)
        font["head"].macStyle = 1 if style=="Bold" else 0
        path = out/f"{key}-{weight}.ttf"; font.save(path)
        opts = subset.Options(); opts.layout_features=["kern","mark","mkmk","ccmp","locl"]; opts.hinting=False; opts.name_IDs=["*"]; opts.notdef_outline=True; opts.name_languages=["*"]
        f = subset.load_font(str(path), opts); s = subset.Subsetter(opts); s.populate(unicodes=f.getBestCmap().keys()); s.subset(f); subset.save_font(f, str(path), opts)
        cmap = TTFont(path).getBestCmap(); missing = [c for c in "éèêëàâçùûîïôœŒÉÀÇ«»’“”…–—€ñßøåłŠž0123" if ord(c) not in cmap]
        size = path.stat().st_size; total += size
        print(f"{path.name:38} {size:7} {len(cmap):5} {''.join(missing)}")
print("total", total)
