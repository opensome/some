"""Has the large window give way to the small one and come back, a few times, and says how long that took on the
screen and what was heard meanwhile.

    python switch.py <name> <times> <program> [--env K=V]... [--widget] [--settle N]

The key I shrinks the app, and Escape brings it back. With --widget the small window is a program of its own, and
the app starts anew each time. The programs have to be quiet, but not muted: see volume.cpp.
"""

import argparse
import ctypes
import json
import os
import subprocess
import sys
import threading
import time
from ctypes import wintypes
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).parent))
from run import PROFILE, ROOT, user32

SWITCH = ROOT / "target" / "switch.exe"
KEPT = ROOT / "target" / "switch"
# Noise, as each moment of it is like no other
SONG = ROOT / "songs" / "noise.m4a"
RATE = 48000
SHRINK, GROW = 0x49, 0x1B
# How long is watched, in seconds
FORTH, BACK = 3, 5


def windows() -> dict[int, tuple[int, tuple[int, int, int, int]]]:
    """All windows that can be seen: whose they are, and where."""
    found = {}

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def look(window, _):
        owner, at, cloaked = wintypes.DWORD(), wintypes.RECT(), wintypes.DWORD()
        user32.GetWindowThreadProcessId(window, ctypes.byref(owner))
        ctypes.windll.dwmapi.DwmGetWindowAttribute(wintypes.HWND(window), 14, ctypes.byref(cloaked), 4)
        ctypes.windll.dwmapi.DwmGetWindowAttribute(wintypes.HWND(window), 9, ctypes.byref(at), ctypes.sizeof(at))
        if user32.IsWindowVisible(window) and not cloaked.value and at.right - at.left > 60:
            found[window] = owner.value, (at.left, at.top, at.right, at.bottom)
        return True

    user32.EnumWindows(look, 0)
    return found


def path_of(pid: int) -> str:
    kernel = ctypes.WinDLL("kernel32")
    kernel.OpenProcess.restype = wintypes.HANDLE
    handle = kernel.OpenProcess(0x1000, False, pid)
    name, size = ctypes.create_unicode_buffer(1024), wintypes.DWORD(1024)
    kernel.QueryFullProcessImageNameW(wintypes.HANDLE(handle), 0, name, ctypes.byref(size))
    kernel.CloseHandle(wintypes.HANDLE(handle))
    return name.value


def ours() -> dict[int, tuple[int, tuple[int, int, int, int]]]:
    """Those of the programs that are tested, and of no other"""
    return {window: it for window, it in windows().items() if "mini-player\\target" in path_of(it[0])}


def held() -> list[int]:
    """The keys that are down, such as those of someone who uses the computer meanwhile"""
    return [key for key in range(8, 255) if user32.GetAsyncKeyState(key) & 0x8000]


def comes(small: bool, seconds: float) -> bool:
    """Whether the one that is waited for is there by then."""
    until = time.perf_counter() + seconds
    while time.perf_counter() < until:
        if [(at[2] - at[0] < 500) for _, at in ours().values()] == [small]:
            return True
        time.sleep(0.02)
    return False


def wait_for(small: bool, seconds: float = 25) -> tuple[int, int, tuple[int, int, int, int]]:
    until = time.perf_counter() + seconds
    while time.perf_counter() < until:
        found = ours()
        if len(found) == 1:
            [(window, (pid, at))] = found.items()
            if (at[2] - at[0] < 500) == small:
                return window, pid, at
        time.sleep(0.02)
    raise SystemExit(f"no {'small' if small else 'large'} window came, there is {ours()}")


def close() -> None:
    for pid in {pid for pid, _ in ours().values()}:
        subprocess.run(["taskkill", "/PID", str(pid), "/F"], capture_output=True)
    # One that is still ending would take over from the next one.
    time.sleep(1.5)


def inside(at: tuple[int, int, int, int]) -> str:
    """The middle of a window, away from its corners"""
    width, height = at[2] - at[0], at[3] - at[1]
    return f"{at[0] + width // 8},{at[1] + height // 8},{width * 3 // 4},{height * 3 // 4}"


def is_over(at: tuple[int, int, int, int]) -> bool:
    point = wintypes.POINT()
    user32.GetCursorPos(ctypes.byref(point))
    return at[0] <= point.x < at[2] and at[1] <= point.y < at[3]


def seen(out: Path, part: int) -> dict:
    """When a part of the screen first changed after the key, when it was nearly what it is in the end, and since
    when it stays that."""
    lines = [line.split() for line in out.with_suffix(".frames").read_text().splitlines()]
    times = np.array([float(at) for at, _ in lines])
    points = np.array([list(bytes.fromhex(it)) for _, it in lines], float).reshape(len(lines), -1, 256)[:, part]
    before = points[times <= 0][-1] if (times <= 0).any() else points[0]
    after = points[-1]
    whole = np.abs(after - before).mean()
    first = next((at for at, it in zip(times, points) if at > 0 and np.abs(it - before).mean() > 2), None)
    near = [np.abs(it - after).mean() < max(2, whole / 10) for it in points]
    there = next((at for at, it in zip(times, near) if at > 0 and it), None)
    stays = None
    for at, it in zip(times[::-1], near[::-1]):
        if not it or at <= 0:
            break
        stays = float(at)
    return {"first": first, "there": there, "stays": stays, "changed_by": round(float(whole), 1)}


_song = None


def song() -> np.ndarray:
    global _song
    if _song is None:
        order = ["ffmpeg", "-v", "error", "-i", str(SONG), "-map", "0:a", "-ac", "1", "-ar", str(RATE), "-f", "f32le", "-"]
        _song = np.frombuffer(subprocess.run(order, capture_output=True, check=True).stdout, np.float32)
    return _song


def place(piece: np.ndarray) -> tuple[int, float]:
    """Where in the song a piece is from, and how alike they are, up to 1."""
    whole = song()
    size = 1 << int(np.ceil(np.log2(len(whole) + len(piece))))
    match = np.fft.irfft(np.fft.rfft(whole, size) * np.conj(np.fft.rfft(piece, size)), size)[: len(whole) - len(piece)]
    sums = np.concatenate([[0], np.cumsum(whole.astype(float) ** 2)])
    energy = sums[len(piece) :][: len(match)] - sums[: len(match)]
    match = match / np.sqrt(energy * (piece.astype(float) ** 2).sum() + 1e-20)
    at = int(match.argmax())
    return at, float(match[at])


def heard(out: Path) -> dict:
    """How the sound went over: how long nothing was heard or both were, and how far the song jumped."""
    first, rest = out.with_suffix(".sound").read_bytes().split(b"\n", 1)
    first, sound = float(first), np.frombuffer(rest, np.float32).reshape(-1, 2).mean(1)
    if not len(sound) or np.abs(sound).max() == 0:
        return {"nothing": True}
    index = lambda ms: int((ms - first) * RATE / 1000)
    wide = RATE // 5
    old, alike = place(sound[index(-600) :][:wide])
    begin = len(sound) - 2 * wide
    new, alike_after = place(sound[begin:][:wide])
    # By how much the sound in the song is ahead of that in the recording
    before, after = old - index(-600), new - begin
    step = RATE // 500
    gains = []
    for at in range(index(-500), begin, step):
        pieces = [song()[max(0, at + shift) :][:step] for shift in (before, after)]
        piece = sound[at:][:step]
        if min(map(len, (*pieces, piece))) < step:
            break
        if abs(after - before) < 4:
            gain = float(piece @ pieces[0] / (pieces[0] @ pieces[0] + 1e-12))
            gains.append((gain, gain))
        else:
            found = np.linalg.lstsq(np.stack(pieces, 1).astype(float), piece.astype(float), rcond=None)[0]
            gains.append((float(found[0]), float(found[1])))
    gains = np.array(gains)
    times = -500 + np.arange(len(gains)) * 2.0
    level = np.median(gains[times < -100, 0])
    smooth = np.stack([np.convolve(gains[:, i] / level, np.ones(3) / 3, "same") for i in (0, 1)], 1)
    result = {"jump_ms": round((after - before) * 1000 / RATE, 2), "alike": [round(alike, 3), round(alike_after, 3)]}
    if abs(after - before) < 4:
        result["silent_ms"] = float((smooth[2:-2, 0] < 0.3).sum() * 2)
        result["loudest"] = round(float(smooth[:, 0].max()), 2)
        return result
    first_on, second_on = smooth[:, 0] > 0.5, smooth[:, 1] > 0.5
    ended = float(times[first_on][-1]) + 2 if first_on.any() else None
    began = float(times[second_on][0]) if second_on.any() else None
    result.update(old_ends=ended, new_begins=began, silent_ms=began - ended if began is not None and ended is not None else None)
    return result


def read(path: Path) -> tuple[float, np.ndarray]:
    first, rest = path.read_bytes().split(b"\n", 1)
    return float(first), np.frombuffer(rest, np.float32).reshape(-1, 2).mean(1)


def passed(out: Path) -> dict:
    """The same from one program to another: when the old one fell silent, when the new one was heard first, and
    how far the song jumped. What is negative was heard twice."""
    wide = RATE // 5
    result, ahead = {}, []
    for name, kind in (("old", ".sound"), ("new", ".next")):
        first, sound = read(out.with_suffix(kind))
        loud = np.flatnonzero(np.abs(sound) > 2e-5)
        if not len(loud):
            result[name] = None
            continue
        edge = int(loud[-1]) if name == "old" else int(loud[0])
        result[name] = round(first + edge * 1000 / RATE, 1)
        start = max(0, edge - 2 * wide) if name == "old" else edge + wide
        at, alike = place(sound[start:][:wide])
        result[f"{name}_alike"] = round(alike, 3)
        ahead.append(at / RATE * 1000 - (first + start * 1000 / RATE))
    if result["old"] is not None and result["new"] is not None:
        result["silent_ms"] = round(result["new"] - result["old"], 1)
        result["jump_ms"] = round(ahead[1] - ahead[0], 2)
    return result


def watch(out: Path, window: int, key: int, seconds: float, parts: list, *then: str) -> dict:
    order = [str(SWITCH), str(window), str(key), str(seconds), str(out), *(inside(part) for part in parts)]
    done = subprocess.run([*order, "listen", str(os.getpid()), *then], capture_output=True, text=True)
    if done.returncode:
        raise SystemExit(done.stderr)
    return json.loads(done.stdout)


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("name")
    parser.add_argument("times", type=int)
    parser.add_argument("program")
    parser.add_argument("--env", action="append", default=[])
    parser.add_argument("--widget", action="store_true")
    parser.add_argument("--settle", type=float, default=5)
    given = parser.parse_args()
    env = dict(os.environ, USERPROFILE=str(PROFILE), **dict(pair.split("=", 1) for pair in given.env))
    program = str(Path(given.program).resolve())
    if ours():
        raise SystemExit("one of them is still open")
    KEPT.mkdir(exist_ok=True)
    ended = []

    def start() -> None:
        app = subprocess.Popen([program, str(SONG)], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        ended.clear()
        # Both clocks are Windows' own.
        threading.Thread(target=lambda: (app.wait(), ended.append(time.perf_counter())), daemon=True).start()

    results, small = [], None
    start()
    try:
        # The first time only tells where the small window is, and is not counted.
        turn, missed = 0, 0
        while turn <= given.times:
            if given.widget and turn + missed:
                close()
                start()
            _, _, large = wait_for(small=False)
            time.sleep(given.settle)
            window, _, large = wait_for(small=False)
            out = KEPT / f"{given.name}-{turn}-forth"
            front = {"in_front": user32.GetForegroundWindow() == window, "held": held()}
            waits = any("WAITS" in it for it in given.env)
            then = ("then", "+some-mini.exe" if waits else "some-mini.exe") if given.widget else ()
            told = watch(out, window, SHRINK, FORTH, [small or large, large], *then)
            if not comes(small=True, seconds=1):
                missed += 1
                print("missed", front, ours(), flush=True, file=sys.stderr)
                if missed > 5:
                    raise SystemExit("too many were missed")
                continue
            window, _, at = wait_for(small=True)
            result = {**front, "over": is_over(at), "small": seen(out, 0), "large": seen(out, 1), "sound": passed(out) if then else heard(out), **told}
            if given.widget:
                result["old_ends"] = round((ended[0] - told["key_s"]) * 1000, 1) if ended else None
            time.sleep(1.5)
            window, _, at = wait_for(small=True)
            out = KEPT / f"{given.name}-{turn}-back"
            then = ("then", "some.exe") if given.widget else ()
            told = watch(out, window, GROW, BACK, [at, large], *then)
            result["back"] = {"small": seen(out, 0), "large": seen(out, 1), "sound": passed(out) if then else heard(out), **told}
            small = at
            if turn:
                results.append(result)
            print(turn, json.dumps(result), flush=True)
            turn += 1
    finally:
        close()
    (ROOT / "results" / f"switch-{given.name}.json").write_text(json.dumps(results, indent=1))


if __name__ == "__main__":
    main()
