"""Plays a song with nothing but libmpv, and says what each option saves.

    python mpv_options.py [option=value ...]
"""

import ctypes
import json
import os
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def play(options: dict[str, str]) -> None:
    mpv = ctypes.CDLL(str(ROOT / "target" / "now" / "libmpv-2.dll"), winmode=0)
    mpv.mpv_create.restype = ctypes.c_void_p
    mpv.mpv_get_property_string.restype = ctypes.c_char_p
    mpv.mpv_error_string.restype = ctypes.c_char_p
    handle = ctypes.c_void_p(mpv.mpv_create())
    base = {
        "idle": "yes", "ytdl": "no", "osd-level": "0", "load-scripts": "no", "keep-open": "yes",
        "cache": "yes", "cache-secs": "60", "demuxer-max-bytes": "96MiB", "demuxer-max-back-bytes": "32MiB",
        "vid": "no", "audio-display": "no", "sid": "no", "volume": "0",
    }
    for name, value in (base | options).items():
        error = mpv.mpv_set_option_string(handle, name.encode(), value.encode())
        if error < 0:
            print("  not taken:", name, value, mpv.mpv_error_string(error), file=sys.stderr)
    mpv.mpv_initialize(handle)
    song = str(ROOT / "songs" / "1.m4a").encode()
    mpv.mpv_command(handle, (ctypes.c_char_p * 3)(b"loadfile", song, None))
    if "--list" in sys.argv:
        time.sleep(1)
        print(mpv.mpv_get_property_string(handle, b"options").decode())
        print(mpv.mpv_get_property_string(handle, b"mpv-version").decode())
    print("ready", flush=True)
    time.sleep(60)


def main() -> None:
    options = dict(pair.split("=", 1) for pair in sys.argv[1:] if "=" in pair)
    if "--play" in sys.argv:
        play(options)
        return
    order = [sys.executable, __file__, "--play", *sys.argv[1:]]
    process = subprocess.Popen(order, stdout=subprocess.PIPE, text=True)
    process.stdout.readline()
    time.sleep(5)
    # The virtual environment's python only starts another one.
    measured = subprocess.run([ROOT / "target" / "measure.exe", str(process.pid), "5", "mute"], capture_output=True, text=True)
    told = json.loads(measured.stdout)
    kept = ("commit", "private_ws", "mcycles_per_s", "switches_per_s", "threads")
    print(" ".join(sys.argv[1:]) or "as now", {key: told[key] for key in kept})
    process.kill()


main()
