"""Measures every variant the same way, twice, in turns, so that a busy moment doesn't hit only one of them.

    python all.py [name...]
"""

import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RUNS = 2
NOW = "target/now/some.exe"
LEAN = "target/lean/some.exe"
VARIANTS = {
    "gpui-now": [NOW, "--play"],
    "gpui-1-frames": [LEAN, "--play", "--env", "SOME_LEAN=1"],
    "gpui-2-gpu": [LEAN, "--play", "--env", "SOME_LEAN=2"],
    "gpui-3-mpv": [LEAN, "--play", "--env", "SOME_LEAN=3"],
    "gpui-4-heaps": [LEAN, "--play", "--env", "SOME_LEAN=4"],
    "gpui-6-windows": [LEAN, "--play", "--env", "SOME_LEAN=6"],
    "gpui-now-used": [NOW, "--play", "--used"],
    "gpui-6-windows-used": [LEAN, "--play", "--used", "--env", "SOME_LEAN=6"],
    "rust": ["target/rust/release/some-mini.exe"],
    "cpp": ["target/cpp/some-mini.exe"],
}

# Only these are looked at with the pointer over them and with their memory taken away, for which the window
# comes to the pointer for some seconds.
CLOSER = ("gpui-now", "gpui-6-windows", "rust", "cpp")


def run(name: str, order: list[str], *times: str) -> str:
    order = [sys.executable, ROOT / "measure" / "run.py", name, *order, *times]
    done = subprocess.run(order, cwd=ROOT, capture_output=True, text=True)
    return "done" if not done.returncode else done.stderr[-600:]


# The graphics driver compiles what a program draws with when it is started for the first time, which leaves
# 18 MB behind in it.
for name in CLOSER:
    print("first start of", name, run("first", VARIANTS[name], "--settle", "4", "--rest", "0"), flush=True)
for turn in range(1, RUNS + 1):
    for name, order in VARIANTS.items():
        if sys.argv[1:] and name not in sys.argv[1:]:
            continue
        times = ["--settle", "14", "--rest", "20", "--save"]
        if name in CLOSER:
            times += ["--hover", "6", "--trimmed", "10"]
        print(name, turn, run(f"{name}.{turn}", order, *times), flush=True)
