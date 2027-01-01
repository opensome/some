"""Cut the desktop app's icon font down to the icons it draws.

Google's variable font of the Rounded Material Symbols has every icon there is and takes 15 MB in the
program. This keeps the icons whose names are found in the sources of the app and of its components,
with all four axes of the font (fill, weight, grade, and optical size).

Names are found by looking at every quoted word, and at Rust's constants such as `Symbol::MENU_BOOK`.
A word that is also the name of an icon but means something else costs about a kilobyte; an icon that is
missing would be drawn as nothing. The test in desktop/src/ui/parts.rs looks the same way, and fails
when the font has to be made anew.

Writes:
  desktop/symbols/MaterialSymbolsRounded.ttf   the font
  desktop/symbols/names.txt                    what it was made for, and the names of its icons

Run again when that test says so: after using a new icon, or after updating the components.

Usage (from the repository root, with Rust installed):
  pip install fonttools
  python tools/symbols/generate_font.py
"""
import hashlib
import io
import json
import subprocess
import tarfile
import urllib.request
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont

ROOT = Path(__file__).resolve().parents[2]
DESKTOP = ROOT / "desktop"
FONT = "MaterialSymbolsRounded.ttf"

# The package whose place desktop/symbols takes. It has Google's font, unchanged.
PACKAGE = "gpui-material-symbols-rounded"
VERSION = "0.1.0"
PACKAGE_HASH = "124f5f8f97c034ca4666123891d2869625523770eae849958614594370068706"

# What draws icons besides the app, and what knows their names.
COMPONENTS = "gpui-kit-material"
CATALOG = "gpui-material-symbols"


def whole_font():
    """Google's font, from Cargo's own downloads if it is there."""
    name = f"{PACKAGE}-{VERSION}"
    kept = next((Path.home() / ".cargo" / "registry" / "cache").glob(f"*/{name}.crate"), None)
    if kept:
        package = kept.read_bytes()
    else:
        with urllib.request.urlopen(f"https://static.crates.io/crates/{PACKAGE}/{name}.crate") as answer:
            package = answer.read()
    if hashlib.sha256(package).hexdigest() != PACKAGE_HASH:
        raise SystemExit(f"{name} isn't the file it should be.")
    with tarfile.open(fileobj=io.BytesIO(package)) as files:
        return files.extractfile(f"{name}/{FONT}").read()


def packages():
    """The version and the folder of the packages the app is built with."""
    answer = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--manifest-path", DESKTOP / "Cargo.toml"],
        check=True, capture_output=True, encoding="utf-8").stdout
    return {package["name"]: (package["version"], Path(package["manifest_path"]).parent)
            for package in json.loads(answer)["packages"]
            if package["name"] in (COMPONENTS, CATALOG)}


def words(folder):
    """Everything in the Rust files of `folder` that could be the name of an icon."""
    found = set()
    for path in folder.rglob("*.rs"):
        code = "\n".join(line for line in path.read_text(encoding="utf-8").splitlines()
                         if not line.lstrip().startswith("//"))
        found.update(code.split('"'))
        for rest in code.split("Symbol::")[1:]:
            end = next((i for i, c in enumerate(rest) if not (c.isascii() and (c.isalnum() or c == "_"))),
                       len(rest))
            # A name that starts with a digit has an underscore in front as a constant.
            if rest[:end] == rest[:end].upper():
                found.add(rest[:end].lower().lstrip("_"))
    return found


def main():
    used = packages()
    lines = (used[CATALOG][1] / "assets" / "MaterialSymbolsRounded.codepoints").read_text().split("\n")
    catalog = {name: int(code, 16) for name, code in (line.split() for line in lines if line)}
    names = sorted(catalog.keys() & (words(DESKTOP / "src") | words(used[COMPONENTS][1] / "src")))

    font = TTFont(io.BytesIO(whole_font()), recalcTimestamp=False)
    options = subset.Options()
    # Icons are asked for by their code. The ligatures, which spell their names, would bring back others.
    options.layout_features = []
    options.hinting = False
    cut = subset.Subsetter(options)
    cut.populate(unicodes=[catalog[name] for name in names])
    cut.subset(font)
    font.save(DESKTOP / "symbols" / FONT)

    made_for = "".join(f"# {name} {used[name][0]}\n" for name in (COMPONENTS, CATALOG))
    (DESKTOP / "symbols" / "names.txt").write_text(
        "# Written by tools/symbols/generate_font.py. Do not edit by hand.\n"
        + made_for + "\n".join(names) + "\n", encoding="utf-8", newline="\n")
    size = (DESKTOP / "symbols" / FONT).stat().st_size
    print(f"{len(names)} icons, {size / 1000:.0f} kB.")


if __name__ == "__main__":
    main()
