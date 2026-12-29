"""Makes the songs to measure with: made-up music as AAC at 128 kbit/s, as YouTube has it, with covers, and noise."""

import subprocess
import sys
import wave
from pathlib import Path

import numpy as np
from PIL import Image

RATE = 44100
SECONDS = 240
OUT = Path(__file__).parent.parent / "songs"


def music(seed: int) -> np.ndarray:
    """Chords, a bass, and a beat, so that the decoder has as much to do as with a real song."""
    dice = np.random.default_rng(seed)
    time = np.arange(RATE * SECONDS) / RATE
    sound = np.zeros((len(time), 2))
    beat = 60 / (96 + 8 * seed)
    roots = dice.choice([0, 3, 5, 7, 8, 10], size=8)
    for bar in range(int(SECONDS / (4 * beat))):
        start = int(bar * 4 * beat * RATE)
        end = min(len(time), start + int(4 * beat * RATE))
        t = time[start:end] - time[start]
        root = 110 * 2 ** (roots[bar % 8] / 12)
        for step, side in ((0, 0.3), (4, 0.7), (7, 0.4), (12, 0.6)):
            tone = sum(np.sin(2 * np.pi * root * 2 ** (step / 12) * k * t) / k**1.5 for k in range(1, 9))
            tone *= 0.05 * np.exp(-t * 0.6)
            sound[start:end, 0] += tone * (1 - side)
            sound[start:end, 1] += tone * side
        sound[start:end] += (0.12 * np.sin(np.pi * root * t))[:, None]
    for hit in range(int(SECONDS / beat * 2)):
        start = int(hit * beat / 2 * RATE)
        end = min(len(time), start + RATE // 8)
        t = time[start:end] - time[start]
        noise = dice.normal(size=(end - start, 2)) * np.exp(-t * 60)[:, None] * 0.08
        sound[start:end] += noise
    return sound / np.abs(sound).max() * 0.7


def cover(seed: int) -> Image.Image:
    """Bent lines in the dark, with much detail, which is the hard case for text and buttons over it."""
    side = 640
    y, x = np.mgrid[0:side, 0:side] / side
    dice = np.random.default_rng(seed + 10)
    bend = sum(
        dice.uniform(0.02, 0.06) * np.sin(2 * np.pi * (dice.uniform(1, 4) * x + dice.uniform(1, 4) * y) + dice.uniform(0, 6))
        for _ in range(6)
    )
    lines = 0.5 + 0.5 * np.sin(2 * np.pi * 38 * (x * 0.5 + y + bend))
    tint = np.array([[0.62, 0.50, 0.78], [0.45, 0.70, 0.66], [0.86, 0.55, 0.42]][seed % 3])
    picture = (0.06 + 0.62 * lines[..., None] ** 2) * tint
    ball = np.hypot(x - 0.55, y - 0.62) < 0.16
    picture[ball] = (0.16 + 0.5 * np.clip(0.75 - y[ball] - (x[ball] - 0.55), 0, 1))[:, None] * tint
    return Image.fromarray((np.clip(picture, 0, 1) * 255).astype(np.uint8))


def main() -> None:
    OUT.mkdir(exist_ok=True)
    for index in range(3):
        name = OUT / f"{index + 1}"
        cover(index).save(f"{name}.jpg", quality=90)
        with wave.open(f"{name}.wav", "wb") as file:
            file.setnchannels(2)
            file.setsampwidth(2)
            file.setframerate(RATE)
            file.writeframes((music(index) * 32767).astype("<i2").tobytes())
        subprocess.run(
            ["ffmpeg", "-y", "-loglevel", "error", "-i", f"{name}.wav", "-i", f"{name}.jpg"]
            + ["-map", "0:a", "-map", "1:v", "-c:a", "aac", "-b:a", "128k", "-c:v", "copy"]
            + ["-disposition:v", "attached_pic", "-movflags", "+faststart"]
            + ["-metadata", f"title=Example song {index + 1}", "-metadata", "artist=Example artist"]
            + ["-metadata", "album=Example album", f"{name}.m4a"],
            check=True,
        )
        Path(f"{name}.wav").unlink()
    # For switch.py: each moment of noise is like no other, so it can be told where in the song a sound is from.
    subprocess.run(
        ["ffmpeg", "-y", "-loglevel", "error", "-f", "lavfi"]
        + ["-i", f"anoisesrc=color=pink:seed=7:amplitude=0.5:duration=480:sample_rate={RATE}"]
        + ["-i", f"{OUT / '1.jpg'}", "-map", "0:a", "-map", "1:v", "-ac", "2", "-c:a", "aac", "-b:a", "128k"]
        + ["-c:v", "copy", "-disposition:v", "attached_pic", "-metadata", "title=Example song"]
        + ["-metadata", "artist=Example artist", f"{OUT / 'noise.m4a'}"],
        check=True,
    )


if __name__ == "__main__":
    sys.exit(main())
