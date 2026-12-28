# ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
# SPDX-License-Identifier: GPL-3.0-or-later
"""The converter port of DSP 2 starts again and again while DSP 1 plays; each time the tone has to come on the outputs
4 to 7, and nothing elsewhere.

restarts.py script RESETS        the script for dsp-render: so many resets of DSP 2
restarts.py tone SECONDS OUT.wav its input, a tone at -24 dB
restarts.py check SOUNDS OUT.wav the file has so many sounds, all in their place: RESETS + 1, or 65 with an engine built
                                 with DSP_PAD_START_CYCLES=147, whose port goes off and on at 64 places of a frame
"""

import math
import sys
import wave
from pathlib import Path

FIRST_MS, EACH_MS = 100, 500
RATE = 48000
CHANNELS = 8
# the input is at -24 dB; a word that is not whole can be near full scale
LEAST, LOUDEST = 0.001, 0.1
# frames; the pin gets the port during a block of zeros
SILENCE = 16


# TRLC-LINKS: REQ-FW-434
def tone(seconds: int, path: str) -> None:
    """440 Hz at 1/16 of full scale, 16 bits."""
    with wave.open(path, "wb") as out:
        out.setparams((1, 2, RATE, 0, "NONE", ""))
        turn = [round(2047 * math.sin(2 * math.pi * 440 * k / RATE)) for k in range(RATE)]
        out.writeframes(b"".join(v.to_bytes(2, "little", signed=True) for v in turn) * seconds)


# TRLC-LINKS: REQ-FW-434
def second(at: int) -> list[str]:
    """The graph of DSP 2, sent at `at` ms."""
    nodes = [f"{at} 2 node {n} gain2 0 0 in=linkin0,linkin0 out=out{2 * n + 2},out{2 * n + 3}" for n in (1, 2)]
    return [f"{at} 2 graph_begin", *nodes, f"{at} 2 graph_end"]


# TRLC-LINKS: REQ-FW-434
def script(resets: int) -> str:
    """The graphs of both DSPs, and DSP 2 from each reset to its tone."""
    lines = ["0 1 graph_begin", "0 1 node 1 gain 0 0 in=in7 out=linkout0", "0 1 graph_end", *second(0)]
    for k in range(resets):
        at = FIRST_MS + k * EACH_MS
        # HELLO: DSP 2, no pins of unknown use, the full level
        lines += [f"{at} 2 restart", f"{at + 1} 2 raw 01000004 FFFFFFFF 0 2 0 46554C4C", f"{at + 1} 2 volume 1", *second(at + 1)]
    return "\n".join(lines) + "\n"


# TRLC-LINKS: REQ-FW-434
def samples(wav: bytes) -> list[tuple[int, ...]]:
    """The frames of a wav file with 24 bits a sample."""
    data = wav[wav.index(b"data") + 8 :]
    size = 3 * CHANNELS
    whole = range(0, len(data) - size + 1, size)
    return [tuple(int.from_bytes(data[f + c : f + c + 3], "little", signed=True) for c in range(0, size, 3)) for f in whole]


# TRLC-LINKS: REQ-FW-434
def pieces(frames: list[tuple[int, ...]]) -> list[list[tuple[int, ...]]]:
    """The sound after each start: a port begins with a block of zeros at least. Between two of them the file has no
    frames, for a DSP in reset sends none."""
    found: list[list[tuple[int, ...]]] = []
    zeros = SILENCE
    for f in frames:
        if not any(f):
            zeros += 1
            continue
        if zeros >= SILENCE:
            found.append([])
        zeros = 0
        found[-1].append(f)
    return found


# TRLC-LINKS: REQ-FW-434
def faults(sounds: list[list[tuple[int, ...]]]) -> list[str]:
    """What is wrong after each start."""
    found = []
    for k, sound in enumerate(sounds):
        peaks = [max(abs(f[c]) for f in sound) / 2**23 for c in range(CHANNELS)]
        heard = [c for c in range(CHANNELS) if peaks[c]]
        if heard != [4, 5, 6, 7] or not LEAST < max(peaks) < LOUDEST:
            found.append(f"sound {k}: outputs {heard}, loudest {max(peaks):.4f}")
    return found


# TRLC-LINKS: REQ-FW-434
def main() -> int:
    """Writes the script, or checks what came out."""
    what, count = sys.argv[1], int(sys.argv[2])
    if what == "script":
        sys.stdout.write(script(count))
        return 0
    if what == "tone":
        tone(count, sys.argv[3])
        return 0
    sounds = pieces(samples(Path(sys.argv[3]).read_bytes()))
    found = faults(sounds)
    print("\n".join([*found, f"starts: {len(sounds)} with sound, {len(sounds) - len(found)} in place, expected {count}"]))
    return 1 if found or not count or len(sounds) != count else 0


if __name__ == "__main__":
    sys.exit(main())
