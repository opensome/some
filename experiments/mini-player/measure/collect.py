"""Puts what was measured together in results/all.csv and all.json: a row for each program, state and measure,
with the middle of its runs, the lowest, and the highest.

    python collect.py
"""

import csv
import json
import statistics
from pathlib import Path

RESULTS = Path(__file__).resolve().parent.parent / "results"
MPV = 117.6
"""How large libmpv-2.dll is in MB, which comes with the app"""
CORE = 3300
"""How many million cycles one core of the machine has in a second, as Windows counts them"""

runs: dict[tuple, list] = {}
for file in sorted(RESULTS.glob("*.[0-9].json")):
    told = json.loads(file.read_text())
    name = file.stem.rsplit(".", 1)[0]
    exe = told["exe_mb"] + (MPV if name.startswith("gpui") else 0)
    starts = {"disk_mb": exe}
    # The others were open for a while before the small window was.
    if not name.endswith("-used"):
        starts["window_ms"] = told["window_ms"]
    for measure, value in starts.items():
        runs.setdefault((name, "start", measure), []).append(value)
    for state in ("rest", "hover", "trimmed"):
        found = told.get(state, {})
        if found:
            found["core_percent"] = round(found["mcycles_per_s"] / CORE * 100, 3)
        for measure, value in found.items():
            if not isinstance(value, bool):
                runs.setdefault((name, state, measure), []).append(value)
            elif not value:
                print("didn't play:", file.stem, state)
names = ("program", "state", "measure", "middle", "lowest", "highest", "runs")
rows = [
    (*key, round(statistics.median(values), 3), min(values), max(values), len(values)) for key, values in runs.items()
]
with open(RESULTS / "all.csv", "w", newline="", encoding="utf-8") as to:
    csv.writer(to).writerows([names, *rows])
about = [
    {"label": "collect.py", "value": Path(__file__).read_text(encoding="utf-8"), "type": "code", "lang": "python"},
    {"label": "Input", "value": "results/*.json, as measure/all.py saves them"},
]
told = {"rows": [dict(zip(names, row)) for row in rows], "meta": about}
(RESULTS / "all.json").write_text(json.dumps(told, indent=1), encoding="utf-8")
print(len(rows), "rows")
