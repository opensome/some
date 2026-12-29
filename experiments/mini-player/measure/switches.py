"""Prints what switch.py kept, as medians with the least and the most."""

import json
import sys
from pathlib import Path

import numpy as np

RESULTS = Path(__file__).resolve().parent.parent / "results"


def told(values: list) -> str:
    known = [value for value in values if value is not None]
    if not known:
        return "-"
    return f"{np.median(known):7.1f}  ({min(known):.1f} to {max(known):.1f}, {len(known)} of {len(values)})"


for name in sys.argv[1:] or ["now", "lean", "widget-waits", "widget-now"]:
    runs = json.loads((RESULTS / f"switch-{name}.json").read_text())
    print(name)
    rows = {
        "small window is there": [run["small"]["there"] for run in runs],
        "sound: silence, or twice if negative": [run["sound"].get("silent_ms") for run in runs],
        "sound: jump": [run["sound"].get("jump_ms") for run in runs],
        "the app has ended": [run.get("old_ends") for run in runs],
        "back: large window is there": [run["back"]["large"]["first"] for run in runs],
        "back: and stays as it is": [run["back"]["large"]["stays"] for run in runs],
        "back: sound goes on": [run["back"]["sound"].get("new") for run in runs],
    }
    for what, values in rows.items():
        print(f"  {what:38}{told(values)}")
