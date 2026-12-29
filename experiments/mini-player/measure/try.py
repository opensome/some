"""Uses a widget as a person would, by the messages Windows would send it, and saves a picture of each step
to target/try/<name>.png. The pointer and the keyboard stay with whoever is at the computer.

    python try.py <name> <program>
"""

import ctypes
import subprocess
import sys
import time
from ctypes import wintypes
from pathlib import Path

from PIL import Image, ImageDraw, ImageGrab

ROOT = Path(__file__).resolve().parent.parent
user = ctypes.WinDLL("user32")
user.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
user.PostMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
user.SendMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
KEYDOWN, DOWN, UP, NCHITTEST, SIZING = 0x100, 0x201, 0x202, 0x84, 0x214
SPACE, LEFT, RIGHT = 0x20, 0x25, 0x27


def window_of(pid: int) -> int:
    found = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def look(window, _):
        owner = wintypes.DWORD()
        user.GetWindowThreadProcessId(window, ctypes.byref(owner))
        if owner.value == pid and user.IsWindowVisible(window):
            found.append(window)
        return True

    user.EnumWindows(look, 0)
    return found[0] if found else 0


class Widget:
    def __init__(self, program: str, songs: list[str]):
        self.process = subprocess.Popen([program, *(str(ROOT / "songs" / song) for song in songs)])
        self.steps = []
        while not (window := window_of(self.process.pid)):
            time.sleep(0.02)
        self.window = window
        for _ in range(6):
            subprocess.run([ROOT / "target" / "measure.exe", str(self.process.pid), "0.05", "mute"], capture_output=True)
            time.sleep(0.1)
        time.sleep(0.6)

    def rect(self):
        at = wintypes.RECT()
        user.GetWindowRect(self.window, ctypes.byref(at))
        return at.left, at.top, at.right, at.bottom

    def scale(self):
        return user.GetDpiForWindow(self.window) / 96

    def key(self, key: int):
        user.PostMessageW(self.window, KEYDOWN, key, 0)
        time.sleep(0.5)

    def click(self, x: float, y: float):
        """In dp, from the left or the right and from the top"""
        left, top, right, bottom = self.rect()
        x = x * self.scale() if x >= 0 else right - left + x * self.scale()
        place = int(y * self.scale()) << 16 | int(x)
        user.PostMessageW(self.window, DOWN, 1, place)
        time.sleep(0.05)
        user.PostMessageW(self.window, UP, 0, place)
        time.sleep(0.6)

    def resize(self, side: float):
        length = int(side * self.scale())
        left, top, right, bottom = self.rect()
        asked = wintypes.RECT(right - length, top, right, bottom)
        user.SetWindowPos(self.window, 0, right - length, bottom - length, length, length, 0x14)
        time.sleep(0.4)

    def hit(self, x: float, y: float) -> int:
        left, top, right, bottom = self.rect()
        place = (int(top + y * self.scale()) & 0xFFFF) << 16 | (int(left + x * self.scale()) & 0xFFFF)
        return user.SendMessageW(self.window, NCHITTEST, 0, place)

    def picture(self, name: str):
        self.steps.append((name, ImageGrab.grab(self.rect(), all_screens=True).convert("RGB")))

    def lives(self) -> bool:
        return self.process.poll() is None

    def end(self):
        if self.lives():
            self.process.terminate()


def main(name: str, program: str) -> None:
    program = str(Path(program).resolve())
    steps = []

    widget = Widget(program, ["1.m4a", "2.m4a", "3.m4a"])
    middle = 164 / 2
    row = 8 + 32 + (164 - 16 - 32 - 48 - 36) / 2 + 24
    print("hits: caption", widget.hit(82, 45), "corner", widget.hit(2, 2), "close", widget.hit(140, 24), "play", widget.hit(middle, row))
    widget.key(SPACE)
    widget.picture("paused")
    widget.key(SPACE)
    widget.picture("plays")
    widget.click(middle + 44, row)
    widget.picture("next")
    widget.click(middle + 44, row)
    widget.picture("last")
    widget.click(middle - 44, row)
    widget.picture("previous")
    for _ in range(9):
        widget.key(RIGHT)
    widget.picture("90 s on")
    widget.click(middle - 44, row)
    widget.picture("from start")
    widget.click(middle, row)
    widget.picture("pause click")
    widget.resize(320)
    widget.picture("320 dp")
    left, top, right, bottom = widget.rect()
    user.SetWindowPos(widget.window, 0, left, top, 0, 0, 0x15)
    widget.resize(100)
    print("least", widget.rect()[2] - widget.rect()[0], widget.rect()[3] - widget.rect()[1])
    widget.picture("least")
    widget.click(-24, 24)
    time.sleep(0.5)
    print("closed:", not widget.lives(), "code", widget.process.poll())
    widget.end()
    steps += widget.steps

    widget = Widget(program, ["long.m4a", "letters.m4a", "bare.m4a", "example.mp3"])
    for name_of in ("long", "letters", "bare", "mp3"):
        widget.key(ord("X"))
        widget.key(SPACE)
        widget.key(SPACE)
        widget.picture(name_of)
        if name_of != "mp3":
            widget.click(middle + 44, row)
    time.sleep(8.5)
    widget.picture("after the end")
    widget.key(SPACE)
    time.sleep(1.5)
    widget.picture("once more")
    widget.end()
    steps += widget.steps

    widget = Widget(program, ["example.mp3", "2.m4a"])
    time.sleep(9)
    widget.key(SPACE)
    widget.key(SPACE)
    widget.picture("went on")
    widget.end()
    steps += widget.steps

    folder = ROOT / "target" / "try"
    folder.mkdir(exist_ok=True)
    columns, cell = 6, 270
    sheet = Image.new("RGB", (columns * cell, ((len(steps) - 1) // columns + 1) * cell), "white")
    draw = ImageDraw.Draw(sheet)
    for index, (label, picture) in enumerate(steps):
        x, y = index % columns * cell, index // columns * cell
        if picture.width > cell - 10:
            picture = picture.resize((240, 240), Image.LANCZOS)
        sheet.paste(picture, (x, y + 16))
        draw.text((x + 4, y + 2), label, "black")
    sheet.save(folder / f"{name}.png")


main(*sys.argv[1:])
