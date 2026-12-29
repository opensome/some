"""Cuts the few symbols the widgets show out of Material Symbols Rounded, which has thousands.

    python make_icons.py <MaterialSymbolsRounded.ttf> <MaterialSymbolsRounded.codepoints>
"""

import sys
from pathlib import Path

from fontTools.subset import Options, Subsetter
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

SYMBOLS = {
    "A": "open_in_full",
    "B": "close",
    "C": "skip_previous",
    "D": "skip_next",
    "E": "pause",
    "F": "play_arrow",
    "G": "music_note",
}


def main(source: str, names: str) -> None:
    font = TTFont(source)
    points = {}
    for line in Path(names).read_text().splitlines():
        name, point = line.split()
        points[name] = int(point, 16)
    cmap = font.getBestCmap()
    glyphs = {ord(letter): cmap[points[name]] for letter, name in SYMBOLS.items()}
    options = Options(layout_features=[], name_IDs=[], notdef_outline=False, hinting=False)
    subsetter = Subsetter(options)
    subsetter.populate(glyphs=glyphs.values())
    subsetter.subset(font)
    font = instantiateVariableFont(font, {"FILL": 1, "wght": 500, "GRAD": 0, "opsz": 24})
    for table in font["cmap"].tables:
        table.cmap = dict(glyphs)
    table = next(table for table in font["cmap"].tables if table.format == 4)
    # Windows only takes a font whose table is for Windows, and that has the names 3 and 5.
    table.platformID, table.platEncID = 3, 1
    font["cmap"].tables = [table]
    for tag in ("GSUB", "GPOS", "GDEF", "STAT", "MVAR", "HVAR", "avar", "DSIG", "meta"):
        if tag in font:
            del font[tag]
    name = font["name"]
    name.names = []
    family = "Some Mini Icons"
    named = {1: family, 2: "Regular", 3: family, 4: family, 5: "Version 1.0", 6: "SomeMiniIcons"}
    for identity, text in named.items():
        name.setName(text, identity, 3, 1, 0x409)
    out = Path(__file__).with_name("icons.ttf")
    font.save(out)
    print(out, out.stat().st_size)


main(*sys.argv[1:])
