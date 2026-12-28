#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
"""How long a change of sounds is silent: a steady tone goes through a chain of modules on the
simulated DSP 1, and the chain is replaced again and again by one of the other resource bank, each
time at another moment within a block and a frame of the host link. With 1, 6 and 12 modules that
are in memory, with one of nearly the largest size that is sent over the link first, between neural
models with a cabinet that plays an impulse response, and between a sound for the whole unit and the
largest model with a room of 3 s on each DSP, so that both DSPs change. The longest silence counts,
and for the module that is sent the longest time from its first message on. A graph starts a fixed
time after its message (K_GRAPH), so the silence hardly grows with its size as long as it is built
before: a quarter of that time has to be spare in every change of either DSP.

Usage: switch_check.py OUTDIR
Tools as for item_cost.py. Exit status 0: every silence is within the target."""
import re
import sys
from itertools import pairwise
from pathlib import Path

import arrive_check
import item_cost
import module_check
from module_check import MS, families

SILENCE = 20             # target (ms): the longest silence of a change
SPARE = 0.25             # target: the least part of a graph's time that is left when it is built
SENT = 300               # target (ms) from the first message of a module above 32 KiB on
QUIET = 1e-3             # an output below this is silent, as for wav-gap of the host's scenarios
TONE = 0.063, 0.0144     # its amplitude, and radians a sample: 110 Hz at -24 dBFS
FIRST, APART = 300, 400  # ms: the first change, and the time from one to the next
PHASE = 0.137            # ms: each change comes so much later within a block
CHANGES = 8
ENGINE = (module_check.DSP / "engine/hw_main.c").read_text()
GRAPH = int(re.search(r"#define K_GRAPH (\d+)u", ENGINE)[1])  # blocks from the message to the graph
COUNTS = 1, 6, 12
LIVE = r"^DSP \d graph live .* build done (-?\d+) blocks before"
ROOM = module_check.LIBRARY / "reverb/irverb.c"
OUTPUT = """\
0 both load 20
0 2 graph_begin
0 2 node 1 gain2 0 0 in=linkin0,linkin0 out=out6,out7
0 2 graph_end
"""


# TRLC-LINKS: REQ-FW-216
def loads(t, bank, files):
    return "".join(f"{t} 1 module {1 + k + 32 * bank} {f}\n" for k, f in enumerate(files))


# TRLC-LINKS: REQ-FW-216
def chain(t, bank, count):
    """The graph of DSP 1: the modules of a bank one after the other."""
    lines = [f"{t} 1 graph_begin\n"]
    for k in range(count):
        source = f"g{k - 1}" if k else "in7"
        target = f"g{k}" if k < count - 1 else "linkout0"
        lines.append(f"{t} 1 node {k + 1} m{1 + k + 32 * bank} 0 0 in={source} out={target}\n")
    return "".join(lines) + f"{t} 1 graph_end\n"


# TRLC-LINKS: REQ-FW-216
def moments():
    """When each change is sent (ms)."""
    return [FIRST + k * (APART + PHASE) for k in range(CHANGES)]


# TRLC-LINKS: REQ-FW-216
def in_memory(files):
    """Both banks filled at the start, then the changes."""
    text = OUTPUT + loads(0, 0, files) + loads(0, 1, files) + chain(0, 0, len(files))
    return text + "".join(chain(f"{t:.3f}", (k + 1) % 2, len(files))
                          for k, t in enumerate(moments()))


# TRLC-LINKS: REQ-FW-216
def sent_first(file):
    """Each change frees the bank that does not play and sends the module into it."""
    text = OUTPUT + loads(0, 0, [file]) + chain(0, 0, 1)
    for k, t in enumerate(moments()):
        bank, at = (k + 1) % 2, f"{t:.3f}"
        text += f"{at} 1 free {1 + 32 * bank}\n" + loads(at, bank, [file]) + chain(at, bank, 1)
    return text


# TRLC-LINKS: REQ-FW-216, REQ-FW-224
def with_items(out):
    """The smallest and the largest model that the engine plays in turn, each with a cabinet that plays
    a response, all of it in memory."""
    amp, cabinet = (item_cost.Sound(s, out) for s in (item_cost.CAPTURE, item_cost.CABINET))
    response = item_cost.responses(out)["ir_1920"]
    models = item_cost.played_models(out)
    text = OUTPUT
    for bank, model in enumerate((models[0], models[-1])):
        text += loads(0, bank, [amp.file, cabinet.file])
        text += "".join(f"0 1 resource {32 * bank + n} {kind} {file}\n"
                        for n, (kind, file) in ((3, model), (4, response)))
    for k, t in enumerate([0, *moments()]):
        bank, at = k % 2, f"{t:.3f}"
        chosen = "".join(f"{at} 1 param {n} {sound.takes} {32 * bank + 2 + n}\n"
                         for n, sound in ((1, amp), (2, cabinet)))
        graph, end = chain(at, bank, 2).rsplit(at, 1)
        text += graph + chosen + at + end
    return text


# TRLC-LINKS: REQ-FW-216, REQ-FW-225
def large_graph(t, dsp, sounds):
    """The largest model and the longest room, one after the other; DSP 2 plays the output too."""
    model, room = sounds
    source, target = ("in7", "linkout0") if dsp == 1 else ("linkin0", "out6")
    return (f"{t} {dsp} graph_begin\n{t} {dsp} node 1 m1 0 0 in={source} out=g0\n"
            f"{t} {dsp} param 1 {model.takes} 3\n"
            f"{t} {dsp} node 2 m2 0 0 in=g0,g0 out={target},{target[:-1]}{int(target[-1]) + 1}\n"
            f"{t} {dsp} param 2 {room.takes} 4\n{room.longest(2, dsp, t)}"
            f"{t} {dsp} graph_end\n")


# TRLC-LINKS: REQ-FW-216, REQ-FW-225
def unit_graph(t, dsp):
    """The part of the sound for the whole unit on a DSP."""
    ends = ("in=in7 out=linkout0,linkout1", "in=linkin0,linkin1 out=out6")[dsp - 1]
    return f"{t} {dsp} graph_begin\n{t} {dsp} node 1 m33 0 0 {ends}\n{t} {dsp} graph_end\n"


# TRLC-LINKS: REQ-FW-216, REQ-FW-225
def both_change(out):
    """A sound for the whole unit and the largest graphs in turn, on both DSPs, all in memory."""
    model, room = (item_cost.Sound(s, out) for s in (item_cost.CAPTURE, ROOM))
    unit = module_check.build(module_check.UNIT, out)
    largest = item_cost.played_models(out)[-1][1]
    response = item_cost.responses(out)["ir_144000"][1]
    files = ("module 1", model.file), ("module 2", room.file), ("resource 3 2", largest), (
        "resource 4 1", response), ("module 33", unit)
    text = "0 both load 20\n" + "".join(f"0 {dsp} {kind} {file}\n" for dsp in (1, 2) for kind, file in files)
    for k, t in enumerate([0, *moments()]):
        at = f"{t:.3f}"
        text += "".join(unit_graph(at, dsp) if k % 2 else large_graph(at, dsp, (model, room))
                        for dsp in (1, 2))
    return text


# TRLC-LINKS: REQ-FW-216
def silence(y):
    """(ms to the first silent sample, ms of silence): the longest gap in a steady tone. A tone that
    does not begin, or does not come back, is silent up to the edge."""
    loud = [0, *(k for k, v in enumerate(y) if abs(v) > QUIET), len(y)]
    gap, at = max((b - a, a) for a, b in pairwise(loud))
    return at / MS, gap / MS


# TRLC-LINKS: REQ-FW-216
def unlike_a_change(told):
    """Why the DSPs did not play every change, by what dsp-render says of them, or nothing."""
    if told.count("overruns 0") != 2:
        return "a block was late"
    if told.count("refused messages 0") != 2:
        return "a DSP refused a message"
    live = len(re.findall(r"^DSP 1 graph live ", told, re.M))
    return "" if live > CHANGES else f"only {live} graphs of DSP 1 came to life"


# TRLC-LINKS: REQ-FW-216
def play(run, script):
    """([(ms to the silence, ms of silence)] of each change, the fewest blocks a graph had to spare)."""
    end = FIRST + CHANGES * (APART + 1)
    text, tone, wav = (run.with_suffix(e) for e in (".txt", ".in.wav", ".wav"))
    text.write_text(script)
    module_check.write(tone, [TONE[0] * families.math.sin(TONE[1] * k) for k in range(end * MS)])
    told = module_check.must(
        module_check.RENDER, "--ldr", module_check.IMAGE, "--script", text, "--in",
        f"dsp1:13:7={tone}", "--out", f"dsp2:18={wav}:6,7", "--time", f"{end}ms")
    if fault := unlike_a_change(told):
        sys.exit(f"{run.name}: {fault}:\n{told}")
    built = re.findall(LIVE, told, re.M)
    y = module_check.read(wav)
    starts = [round(t * MS) for t in moments()]
    return [silence(y[a:a + (APART - 5) * MS]) for a in starts], min(map(int, built))


# TRLC-LINKS: REQ-FW-216
def changes_hold(what, run, script):
    """Whether the changes of a scene are short enough; for a module that is sent also the time from
    its first message to the sound."""
    changes, spare = play(run, script)
    gaps, times = [g for _, g in changes], [a + g for a, g in changes]
    print(f"{what}, {CHANGES} changes: silent for {min(gaps):.1f} to {max(gaps):.1f} ms (target "
          f"{SILENCE}), done after at most {max(times):.1f} ms (target {SENT}), {spare} of "
          f"{GRAPH} blocks to spare", flush=True)
    return all([max(gaps) <= SILENCE, max(times) <= SENT, spare >= SPARE * GRAPH])


# TRLC-LINKS: REQ-FW-216
def main(out):
    out.mkdir(parents=True, exist_ok=True)
    sources = sorted(module_check.LIBRARY.glob("drive/*.dsp"))[:max(COUNTS)]
    files = [module_check.build(source, out) for source in sources]
    good = [changes_hold(f"{count} modules in memory", out / f"in_memory{count}",
                         in_memory(files[:count])) for count in COUNTS]
    good.append(changes_hold("models and cabinets in memory", out / "items", with_items(out)))
    good.append(changes_hold("whole unit, and largest model with room", out / "both", both_change(out)))
    huge = arrive_check.huge_module(out)
    good.append(changes_hold(f"a module of {module_check.image_bytes(huge)} bytes sent", out / "sent",
                             sent_first(huge)))
    return 0 if all(good) else 1


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    sys.exit(main(Path(sys.argv[1]).resolve()))
