"""Makes the two fonts of the widgets from Google Sans Flex, in the weights the website draws the small
window with. It takes the web fonts of Google Fonts: the one with Latin letters, and that with the rest of
them, such as those of Turkish.

    python make_fonts.py <latin.woff2> <the rest.woff2>
"""

import sys
from pathlib import Path

from fontTools.merge import Merger
from fontTools.subset import Options, Subsetter
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

HERE = Path(__file__).parent


def main(latin: str, more: str) -> None:
    for file, family, weight in (("title.ttf", "Some Mini Title", 600), ("text.ttf", "Some Mini Text", 440)):
        parts = []
        for index, source in enumerate((latin, more)):
            font = TTFont(source)
            font.flavor = None
            keep = set(font.getBestCmap())
            if parts:
                keep -= set(TTFont(parts[0]).getBestCmap())
            options = Options(layout_features=["kern"], hinting=False, name_IDs=[], notdef_outline=True)
            subsetter = Subsetter(options)
            subsetter.populate(unicodes=keep)
            subsetter.subset(font)
            font = instantiateVariableFont(font, {"wght": weight, "wdth": 100, "ROND": 0})
            for tag in ("STAT", "MVAR", "HVAR", "avar", "GDEF", "GSUB", "DSIG", "meta", "gasp"):
                if tag in font:
                    del font[tag]
            part = HERE / f"part{index}.ttf"
            font.save(part)
            parts.append(str(part))
        font = Merger().merge(parts)
        name = font["name"]
        name.names = []
        # Windows doesn't take a font without the names 3 and 5.
        joined = family.replace(" ", "")
        named = {1: family, 2: "Regular", 3: family, 4: family, 5: "Version 1.0", 6: joined}
        for identity, text in named.items():
            name.setName(text, identity, 3, 1, 0x409)
        font["OS/2"].usWeightClass = 400
        font.save(HERE / file)
        for part in parts:
            Path(part).unlink()
        size = (HERE / file).stat().st_size
        print(file, size, len(font.getBestCmap()), font["head"].unitsPerEm, font["hhea"].ascent, font["hhea"].descent)


main(*sys.argv[1:])
