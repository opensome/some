"""Watches the app's resting window while one song ends and the next begins, and while it is woken up.

    python follow.py <program> <level> <song>... : pictures every two seconds as target/follow.png
"""

import os
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from PIL import Image

from run import MEASURE, PROFILE, ROOT, measure, picture, window_of

program, level, *songs = sys.argv[1:]
env = dict(os.environ, USERPROFILE=str(PROFILE), SOME_LEAN=level)
songs = [str(Path(song).resolve()) for song in songs]
process = subprocess.Popen([str(Path(program).resolve()), "--play", *songs], env=env)
shots = []
try:
    window = 0
    while not window:
        window = window_of(process.pid)
        time.sleep(0.01)
    begun = time.perf_counter()
    for step in range(10):
        how = ["mute", "follow"] if step == 8 else ["mute"]
        told = measure(process.pid, 1.0, *how)
        keys = ("plays", "private_ws", "gpu_dedicated", "threads", "modules")
        print(f"{time.perf_counter() - begun:5.1f} s", {key: told[key] for key in keys})
        to = ROOT / "target" / f"follow-{step}.png"
        picture(window, to)
        shots.append(Image.open(to).convert("RGB"))
        time.sleep(0.9)
finally:
    process.terminate()
width, height = shots[0].size
sheet = Image.new("RGB", (width * 5, height * 2))
for step, shot in enumerate(shots):
    sheet.paste(shot, (step % 5 * width, step // 5 * height))
sheet.save(ROOT / "target" / "follow.png")
