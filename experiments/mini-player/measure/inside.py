"""Starts a player with the songs in a profile of its own, and says what its memory is made of.

    python inside.py <seconds> <program> [arguments...]
"""

import os
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
env = dict(os.environ, USERPROFILE=str(ROOT / "target" / "profile"))
songs = [str(ROOT / "songs" / f"{index}.m4a") for index in (1, 2, 3)]
process = subprocess.Popen([str(Path(sys.argv[2]).resolve()), *sys.argv[3:], *songs], env=env)
try:
    for _ in range(12):
        time.sleep(0.1)
        subprocess.run([ROOT / "target" / "measure.exe", str(process.pid), "0.1", "mute"], capture_output=True)
    time.sleep(float(sys.argv[1]))
    subprocess.run([ROOT / "target" / "regions.exe", str(process.pid)])
    sys.stdout.flush()
    subprocess.run([ROOT / "target" / "measure.exe", str(process.pid), "8", "mute", "threads"])
finally:
    process.terminate()
