"""Says what the large private blocks of a program that this starts look like: how much is zero, and texts in it.

    python peek.py <seconds> <program> [--used] [arguments...]
"""

import collections
import ctypes as c
import os
import re
import subprocess
import sys
import time
from ctypes import wintypes as w
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
kernel = c.WinDLL("kernel32")


class About(c.Structure):
    _fields_ = [("base", c.c_uint64), ("allocation", c.c_uint64), ("first", w.DWORD), ("part", w.DWORD),
                ("size", c.c_uint64), ("state", w.DWORD), ("protect", w.DWORD), ("type", w.DWORD), ("pad", w.DWORD)]


kernel.VirtualQueryEx.argtypes = [w.HANDLE, c.c_uint64, c.POINTER(About), c.c_size_t]
kernel.ReadProcessMemory.argtypes = [w.HANDLE, c.c_uint64, c.c_void_p, c.c_size_t, c.POINTER(c.c_size_t)]
kernel.OpenProcess.restype = w.HANDLE

env = dict(os.environ, USERPROFILE=str(ROOT / "target" / "profile"))
songs = [str(ROOT / "songs" / f"{index}.m4a") for index in (1, 2, 3)]
order = [str(Path(sys.argv[2]).resolve()), *(it for it in sys.argv[3:] if it != "--used"), *songs]
used = "--used" in sys.argv
process = subprocess.Popen(order[:1] if used else order, env=env)
if used:
    time.sleep(12)
    subprocess.run(order, env=env)
try:
    for _ in range(12):
        time.sleep(0.1)
        subprocess.run([ROOT / "target" / "measure.exe", str(process.pid), "0.1", "mute"], capture_output=True)
    time.sleep(float(sys.argv[1]))
    handle = kernel.OpenProcess(0x410, False, process.pid)
    blocks = collections.defaultdict(bytes)
    at, about = 0, About()
    while kernel.VirtualQueryEx(handle, at, c.byref(about), c.sizeof(about)):
        if about.state == 0x1000 and about.type == 0x20000 and about.protect == 4:
            data, read = c.create_string_buffer(about.size), c.c_size_t()
            kernel.ReadProcessMemory(handle, about.base, data, about.size, c.byref(read))
            blocks[about.allocation] += data.raw[: read.value]
        at = about.base + about.size
    for start, data in sorted(blocks.items(), key=lambda it: -len(it[1]))[:12]:
        zero = sum(data[i : i + 4096].count(0) == len(data[i : i + 4096]) for i in range(0, len(data), 4096)) * 4096
        texts = [it.decode() for it in re.findall(rb"[\x20-\x7e]{10,}", data)]
        wide = [it.decode("utf-16-le") for it in re.findall(rb"(?:[\x20-\x7e]\0){10,}", data)]
        size = sum(map(len, texts)), sum(map(len, wide)) * 2
        print(f"{start:x} {len(data) / 2**20:.2f} MB, empty pages {zero / 2**20:.2f}, texts {size[0] >> 10} KB, UTF-16 {size[1] >> 10} KB")
        for it in sorted(texts, key=len, reverse=True)[:4] + texts[:: max(1, len(texts) // 8)][:8] + wide[:: max(1, len(wide) // 5)][:5]:
            print("     ", it[:130])
finally:
    process.terminate()
