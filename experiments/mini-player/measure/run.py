"""Starts one of the players with the test songs, measures it in each state, and keeps the results.

    python run.py <name> <program> [--play] [--rest N] [--hover N] [--paused N]

The program runs with a profile of its own, so nothing of the user's is touched.
"""

import argparse
import ctypes
import json
import os
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from ctypes import wintypes
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
MEASURE = ROOT / "target" / "measure.exe"
PROFILE = ROOT / "target" / "profile"
user32 = ctypes.windll.user32
user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))


def measure(pid: int, seconds: float, *how: str) -> dict:
    done = subprocess.run([MEASURE, str(pid), str(seconds), *how], capture_output=True, text=True)
    if done.returncode:
        raise SystemExit(f"measure: {done.stderr}")
    return json.loads(done.stdout)


def undisturbed(pid: int, seconds: float, *how: str) -> dict:
    """The same, again if the pointer was over the window meanwhile."""
    for _ in range(4):
        told = measure(pid, seconds, *how)
        if not told["pointer_over_percent"]:
            break
        time.sleep(8)
    return told


def window_of(pid: int) -> int:
    found = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def look(window, _):
        owner = wintypes.DWORD()
        user32.GetWindowThreadProcessId(window, ctypes.byref(owner))
        at = wintypes.RECT()
        user32.GetWindowRect(window, ctypes.byref(at))
        cloaked = wintypes.DWORD()
        ctypes.windll.dwmapi.DwmGetWindowAttribute(wintypes.HWND(window), 14, ctypes.byref(cloaked), 4)
        large = at.right - at.left > 60 and at.bottom - at.top > 60
        if owner.value == pid and user32.IsWindowVisible(window) and large and not cloaked.value:
            found.append(window)
        return True

    user32.EnumWindows(look, 0)
    return found[0] if found else 0


def picture(window: int, to: Path) -> None:
    """What the window shows on the screen, and nothing of what is around it."""
    from PIL import ImageGrab

    at = wintypes.RECT()
    ctypes.windll.dwmapi.DwmGetWindowAttribute(wintypes.HWND(window), 9, ctypes.byref(at), ctypes.sizeof(at))
    ImageGrab.grab((at.left, at.top, at.right, at.bottom), all_screens=True).save(to)


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("name")
    parser.add_argument("program")
    parser.add_argument("--play", action="store_true", help="give the app --play before the songs")
    parser.add_argument("--settle", type=float, default=20)
    parser.add_argument("--rest", type=float, default=60)
    parser.add_argument("--hover", type=float, default=0)
    parser.add_argument("--trimmed", type=float, default=0)
    parser.add_argument("--env", action="append", default=[])
    parser.add_argument("--used", action="store_true", help="open the large window first, and only then play")
    parser.add_argument("--save", action="store_true")
    given = parser.parse_args()

    for folder in ("AppData/Roaming", "AppData/Local", "Music", "Videos", "Downloads"):
        (PROFILE / folder).mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, USERPROFILE=str(PROFILE))
    env.update(pair.split("=", 1) for pair in given.env)
    songs = [str(ROOT / "songs" / f"{index}.m4a") for index in (1, 2, 3)]
    begun = time.perf_counter()
    given.program = str(Path(given.program).resolve())
    order = [given.program, *(["--play"] if given.play else []), *songs]
    process = subprocess.Popen(order[:1] if given.used else order, env=env)
    if given.used:
        time.sleep(12)
        subprocess.run(order, env=env)
    results = {"name": given.name, "exe_mb": round(Path(given.program).stat().st_size / 1048576, 3)}
    try:
        window = 0
        while not window and time.perf_counter() - begun < 20:
            window = window_of(process.pid)
            time.sleep(0.005)
        results["window_ms"] = round((time.perf_counter() - begun) * 1000)
        for _ in range(40):
            if measure(process.pid, 0.1, "mute")["plays"]:
                break
            time.sleep(0.05)
        time.sleep(given.settle)
        (ROOT / "results").mkdir(exist_ok=True)
        if given.rest:
            results["rest"] = undisturbed(process.pid, given.rest, "mute")
            picture(window, ROOT / "results" / f"{given.name}-rest.png")
        if given.hover:
            # The window is back in its corner afterwards, so its picture is taken meanwhile.
            with ThreadPoolExecutor(1) as beside:
                hovered = beside.submit(measure, process.pid, given.hover, "mute", "follow")
                time.sleep(1.5 + given.hover / 2)
                picture(window, ROOT / "results" / f"{given.name}-hover.png")
                results["hover"] = hovered.result()
        if given.trimmed:
            time.sleep(8)
            results["trimmed"] = undisturbed(process.pid, given.trimmed, "mute", "trim")
    finally:
        process.terminate()
        process.wait()
    print(json.dumps(results, indent=1))
    if given.save:
        (ROOT / "results" / f"{given.name}.json").write_text(json.dumps(results, indent=1))


if __name__ == "__main__":
    sys.exit(main())
