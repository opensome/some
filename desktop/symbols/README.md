# The icons

`MaterialSymbolsRounded.ttf` has the [Material Symbols](https://github.com/google/material-design-icons) that the desktop app and its components draw, and `names.txt` lists them. It was cut out of Google's variable font, which has every icon and takes 15 MB in the program. Google's font is under the Apache License 2.0, in `LICENSE`.

`[patch.crates-io]` in `../Cargo.toml` puts this package in the place of `gpui-material-symbols-rounded`, which has the whole font.

After using a new icon, or updating `gpui-kit-material` or `gpui-material-symbols`, make the font anew from the repository root:

```sh
pip install fonttools
python tools/symbols/generate_font.py
```

`cargo test` fails when that was forgotten.
