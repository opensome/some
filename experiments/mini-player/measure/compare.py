"""Puts pictures of results/ side by side, twice as large: python compare.py <name>... > target/compare.png"""

import sys
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
images = [Image.open(ROOT / "results" / f"{name}.png").convert("RGB") for name in sys.argv[1:]]
wide = Image.new("RGB", (sum(image.width + 10 for image in images), max(image.height for image in images)), "white")
x = 0
for image in images:
    wide.paste(image, (x, 0))
    x += image.width + 10
wide.resize((wide.width * 2, wide.height * 2), Image.LANCZOS).save(ROOT / "target" / "compare.png")
