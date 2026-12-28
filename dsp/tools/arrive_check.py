#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
"""Playing while a module arrives: notes, a pedal, a parameter and a bypass act every few
milliseconds on both simulated DSPs while the host link brings the largest module, then ones that
must be refused: damaged, of another ABI, cut short, longer than an image may be, and one for which
the memory is full. Each is answered with the status that says why. All sounds are constants, so
every change in the output is an effect of a message: there must be the same ones as without the
module, and the DSP takes none late. From the host to the output a change may come two blocks later: when
the link's window is closed for a frame (0.4 ms), a piece of the module and the message behind it wait.

Usage: arrive_check.py OUTDIR
Tools as for module_check.py. Exit status 0: all as it should be."""
import re
import sys
from itertools import chain
from pathlib import Path

import module_check
from module_check import FULL, MS

RES_MODULE = 4
OP_RES_BEGIN, OP_RES_END, ACK = 0x20, 0x22, 2
OK, NO_MEMORY, BAD_MODULE = 0, 4, 7
ABI, WORDS = 1, 2         # words of the header
MAX_WORDS = 0x10000
BANK_WORDS = 0x80000      # one of the two banks of resources
BLOCK = 32
END = 1000                # ms
ARRIVES = 100             # ms
TONE = module_check.DSP / "harness/dsp-tests/modules/tone.c"
# Close to the longest image: a table of addresses, each with a relocation of two words, and code.
ADDRESSES = 16300
STEPS = 2400               # lines of code beside it
HUGE = """\
/* declare helix_class "drive";
 * declare helix_size "large";
 * declare author "open-helixlt";
 * declare license "GPL-3.0-or-later"; */
#include "block.h"
static const float level[2] = {1.0f, 0.5f};
static const float *const table[] = {%s};
static int init(void *s) { (void)s; return 1; }
static void param(void *st, uint32_t i, float v)
{
    float *s = st, x = v;
    s[i] = v;
    if (v > 15000.0f) {
%s        s[i] = x;
    }
}
static void process(void *s, float *const *in, float *const *out, uint32_t n)
{
    uint32_t i, place = (uint32_t)*(float *)s & 8191u;
    for (i = 0; i < n; i++)
        out[0][i] = in[0][i] * *table[place + i];
}
static const blk_param params[] = {{0.0f, 16000.0f, 0.0f, 0u}};
const blk_class module_class = {0u, 1u, 1u, 1u, params, 16u, init, param, process, 0, 0, 0};
"""
GRAPH = """\
0 {dsp} module 1 {tone}
0 {dsp} graph_begin
0 {dsp} node 1 m1 1 0 out=g0,g1,g2,g3
0 {dsp} node 2 gain 0 0 in=g1 out=g4
0 {dsp} node 3 gain 0 add in=g2 out=g4
0 {dsp} node 4 gain 0 0 in=g4 out={out}
{more}0 {dsp} graph_end
"""
RELAY = "0 2 node 5 gain 0 0 in=linkin0 out=out7\n"
EVENTS = ("note_on 1 60 0.4", "param 2 0 -6 2", "bypass 2 on", "bend 1 0.2",
          "bypass 2 off", "param 2 0 0 2", "bend 1 0", "note_off 1 60")
APART = 16                # ms
LATEST = 2 * BLOCK
ACKNOWLEDGED = 2.0        # ms: most of the mean time from a frame of the host to its acknowledgement
IN_TIME = "graph activations late 0, messages late 0, periods skipped late 0,"
STILL = 3 * MS            # a change comes after so many equal samples


# TRLC-LINKS: REQ-FW-219
def plays(tone):
    """Both graphs, and the events: those of DSP 2 halfway between those of DSP 1."""
    lines = ["0 both load 50\n", GRAPH.format(dsp=1, tone=tone, out="linkout0", more=""),
             GRAPH.format(dsp=2, tone=tone, out="out6", more=RELAY)]
    for k, t in enumerate(range(50, END - 50, APART)):
        event = EVENTS[k % len(EVENTS)]
        lines.append(f"{t} 1 {event}\n{t + APART // 2} 2 {event}\n")
    return "".join(lines)


# TRLC-LINKS: REQ-FW-219
def huge_module(out):
    source = out / "huge.c"
    table = ", ".join(f"level + {k % 2}" for k in range(ADDRESSES))
    steps = "".join(f"        x = x * {1 + k / 1e4:.4f}f + s[{k % 4}];\n" for k in range(STEPS))
    source.write_text(HUGE % (table, steps))
    (out / "huge.ui.json").write_text(module_check.BIG_UI)
    return module_check.build(source, out)


# TRLC-LINKS: REQ-FW-201
def image_words(file):
    data = file.read_bytes()
    at = data.index(b"1XHO")
    return [int.from_bytes(data[k:k + 4], "little")
            for k in range(at, at + module_check.image_bytes(file), 4)]


# TRLC-LINKS: REQ-FW-201
def changed(words, at, value):
    return [*words[:at], value, *words[at + 1:]]


# TRLC-LINKS: REQ-FW-201, REQ-FW-219
def arrivals(largest, small):
    """name: (the words, the operation whose answer tells, its status)."""
    middle = len(small) // 2
    longer = small + [0] * (MAX_WORDS + 1 - len(small))
    return {
        "the largest": (largest, OP_RES_END, OK),
        "damaged": (changed(small, middle, small[middle] ^ 0x100), OP_RES_END, BAD_MODULE),
        "of another ABI": (changed(small, ABI, small[ABI] + 1), OP_RES_END, BAD_MODULE),
        "cut short": (small[:middle], OP_RES_END, BAD_MODULE),
        "too long": (changed(longer, WORDS, len(longer)), OP_RES_END, BAD_MODULE),
        "larger than the memory": (small + [0] * (BANK_WORDS - len(small)), OP_RES_BEGIN, NO_MEMORY),
    }


# TRLC-LINKS: REQ-FW-219
def changes(raw):
    """The samples at which the constants of a 24-bit WAV file with two channels change, for each."""
    found = []
    for channel in range(2):
        first = 44 + 3 * channel
        y = [int.from_bytes(raw[k:k + 3], "little", signed=True) / FULL
             for k in range(first, len(raw) - 2, 6)]
        moves = [k for k in range(1, len(y)) if abs(y[k] - y[k - 1]) > 1e-5]
        found.append([b for a, b in zip([-STILL, *moves], moves, strict=False) if b - a > STILL])
    return found


# TRLC-LINKS: REQ-FW-219
def render(run, script):
    """The operation and status of every answer of each DSP, and the changes in the output."""
    text, wav, log = (run.with_suffix(end) for end in (".txt", ".wav", ".log"))
    text.write_text(script)
    told = module_check.must(module_check.RENDER, "--ldr", module_check.IMAGE, "--script", text,
                      "--out", f"dsp2:18={wav}:6,7", "--time", f"{END}ms", "--log", log)
    if told.count(IN_TIME) != 2:
        sys.exit(f"{run.name}: a message was late, or a block:\n{told}")
    times = [float(t) for t in re.findall(r"frames acknowledged after ([\d.]+) ms", told)]
    print(f"{run.name}: frames acknowledged after {times} ms", flush=True)
    if len(times) != 2 or max(times) > ACKNOWLEDGED:
        sys.exit(f"{run.name}: the DSPs acknowledge the frames of the host late")
    answers = {"dsp1": [], "dsp2": []}
    for line in log.read_text().splitlines():
        _, dsp, *words = line.split()
        numbers = [int(w, 16) for w in words]
        if numbers[0] == ACK:
            answers[dsp].append(numbers[3:5])
    return answers, changes(wav.read_bytes())


# TRLC-LINKS: REQ-FW-219
def later(got, want):
    """The most samples by which a change comes later than it should; None: not the same ones."""
    if [len(c) for c in got] != [len(c) for c in want]:
        return None
    if not any(want):
        return None
    pairs = zip(chain(*got), chain(*want), strict=True)
    most = [a - b for a, b in pairs]
    return max(most) if min(most) >= -BLOCK else None


# TRLC-LINKS: REQ-FW-219
def soon_enough(late):
    """Whether so many samples later, or None from later(), is in time."""
    return late is not None and -BLOCK <= late <= LATEST


# TRLC-LINKS: REQ-FW-201, REQ-FW-219
def arrives(run, script, case):
    """Sends the words of a case while the script plays: (whether the DSPs answer as they should,
    the changes in the output)."""
    words, op, status = case
    file = run.with_suffix(".words")
    file.write_bytes(b"".join(w.to_bytes(4, "little") for w in words))
    resource = 2 + int(run.name.removeprefix("arrives"))
    line = f"{ARRIVES} both resource {resource} {RES_MODULE} {file}\n"
    answers, got = render(run, script + line)
    return all([op, status] in a for a in answers.values()), got


# TRLC-LINKS: REQ-FW-201, REQ-FW-219
def main(out):
    out.mkdir(parents=True, exist_ok=True)
    tone = module_check.build(TONE, out)
    script = plays(tone)
    _, want = render(out / "alone", script)
    events = len(range(50, END - 50, APART))
    good = [[len(c) for c in want] == [events, events]]
    print(f"without a module: {[len(c) for c in want]} changes for {events} events a DSP", flush=True)
    cases = arrivals(image_words(huge_module(out)), image_words(tone))
    for k, (name, case) in enumerate(cases.items()):
        told, got = arrives(out / f"arrives{k}", script, case)
        late = later(got, want)
        print(f"{name}, {len(case[0])} words: {'answered' if told else 'NOT ANSWERED'} {case[2]}, "
              f"changes {'NOT THE SAME' if late is None else f'at most {late} samples later'}",
              flush=True)
        good.append(told and soon_enough(late))
    return 0 if all(good) else 1


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    sys.exit(main(Path(sys.argv[1]).resolve()))
