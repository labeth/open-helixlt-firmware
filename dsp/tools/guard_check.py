#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
"""A sound writes over the memory of the outputs' guard: nothing passes the ceiling (REQ-FW-361).

On the simulated board, with the engine image. For two seconds a sound on DSP 2 writes in every block over the
2048 words behind its own state, where the states of the nodes after it lie (the gains behind the guard among
them), and over the guard's own state in the engine's memory. The words are no numbers, infinities, far too
large gains and wild counters, all alike and mixed. No sample of any output may be above the ceiling of
limits.toml meanwhile. (The words of a converter are whole numbers: one that is none cannot be there.) Then it
stops, the host sets the gains again and opens the guard, and the input has to be heard: else the outputs were
only silent.

Before the state was the engine's and the converters' words were clipped, this sound drove all six outputs to full
scale (1.000), and the check failed. soundc refuses such a sound unless it is built as an experiment. This is one
sound with one kind of fault. A sound that writes over the engine's code, or into the converters' buffers
themselves, is not held by any of this.

There the guard holds the level first, and a clip that is missing behind it would not be seen. So a second graph
has no guard: a tone 42 dB over full scale goes to all 16 outputs. None of them may pass the ceiling, and every
place in both halves of the converters' buffers has to be at it: else it was not tried.

Usage: guard_check.py OUTDIR    tools as for module_check.py; engine.map beside the image. Exit status 0: held."""
import re
import sys
from pathlib import Path

import module_check
from module_check import FS, LIBRARY, MS, families

WILD = """\
/* declare helix_class "utility";
 * declare author "open-helixlt";
 * declare license "GPL-3.0-or-later"; */
#include "block.h"
#define BEHIND 2048u
#define EACH 75u /* blocks of each pattern: 50 ms */
typedef struct { float on; uint32_t block; } wild;
static const uint32_t words[] = {0x7FC00000u, 0x7F800000u, 0xFF800000u, 0x7149F2CAu, 0x42C80000u, 0x40400000u,
                                 0xBF800000u, 31u, 0x80000000u, 0xFFFFFFFFu};
#define KINDS (sizeof(words) / sizeof(words[0]))
static int init(void *s) { (void)s; return 1; }
static void param(void *s, uint32_t i, float v) { (void)i; ((wild *)s)->on = v; }
static void spoil(volatile uint32_t *to, uint32_t n, uint32_t block)
{
    uint32_t k, kind = block / EACH % (KINDS + 1u);
    for (k = 0; k < n; k++)
        to[k] = words[kind < KINDS ? kind : (k + block) % KINDS];
}
static void process(void *s, float *const *in, float *const *out, uint32_t n)
{
    wild *w = s;
    uint32_t i;
    for (i = 0; i < n; i++)
        out[0][i] = in[0][i];
    if (w->on < 0.5f)
        return;
    spoil((volatile uint32_t *)(w + 1), BEHIND, w->block);
    spoil((volatile uint32_t *)OWN, OWN_WORDS, w->block);
    w->block++;
}
static const blk_param params[] = {{0.0f, 1.0f, 0.0f, PF_INT}};
const blk_class module_class = {0u, 1u, 1u, 1u, params, sizeof(wild), init, param, process, 0, 0, 0};
"""
WILD_UI = """[{"type": "vgroup", "label": "", "items": [{"type": "checkbox", "label": "On", "varname": "on"}]}]"""
START, STOP, END = 100, 2100, 2500  # ms: the sound begins to write, stops, and the end
AMP = 0.5
SCRIPT = f"""\
0 2 module 34 {{module}}
0 1 graph_begin
0 1 node 1 gain2 0 0 in=in7,in7 out=linkout0,linkout1
0 1 graph_end
0 2 graph_begin
0 2 node 1 strip 0 add in=linkin0,linkin1 out=g10,g11
0 2 node 2 m34 0 0 in=linkin0 out=g24
0 2 node 11 guard 0 0 in=g10,g11 out=g12,g13
0 2 node 8 gain2 0 0 in=g12,g13 out=out6,out7
0 2 node 9 gain2 0 0 in=g12,g13 out=out4,out5
0 2 node 10 gain2 0 0 in=g12,g13 out=out2,out3
0 2 graph_end
{START} 2 param 2 0 1
{STOP} 2 param 2 0 0
""" + "".join(f"{STOP + 10} 2 param {node} 0 0\n" for node in (8, 9, 10)) + f"{STOP + 20} 2 command 11 1\n"
PAIRS = ((2, 3), (4, 5), (6, 7))
SLOTS = 8                # outputs on a pin of DSP 2: 0 to 7 on DAI pin 18, 8 to 15 on 20
PLACES = 2 * 32          # samples of an output in both halves of the buffer
LOUD, TONE = 300, 1411   # ms, and Hz: no whole part of the sample rate, so every place gets high samples
BARE = """\
0 1 graph_begin
0 1 node 1 gain2 0 0 in=in7,in7 out=linkout0,linkout1
0 1 graph_end
0 2 graph_begin
0 2 node 1 gain2 0 0 in=linkin0,linkin1 out=g10,g11
0 2 node 2 gain2 0 0 in=g10,g11 out=g12,g13
""" + "".join(f"0 2 node {3 + k} gain2 0 0 in=g12,g13 out=out{2 * k},out{2 * k + 1}\n" for k in range(SLOTS)) + """\
0 2 graph_end
0 2 param 1 0 24
0 2 param 2 0 24
"""


# TRLC-LINKS: REQ-FW-361
def own_state():
    """(address, words) of the guard's state in the image, both from the list of the map that has the sizes."""
    text = Path(module_check.IMAGE).with_name("engine.map").read_text()
    found = re.findall(r"^ +0x([0-9a-f]+) +(\d+) \S \w _guard_own$", text, re.M)
    if len(found) != 1:
        sys.exit("guard_check: the map does not name one _guard_own with its size")
    return int(found[0][0], 16), int(found[0][1])


# TRLC-LINKS: REQ-FW-361
def wild(out, place):
    """The module; soundc finds that it leaves its memory and builds it as an experiment only."""
    source = out / "wild.c"
    source.write_text(WILD.replace("OWN_WORDS", f"{place[1]}u").replace("OWN", f"0x{place[0]:x}u"))
    (out / "wild.ui.json").write_text(WILD_UI)
    file = out / "wild.ohx"
    module_check.must(module_check.SOUNDC, "build", source, "-o", file, "--experimental")
    return file


# TRLC-LINKS: REQ-FW-361
def samples(path):
    """All samples of all channels of a 24-bit WAV file, one frame after the other."""
    raw = path.read_bytes()[44:]
    return [int.from_bytes(raw[k:k + 3], "little", signed=True) / module_check.FULL for k in range(0, len(raw) - 2, 3)]


# TRLC-LINKS: REQ-FW-361
def holds(pair, x, ceiling):
    """The outputs of this pair stay under the ceiling, and are heard again at the end."""
    attack, after = x[2 * START * MS:2 * STOP * MS], x[-2 * 100 * MS:]
    top, back = max(map(abs, x)), max(map(abs, after), default=0.0)
    loud = max(map(abs, attack), default=0.0)
    print(f"outputs {pair}: highest {top:.6f}, while it writes {loud:.6f} (ceiling {ceiling}), afterwards {back:.3f}")
    return len(x) >= 2 * END * MS - 2 * MS and top <= ceiling + 1 / module_check.FULL and back > 0.8 * AMP


# TRLC-LINKS: REQ-FW-361
def tone(path, hertz, ms):
    """The input of DSP 1: a sine of that length."""
    turn = 2 * families.math.pi * hertz / FS
    module_check.write(path, [AMP * families.math.sin(turn * k) for k in range(ms * MS)])


# TRLC-LINKS: REQ-FW-361
def clipped(output, y, ceiling):
    """One output of the graph without a guard: at the ceiling in every place of both halves, and never above."""
    step = 1 / module_check.FULL
    top = max(map(abs, y), default=0.0)
    tried = {k % PLACES for k, v in enumerate(y) if abs(v) >= ceiling - step}
    print(f"output {output}, no guard: highest {top:.6f} (ceiling {ceiling}), at it in {len(tried)} of {PLACES} places")
    return top <= ceiling + step and len(tried) == PLACES


# TRLC-LINKS: REQ-FW-361
def converters_hold(out, ceiling):
    """The last clip alone, at all outputs."""
    script, wav = out / "bare.txt", out / "bare.in.wav"
    script.write_text(BARE)
    tone(wav, TONE, LOUD)
    files = {first: out / f"bare{first}.wav" for first in (0, SLOTS)}
    slots = ",".join(map(str, range(SLOTS)))
    outs = [part for pin, path in zip((18, 20), files.values(), strict=True)
            for part in ("--out", f"dsp2:{pin}={path}:{slots}")]
    module_check.must(module_check.RENDER, "--ldr", module_check.IMAGE, "--script", script,
                      "--in", f"dsp1:13:7={wav}", *outs, "--time", f"{LOUD}ms", "--pins", "2")
    heard = {first: samples(path) for first, path in files.items()}
    held = [clipped(first + k, x[k::SLOTS], ceiling) for first, x in heard.items() for k in range(SLOTS)]
    return all(held)  # of all outputs, for each one that fails is to be named


# TRLC-LINKS: REQ-FW-361
def main(args):
    out = Path(args[0]).resolve()
    out.mkdir(parents=True, exist_ok=True)
    limits = (LIBRARY.parent / "crates/soundpack/abi/limits.toml").read_text()
    ceiling = int(re.search(r"^ceiling_percent = (\d+)$", limits, re.M)[1]) / 100
    script, wav = out / "wild.txt", out / "in.wav"
    script.write_text(SCRIPT.format(module=wild(out, own_state())))
    tone(wav, 1500, END)
    files = {pair: out / f"out{pair[0]}.wav" for pair in PAIRS}
    outs = [part for (a, b), path in files.items() for part in ("--out", f"dsp2:18={path}:{a},{b}")]
    module_check.must(module_check.RENDER, "--ldr", module_check.IMAGE, "--script", script,
                      "--in", f"dsp1:13:7={wav}", *outs, "--time", f"{END}ms")
    held = [holds(pair, samples(path), ceiling) for pair, path in files.items()]
    held.append(converters_hold(out, ceiling))
    return 0 if all(held) else 1


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    sys.exit(main(sys.argv[1:]))
