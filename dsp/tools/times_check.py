#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
"""The limits in time that the engine keeps, each tried from both sides, on both simulated DSPs with the engine image.

The first scene has a sound on DSP 1 whose level grows from block to block, so that the output of DSP 2 tells which
block it plays, and a sound on DSP 2 whose level is the number of its controls that are on.
- Words of a block (REQ-FW-218): eight changes that come together with 40 words act in one block. When they have
  41 words, the last one acts exactly one block later. No room: the limit itself is the test.
- One missed block (notes of REQ-FW-229): the sound takes a little longer than a period, once. The block before is
  heard twice and nothing dips. When it takes more than two periods, two blocks are missed, and the second is not bridged.
- A stopped DSP (REQ-FW-229): the sound on DSP 1 does not come back, in the second scene one on DSP 2. After the last new
  block at the output there is silence within ten blocks, and it stays.

The second scene has eight sounds on DSP 2 that take 150,000 cycles in a block together, and a little more in each that
follows, up to 275,000: with the work of the engine that is more than a full DSP. Each has idle work of 15,000 cycles and tells when it was called.
- Idle work that is too long (REQ-FW-227): no call begins with less than 20,000 cycles left, but for one after
  every other block.
- Idle work that fits: when a sound had no call after a block, less than 20,000 cycles were left. One call at least
  comes after every other block.
The sounds see the start of their own work, not that of the period, and not when the engine looks at the clock: SLACK.

Usage: times_check.py OUTDIR    tools as for module_check.py. Exit status 0: all limits hold."""
import json
import sys
from itertools import groupby, pairwise
from pathlib import Path

import module_check
from module_check import FULL

BLOCK = 32
PERIOD = 300_000                    # cycles
SILENT = 10                         # blocks, REQ-FW-229
IDLE = 20_000                       # cycles before the next block, REQ-FW-227
SLACK = 8_000                       # cycles that a sound does not see: from the start of the period to that of its work,
                                    # and from its end to the next look at the clock, with a frame of the host between
SOUNDS, CALL = 8, 15_000            # sounds with idle work, and the cycles of a call
FIRST, LAST, MORE = 150_000, 275_000, 300  # cycles of all of them in the first and the last block, and the step
TOLD = 5                            # samples at the start of a block with which such a sound tells its times
CONTROLS = 8                        # changes that come together: five words each, or six with the length of a ramp
SHORT = "raw 6000003 2 0 {control:x} {value:x}"  # a change without a ramp (docs/dsp-protocol.md section 2)
WRAP = 1 << 22                      # the clock of a sound: an output tells it exactly, as 0 to half of full scale
HEAD = """\
/* declare helix_class "utility";
 * declare author "open-helixlt";
 * declare license "GPL-3.0-or-later"; */
#include "block.h"
static uint32_t now(void) { uint32_t t; __asm__ volatile("%0 = EMUCLK;" : "=r"(t)); return t; }
static void until(uint32_t from, uint32_t cycles) { while (now() - from < cycles) {} }
static int init(void *s) { (void)s; return 1; }
"""
# The control: hundredths of a period that one block takes longer, at most 300. At GONE the sound never comes back;
# soundc, which refuses such a sound, tries the ends of a range and not this value.
GONE = 4321
COUNT = HEAD + """\
typedef struct { uint32_t block, extra; } count;
static void param(void *s, uint32_t i, float v) { (void)i; ((count *)s)->extra = (uint32_t)v; }
static void process(void *s, float *const *in, float *const *out, uint32_t n)
{
    count *c = s;
    uint32_t i;
    (void)in;
    while (c->extra == GONEu)
        until(now(), 100u);
    if (c->extra <= 300u)
        until(now(), c->extra * 3000u);
    c->extra = 0;
    c->block++;
    for (i = 0; i < n; i++)
        out[0][i] = 0.25f + 0.0001f * (float)c->block;
}
static const blk_param params[] = {{0.0f, 5000.0f, 0.0f, PF_INT}};
const blk_class module_class = {0u, 0u, 1u, 1u, params, sizeof(count), init, param, process, 0, 0, 0};
""".replace("GONE", str(GONE))
STEPS = HEAD + """\
static void param(void *s, uint32_t i, float v) { ((float *)s)[i] = v; }
static void process(void *s, float *const *in, float *const *out, uint32_t n)
{
    const float *on = s;
    float sum = 0.0f;
    uint32_t i;
    (void)in;
    for (i = 0; i < CONTROLS; i++)
        sum += on[i];
    for (i = 0; i < n; i++)
        out[0][i] = sum * 0.0625f;
}
static const blk_param params[CONTROLS] = {ROWS};
const blk_class module_class = {0u, 0u, 1u, CONTROLS, params, CONTROLS, init, param, process, 0, 0, 0};
""".replace("CONTROLS", f"{CONTROLS}u").replace("ROWS", ", ".join(["{0.0f, 1.0f, 0.0f, PF_INT}"] * CONTROLS))
# The first samples of a block: when it began, whether there was a call since the last block, its begin and its
# end, and when the work of the block was done.
TURNS = HEAD + """\
typedef struct { uint32_t mode, load, called, from, to; } turns;
static void param(void *s, uint32_t i, float v)
{
    (void)i;
    ((turns *)s)->mode = (uint32_t)v;
    ((turns *)s)->load = FIRSTu;
}
static float told(uint32_t t) { return (float)(t & WRAPMASKu) * (0.5f / WRAP.0f); }
static int idle(void *s)
{
    turns *w = s;
    int more = w->called == 0u; /* one call after each block, and it never ends */
    w->from = now();
    w->called = 1u;
    until(w->from, CALLu);
    w->to = now();
    return more;
}
static void process(void *s, float *const *in, float *const *out, uint32_t n)
{
    turns *w = s;
    uint32_t i, start = now();
    (void)in;
    while (w->mode == GONEu)
        until(start, 100u);
    if (w->mode == 1u && w->load < LASTu) {
        until(start, w->load / SOUNDSu);
        w->load += MORE;
    }
    for (i = 0; i < n; i++)
        out[0][i] = 0.0f;
    out[0][0] = told(start);
    out[0][1] = w->called ? 0.5f : 0.25f;
    out[0][2] = told(w->from);
    out[0][3] = told(w->to);
    out[0][4] = told(now());
    w->called = 0;
}
static const blk_param params[] = {{0.0f, 5000.0f, 0.0f, PF_INT}};
const blk_class module_class = {0u, 0u, 1u, 1u, params, sizeof(turns), init, param, process, 0, 0, idle};
"""
for name, number in (("FIRST", FIRST), ("LAST", LAST), ("MORE", MORE), ("CALL", CALL), ("SOUNDS", SOUNDS), ("GONE", GONE),
                     ("WRAPMASK", WRAP - 1), ("WRAP", WRAP)):
    TURNS = TURNS.replace(name, str(number))
CHANGES = range(100, 260, 20)       # ms: the controls go on with 40 words, off with 41, on ...
ONE, TWO, STOP, END = 300, 350, 400, 440  # ms: one block missed, two, the sound stops, and the end


# TRLC-LINKS: REQ-FW-218
def change(control, on):
    """A change that switches a control; the last one of those that go off has a ramp."""
    if not on and control == CONTROLS - 1:
        return f"param 2 {control} 0"
    return SHORT.format(control=control, value=0x3F800000 if on else 0)


HANDOFF = """\
0 1 module 1 {count}
0 2 module 2 {steps}
0 1 graph_begin
0 1 node 1 m1 0 0 out=linkout0
0 1 graph_end
0 2 graph_begin
0 2 node 1 gain 0 0 in=linkin0 out=out0
0 2 node 2 m2 0 0 out=out1
0 2 graph_end
""" + "".join(f"{t} 2 {change(c, on=k % 2 == 0)}\n" for k, t in enumerate(CHANGES) for c in range(CONTROLS)) + f"""\
{ONE} 1 param 1 0 110
{TWO} 1 param 1 0 210
{STOP} 1 param 1 0 {GONE}
"""
BUSY = 100                          # ms: the eight begin to take their time
HALT = BUSY + 20 + (LAST - FIRST) // MORE * 2 // 3  # ms: afterwards one of them stops
IDLES = """\
0 2 module 1 {turns}
0 2 graph_begin
""" + "".join(f"0 2 node {k + 1} m1 0 0 out=out{k}\n" for k in range(SOUNDS)) + "0 2 graph_end\n" + "".join(
    f"{BUSY} 2 param {k + 1} 0 1\n" for k in range(SOUNDS)) + f"{HALT} 2 param 1 0 {GONE}\n"


# TRLC-LINKS: REQ-FW-218, REQ-FW-227, REQ-FW-229
def build(source, text, controls):
    """An experimental sound, for it reads the clock of the DSP."""
    source.write_text(text)
    items = [{"type": "nentry", "label": f"Control {k}", "varname": f"c{k}", "init": 0, "min": 0, "max": top,
              "step": 1} for k, top in enumerate(controls)]
    source.with_suffix(".ui.json").write_text(json.dumps([{"type": "vgroup", "label": "", "items": items}]))
    file = source.with_suffix(".ohx")
    module_check.must(module_check.SOUNDC, "build", source, "-o", file, "--experimental")
    return file


# TRLC-LINKS: REQ-FW-218, REQ-FW-227, REQ-FW-229
def play(run, script, ms):
    """The eight outputs of DSP 2 on its first pin."""
    text, wav = run.with_suffix(".txt"), run.with_suffix(".wav")
    text.write_text(script)
    module_check.must(module_check.RENDER, "--ldr", module_check.IMAGE, "--script", text,
                      "--out", f"dsp2:18={wav}:0,1,2,3,4,5,6,7", "--time", f"{ms}ms")
    raw = wav.read_bytes()[44:]
    x = [int.from_bytes(raw[k:k + 3], "little", signed=True) / FULL for k in range(0, len(raw) - 2, 3)]
    return [x[k::8] for k in range(8)]


# TRLC-LINKS: REQ-FW-218, REQ-FW-229
def runs(y):
    """(value, samples) of each stretch of equal samples."""
    return [(value, len(list(same))) for value, same in groupby(y)]


# TRLC-LINKS: REQ-FW-218
def words_of_a_block(y):
    """Whether 40 words act in one block, and of 41 the last change a block later."""
    steps = [(round(16 * value), length) for value, length in runs(y)]
    between = [length for value, length in steps if value not in (0, CONTROLS)]
    values = [value for value, _ in steps]
    print(f"{len(CHANGES)} times {CONTROLS} changes together: controls that are on {values}, samples between {between}")
    return values == [0] + [CONTROLS, 1, 0] * (len(CHANGES) // 2) and between == [BLOCK] * (len(CHANGES) // 2)


# TRLC-LINKS: REQ-FW-229
def missed_blocks(y):
    """Whether one missed block is bridged, and of two only the first."""
    one, two = (y[(t - 10) * module_check.MS:(t + 30) * module_check.MS] for t in (ONE, TWO))
    held = [length for _, length in runs(one)[1:-1] if length > BLOCK]
    dips = sum(b < a for a, b in pairwise(one))
    low, back = min(two), two[-1]
    print(f"one block missed: a level held for {held} samples, {dips} dips; two: down to {low:.4f}, then {back:.4f}")
    return all((held == [2 * BLOCK], dips == 0, low < 0.01, back > two[0]))


# TRLC-LINKS: REQ-FW-229
def falls_silent(name, blocks, new):
    """Whether the output is silent soon enough after the last block that is new, and stays so."""
    after = max((k for k, block in enumerate(blocks) if any(block)), default=len(blocks)) - new
    print(f"{name} stopped: silent {after} blocks after the last new one (at most {SILENT})")
    return after <= SILENT and len(blocks) - new > 2 * SILENT


# TRLC-LINKS: REQ-FW-218, REQ-FW-227, REQ-FW-229
def cut(y, at):
    """The blocks of an output, the first of which begins at this sample."""
    return [y[k:k + BLOCK] for k in range(at, len(y) - BLOCK + 1, BLOCK)]


# TRLC-LINKS: REQ-FW-227
def begins(y):
    """The sample at which the blocks of a sound with idle work begin: the others behind its TOLD ones are 0."""
    return next(k for k in range(BLOCK) if not any(any(y[k + j::BLOCK]) for j in range(TOLD, BLOCK)))


# TRLC-LINKS: REQ-FW-227
def cycles(clock):
    """The time that a sample tells."""
    return round(clock * 2 * WRAP)


# TRLC-LINKS: REQ-FW-227
def since(clock, start):
    """Cycles from the start to a time that a sound told, which knows only the last WRAP cycles of its clock."""
    return (cycles(clock) - start) % WRAP


# TRLC-LINKS: REQ-FW-227
def periods(blocks):
    """When the period of each block began, seen from the first sound: the earliest start of its work."""
    first = cycles(blocks[0][0])
    late = [since(block[0], first + PERIOD * (k - 1)) - PERIOD for k, block in enumerate(blocks)]
    return [first + min(late) + PERIOD * k for k in range(len(blocks))]


# TRLC-LINKS: REQ-FW-227
def calls(outputs):
    """After each block: the end of its work and the (begin, end) of every call, in cycles since its period began."""
    starts, found = periods(outputs[0]), []
    for k, start in enumerate(starts[:-1]):
        done = max(since(y[k][4], start) for y in outputs)
        found.append((done, sorted((since(y[k + 1][2], start), since(y[k + 1][3], start))
                                   for y in outputs if y[k + 1][1] > 0.4)))
    return found


# TRLC-LINKS: REQ-FW-227
def left_out(found):
    """When the work after a block ended, for each block after which there was still time for one more call."""
    ends = [max([done, *(end for _, end in turns)]) for done, turns in found if len(turns) < SOUNDS]
    return [end for end in ends if end < PERIOD - IDLE - SLACK]


# TRLC-LINKS: REQ-FW-227
def in_a_row(blocks):
    """How often it is so for two blocks, one after the other."""
    return sum(a and b for a, b in pairwise(blocks))


# TRLC-LINKS: REQ-FW-227
def idle_work(found):
    """Whether the calls begin in time, and none that fits is left out."""
    latest = PERIOD - IDLE
    further = max((begin for _, turns in found for begin, _ in turns[1:]), default=0)
    late = [any(begin > latest for begin, _ in turns[:1]) for _, turns in found]
    none, early = in_a_row([not turns for _, turns in found]), left_out(found)
    print(f"idle work after {len(found)} blocks: further calls begin up to {further} cycles after the start (at most "
          f"{latest}), {sum(late)} first ones later; {len(early)} times one that fits was left out {early[:4]}, "
          f"{none} times two blocks without one")
    held = (latest - SLACK < further, further <= latest, any(late), not in_a_row(late), not early, not none)
    return all(held)


# TRLC-LINKS: REQ-FW-218, REQ-FW-227, REQ-FW-229
def main(args):
    out = Path(args[0]).resolve()
    out.mkdir(parents=True, exist_ok=True)
    script = HANDOFF.format(count=build(out / "count.c", COUNT, [5000]),
                            steps=build(out / "steps.c", STEPS, [1] * CONTROLS))
    level, steps = play(out / "handoff", script, END)[:2]
    script = IDLES.format(turns=build(out / "turns.c", TURNS, [5000]))
    turns = [cut(y, begins(y)) for y in play(out / "idles", script, HALT + 40)]
    tops = [max(block) for block in cut(level, 0)]
    clocks = [block[0] for block in turns[0]]
    busy = slice((BUSY + 5) * 3 // 2, HALT * 3 // 2)
    held = [words_of_a_block(steps), missed_blocks(level),
            falls_silent("DSP 1", cut(level, 0), tops.index(max(tops))),
            falls_silent("DSP 2", turns[0], max(clocks.index(c) for c in set(clocks) if c)),
            idle_work(calls([y[busy] for y in turns]))]
    return 0 if all(held) else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]) if len(sys.argv) == 2 else __doc__)
