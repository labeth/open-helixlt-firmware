# SPDX-License-Identifier: GPL-3.0-or-later
"""The impulse responses of the scenario `load-items`: decaying noise, always the same.

usage: responses.py DIRECTORY

CabA and CabB pass the test tone of 110 Hz with nearly the same gain: with a seed taken at random a
model behind which the response stands can reach full scale, and the scenario would blame the unit.
"""
import array
import math
import random
import sys
import wave
from pathlib import Path

RATE = 48000
# name, samples, seed
RESPONSES = [("CabA", 2048, 1), ("CabB", 2048, 287), ("RoomA", 144000, 3), ("RoomB", 144000, 4)]


def noise(length: int, seed: int) -> array.array:
    """Noise that has faded to nothing at the end."""
    source = random.Random(seed)
    decay = length / 6
    return array.array(
        "h",
        (int(20000 * (1 - i / length) * math.exp(-i / decay) * source.uniform(-1, 1)) for i in range(length)),
    )


def main() -> None:
    directory = Path(sys.argv[1])
    for name, length, seed in RESPONSES:
        with wave.open(str(directory / f"{name}.wav"), "wb") as f:
            f.setnchannels(1)
            f.setsampwidth(2)
            f.setframerate(RATE)
            f.writeframes(noise(length, seed).tobytes())


if __name__ == "__main__":
    main()
