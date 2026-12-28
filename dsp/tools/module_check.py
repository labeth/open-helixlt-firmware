#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
"""Sound modules end to end: two Faust programs are built by soundc, loaded one after the other
into the engine image on the two simulated DSPs (dsp-render, over the host link), and what comes
out of the converters is compared with the same programs compiled for this computer. Then a sound
for the whole unit plays, with a part on each DSP.

Usage: module_check.py OUTDIR [FIRST.dsp SECOND.dsp]
       default: two drives of the library beside this repository

Tools: DSP_RENDER, SOUNDC and ENGINE_LDR name dsp-render, soundc and the engine image, else the
names are looked up in PATH and dsp/target. Exit status 0: all as it should be."""
import os
import subprocess
import sys
from pathlib import Path

DSP = Path(__file__).resolve().parents[1]
LIBRARY = DSP.parents[1] / "open-helixlt-sounds/library"
SOUNDS = LIBRARY.parent / "crates/soundc/tests/sounds"
sys.path.insert(0, str(LIBRARY / "test"))
import families  # noqa: E402  (the library's harness for sounds on this computer)

RENDER = os.environ.get("DSP_RENDER", "dsp-render")
SOUNDC = os.environ.get("SOUNDC", "soundc")
IMAGE = os.environ.get("ENGINE_LDR", str(DSP / "target/engine.ldr"))
FS = 48000
MS = FS // 1000
FULL = 1 << 23          # a 24-bit sample
ERROR = 2e-5            # largest difference, of the peak (REQ-SND-610 of open-helixlt-sounds)

# A module with as many constants as a module may hold.
BIG = """\
/* declare helix_class "drive";
 * declare author "open-helixlt";
 * declare license "GPL-3.0-or-later"; */
#include "block.h"
static const float table[16300] = {%s};
static int init(void *s) { (void)s; return 1; }
static void param(void *s, uint32_t i, float v) { ((float *)s)[i] = v; }
static void process(void *s, float *const *in, float *const *out, uint32_t n)
{
    uint32_t i, place = (uint32_t)*(float *)s & 8191u;
    for (i = 0; i < n; i++)
        out[0][i] = in[0][i] * table[place + i];
}
static const blk_param params[] = {{0.0f, 16000.0f, 0.0f, 0u}};
const blk_class module_class = {0u, 1u, 1u, 1u, params, 4u, init, param, process, 0, 0, 0};
"""
BIG_UI = """[{"type": "vgroup", "label": "", "items": [{"type": "hslider", "label": "Place",
"varname": "place", "init": 0, "min": 0, "max": 16000, "step": 1}]}]"""

# DSP 1 plays module 1; at 1000 ms module 33 (the other bank) takes its place.
SCRIPT = """\
0 1 module 1 {first}
0 1 module 33 {second}
0 1 graph_begin
0 1 node 1 m1 0 0 in=in7 out=linkout0
0 1 graph_end
0 2 graph_begin
0 2 node 1 gain2 0 0 in=linkin0,linkin0 out=out6,out7
0 2 graph_end
1000 1 graph_begin
1000 1 node 1 m33 0 0 in=in7 out=linkout0
1000 1 graph_end
"""

# A sound for the whole unit: 0.6 of the input, if both parts play in their places.
UNIT = SOUNDS / "pair.c"
UNPROVEN = [line for line in (LIBRARY / "unproven.txt").read_text().splitlines() if line and line[0] != "#"]
UNIT_GAIN = 0.6
UNIT_SCRIPT = """\
0 1 module 1 {file}
0 1 graph_begin
0 1 node 1 m1 0 0 in=in7 out=linkout0,linkout1
0 1 graph_end
0 2 module 1 {file}
0 2 graph_begin
0 2 node 1 m1 0 0 in=linkin0,linkin1 out=out6
0 2 param 1 0 0.5
0 2 graph_end
"""


# TRLC-LINKS: REQ-FW-200
def must(*command):
    done = subprocess.run([str(c) for c in command], capture_output=True, text=True, check=False)
    if done.returncode:
        sys.exit(f"{command[0]} failed:\n{done.stdout[-800:]}{done.stderr[-2000:]}")
    return done.stdout + done.stderr


# TRLC-LINKS: REQ-FW-200
def read(path):
    """The first channel of a 24-bit WAV file as dsp-render writes it (two channels)."""
    raw = path.read_bytes()[44:]
    return [int.from_bytes(raw[k:k + 3], "little", signed=True) / FULL
            for k in range(0, len(raw) - 5, 6)]


# TRLC-LINKS: REQ-FW-200
def write(path, x):
    """A mono 24-bit WAV file; samples in steps of a 24-bit converter go in as they are."""
    data = b"".join(round(v * FULL).to_bytes(3, "little", signed=True) for v in x)
    head = b"RIFF" + (36 + len(data)).to_bytes(4, "little") + b"WAVEfmt " + b"".join(
        n.to_bytes(size, "little") for n, size in
        ((16, 4), (1, 2), (1, 2), (FS, 4), (FS * 3, 4), (3, 2), (24, 2)))
    path.write_bytes(head + b"data" + len(data).to_bytes(4, "little") + data)


# TRLC-LINKS: REQ-FW-200
def burst(ms):
    """A decaying chord that starts and ends in silence, in the steps of a 24-bit converter: both
    sides must get the same samples, a sound with much gain makes their rounding audible."""
    out = []
    for k in range(ms * MS):
        t = k / FS
        rise = min(1.0, t / 0.01, (ms / 1000 - t) / 0.01)
        tones = sum(families.math.sin(2 * families.math.pi * f * t) for f in (110, 164.8, 440))
        out.append(round(0.15 * rise * families.math.exp(-3 * t) * tones * FULL) / FULL)
    return out


# TRLC-LINKS: REQ-FW-200
def closest(got, want, longest=12 * MS):
    """(largest difference relative to the peak, delay in samples) of the delay that fits best."""
    peak = max(map(abs, want))
    probe = range(200 * MS, 260 * MS, 7)

    lag = min(range(longest), key=lambda n: max(abs(got[k + n] - want[k]) for k in probe))
    return max(abs(a - b) for a, b in zip(got[lag:], want, strict=False)) / peak, lag


# TRLC-LINKS: REQ-FW-200
def build(source, out):
    """The module of a source; a sound of the library that is listed as unproven is built as experimental."""
    file = out / f"{source.stem}.ohx"
    listed = str(source).endswith(tuple(UNPROVEN))
    must(SOUNDC, "build", source, "-o", file, *["--experimental"] * listed)
    return file


# TRLC-LINKS: REQ-FW-200
def play(run, text, x):
    """The output of DSP 2; run is the path of the run's files, without their endings."""
    script, wav, result = (run.with_suffix(end) for end in (".txt", ".in.wav", ".wav"))
    script.write_text(text)
    write(wav, x)
    must(RENDER, "--ldr", IMAGE, "--script", script, "--in", f"dsp1:13:7={wav}",
         "--out", f"dsp2:18={result}:6,7", "--time", f"{len(x) // MS}ms",
         "--log", run.with_suffix(".messages.txt"), "-v")
    return read(result)


# TRLC-LINKS: REQ-FW-200, REQ-FW-203
def check_sound(files, sources, out):
    """Both programs against this computer: a chord for each, silence while they change."""
    phrase = burst(600)
    rest = [0.0] * (200 * MS)
    x = rest + phrase + [0.0] * (400 * MS) + phrase + [0.0] * (200 * MS)
    got = play(out / "sound", SCRIPT.format(first=files[0], second=files[1]), x)
    good = True
    for source, start in zip(sources, (200, 1200), strict=True):
        work = out / source.stem
        work.mkdir(exist_ok=True)
        want = families.Rig(source, work).play(phrase)
        error, lag = closest(got[start * MS:], want)
        good = good and error < ERROR
        print(f"{source.stem}: largest difference {error:.1e} of the peak, {lag / MS:.2f} ms late", flush=True)
    return good


# TRLC-LINKS: REQ-FW-225
def check_unit(out):
    """A sound with an image for each DSP."""
    phrase = burst(600)
    x = [0.0] * (200 * MS) + phrase + [0.0] * (200 * MS)
    got = play(out / "unit", UNIT_SCRIPT.format(file=build(UNIT, out)), x)
    error, lag = closest(got[200 * MS:], [UNIT_GAIN * v for v in phrase])
    print(f"whole unit: largest difference {error:.1e} of the peak, {lag / MS:.2f} ms late", flush=True)
    return error < ERROR


# TRLC-LINKS: REQ-FW-201
def image_bytes(file):
    """The size of the DSP image in a module file: the third word after its magic number."""
    data = file.read_bytes()
    at = data.index(b"1XHO")
    return 4 * int.from_bytes(data[at + 8:at + 12], "little")


# TRLC-LINKS: REQ-FW-217
def big_module(out):
    source = out / "big.c"
    source.write_text(BIG % ", ".join(f"{1 + k / 1e5:.5f}f" for k in range(16300)))
    (out / "big.ui.json").write_text(BIG_UI)
    return build(source, out)


# TRLC-LINKS: REQ-FW-200
def main(args):
    out = Path(args[0]).resolve()
    out.mkdir(parents=True, exist_ok=True)
    sources = [Path(a) for a in args[1:]] or sorted(LIBRARY.glob("drive/*.dsp"))[:2]
    files = [build(s, out) for s in sources]
    good = check_sound(files, sources, out)
    return 0 if check_unit(out) and good else 1


if __name__ == "__main__":
    if len(sys.argv) not in (2, 4):
        sys.exit(__doc__)
    sys.exit(main(sys.argv[1:]))
