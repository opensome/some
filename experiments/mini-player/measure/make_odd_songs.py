"""Makes short songs that are hard to show or to play: a long title, letters the fonts don't have, no cover
and no tags, a wide cover, another sample rate, and MP3."""

import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SONGS = ROOT / "songs"


def make(name: str, title: str | None, artist: str | None, rate: int, size: str | None, length=8) -> None:
    tone = f"sine=frequency=330:sample_rate={rate}:duration={length}"
    command = ["ffmpeg", "-y", "-loglevel", "error", "-f", "lavfi", "-i", tone]
    if size:
        cover = SONGS / f"{name}.jpg"
        test = ["-f", "lavfi", "-i", f"testsrc2=size={size}", "-frames:v", "1", str(cover)]
        subprocess.run([*command[:4], *test], check=True)
        command += ["-i", str(cover), "-map", "0", "-map", "1", "-c:v", "copy"]
        command += ["-disposition:v", "attached_pic", "-metadata:s:v", "comment=Cover (front)"]
    command += ["-ac", "2", "-b:a", "128k"]
    for key, value in (("title", title), ("artist", artist)):
        if value:
            command += ["-metadata", f"{key}={value}"]
    subprocess.run([*command, str(SONGS / name)], check=True)


make("long.m4a", "An example of a title that is much longer than the window is wide", "An artist whose name is long as well", 48000, "640x640")
make("letters.m4a", "\u4f8b\u306e\u66f2 \u011e\u0130\u015e \u041f\u0440\u0438\u043c\u0435\u0440", "\u0645\u062b\u0627\u0644 \u2603", 44100, "1280x720")
make("bare.m4a", None, None, 22050, None)
make("example.mp3", "Example MP3", "Example artist", 44100, "500x500")
