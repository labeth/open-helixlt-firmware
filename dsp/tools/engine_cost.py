#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
"""The room the engine leaves for sound modules, measured on the engine image on the two
simulated DSPs and compared with the limits that the module compiler, the host and the studio use
(open-sharc-sounds crates/soundpack/abi/limits.toml).

What the engine takes is its longest block (LOAD word 1). Between blocks it works in steps, and a block that
falls due waits for the end of one, or of a turn of the sounds' idle work: the longest step of all scenes
(word 16) and the most that a turn reached into a period (word 17) have to fit into the time between
a full DSP and a whole block, and with the longest block of a full DSP into a whole block
(ADR-FW-BUDGET-WAIT). The longest time that was seen until the outputs were out (word 15) is no such bound:
whether the two meet in a run is luck. It is printed, so that a jump in it is noticed.

Under stress, on both DSPs at once:
- audio in and out, the link between the DSPs and the USB audio path run (they always do),
- a sound module as large as they get arrives from the host while the graph plays,
- in every millisecond eight parameters begin a ramp, and a note on, a note off and a control change
  arrive: as many messages as the engine takes for one block,
- the transport plays a pattern on eight lanes, with a report of each step,
- eight meters and the load are reported every 20 ms, the levels of all sounds every 100 ms,
- a pattern, its notes and the chain, the longest messages beside those of a module, arrive every 50 ms, and
  beside the engine alone the longest report that fits goes out just as often,
- the guard of the outputs turns the mix down all the time,
- the graph fades out and is built again.
Bypass ramps are not in the figure of the engine: only sounds are bypassed, see `sound` and `sound_trails`.
A third scene holds the promise about work outside the audio path (REQ-FW-227): each DSP is as full as the
unit lets it be, with eight sounds whose idle() always has as much to do as it may. No block is late,
each sound gets a call in 16 blocks, the host's messages go on, and no DSP is without a report for long.
The fourth is the third with 40 controls in every sound, the most there are, and as many of them moving at once
as can: a block takes eight changes (REQ-FW-218), and each moves for 20 ms, so 240 in all. The fifth is the
fourth, and while the controls move all eight sounds go into their trails together, and the next time out of
them: what a snapshot that switches every effect does. These two run at several
moments, which differ in where the period, the frame and the message meet. The longest block is still what
the runs showed, no bound: the most it differs between the moments is added as a margin.
The graph is what every graph of the unit has: the ways between the DSPs, to the outputs and over
USB, the three strips, and the tuner, looper and metronome, switched off.

A node of the engine is measured without the stress, whose moments vary: what the longest block
takes more with it. Of a node of the mixer and of a sound there are eight, divided by eight: the
longest block of two runs differs by some hundred cycles for no reason but the moment. The tools are
switched on for this, the looper records, plays, overdubs, undoes and jumps. `sound` is what the engine
does around one stereo module, its bypass ramp and a parameter's ramp included, without the module's
own cycles. `sound_trails` is the same with every way into, out of and back from a bypass with trails, under the
same limit. At last everything runs at once under stress: no message and no block may be late, and the longest
block stays under the sum of the limits.

Usage: engine_cost.py OUTDIR [NAME...]    all nodes, or those named (tuner, strip, ...; engine: the stress)
       engine_cost.py OUTDIR K/N          only runs the K-th of N shares of the scenes under stress
The scenes under stress take half an hour. Shares run one after the other, then `engine` on the same OUTDIR
compares all scenes with the limits. It takes a scene from there only if image, script, modules and simulator
are the same, and runs those that are missing. One run at a time uses OUTDIR: each builds its sounds anew.
Tools as for module_check.py. Exit status 0: the limits hold."""
import fcntl
import hashlib
import json
import re
import struct
import sys
from itertools import cycle
from pathlib import Path

import module_check
from module_check import LIBRARY, MS, families

LIMITS = LIBRARY.parent / "crates/soundpack/abi/limits.toml"
LOAD = 4                 # opcode of the report
# its words: load peak (%), longest work after a block (us); in cycles: longest time to the outputs, longest
# step between blocks, and how far a turn of the sounds' idle work reached into a period
PEAK, IDLE, SPAN, STEP, REACH = 3, 16, 17, 18, 19
# its counts of what was not in time or got lost, none of which may be
LATE = {"overruns": 4, "messages too long": 7, "blocks of the other DSP missed": 8, "graphs": 11,
        "blocks not sent": 12, "messages": 13, "blocks": 14}
LEVELS = "2a000001 ffffffff 0"  # the operation for the levels of all sounds, as words
PINS_ALL = "3"  # HELLO word 2: USB audio and converter outputs 8 to 15 run too, the longest block
END = 400                # ms
LINK = 400               # ms: when the host's link starts
MS_US = 1000

# The nodes that every graph of the unit has (host engine/place.rs), then the tools, switched off.
GRAPH = """\
{t} 1 graph_begin
{t} 1 node 1 gain2 0 0 in=in7,in7 out=linkout0,linkout1
{t} 1 node 5 gain2 0 0 in=usbin0,usbin1 out=linkout2,linkout3
{t} 1 node 6 gain 0 0 in=in7 out=usbout4
{t} 1 graph_end
{t} 2 graph_begin
{t} 2 node 1 strip 0 add in=linkin0,linkin1 out=g10,g11
{t} 2 node 5 strip 0 add in=linkin0,linkin1 out=g10,g11
{t} 2 node 6 strip 0 add in=linkin0,linkin1 out=g10,g11
{t} 2 node 7 gain2 0 add in=linkin2,linkin3 out=g10,g11
{t} 2 node 11 guard 0 0 in=g10,g11 out=g12,g13
{t} 2 node 8 gain2 0 0 in=g12,g13 out=out6,out7
{t} 2 node 9 gain2 0 0 in=g12,g13 out=out4,out5
{t} 2 node 10 gain2 0 0 in=g12,g13 out=out2,out3
{t} 2 graph_end
"""
TOOLS = """\
{t} {d} node 2 tuner 0 0 in=in7
{t} {d} node 3 looper 0 0 in=in7,in7 out=g20,g21
{t} {d} node 4 metronome 0 0 out=g22,g23
{t} {d} param 4 0 0
"""
SETUP = """\
0 both load 20
0 both module 34 {out}/wire.ohx
{busy}5 both transport play 240 0 0
"""
CROWD = """\
0 both meters 20 2,3,4,5,6,7,8,9
100 both module 33 {out}/big.ohx
"""
LONG = """\
{t} both pattern 0 16 8 """ + ",".join(["100"] * 128) + """
{t} both notes 36,37,38,39,40,41,42,43
{t} both chain 0
"""
# Asks for a report as long as one gets; the host never does.
ECHO = "{t} {{d}} raw 7e0000ff ffffffff 0 " + " ".join(["a5a5a5a5"] * 254) + "\n"
# The least a stereo module can do.
WIRE = """\
/* declare helix_class "utility";
 * declare author "open-helixlt";
 * declare license "GPL-3.0-or-later"; */
#include "block.h"
static int init(void *s) { (void)s; return 1; }
static void param(void *s, uint32_t i, float v) { ((float *)s)[i] = v; }
static void process(void *s, float *const *in, float *const *out, uint32_t n)
{
    float gain = *(float *)s;
    uint32_t i;
    for (i = 0; i < n; i++) {
        out[0][i] = in[0][i] * gain;
        out[1][i] = in[1][i] * gain;
    }
}
static const blk_param params[] = {{0.0f, 1.0f, 1.0f, PF_SMOOTH}};
const blk_class module_class = {0u, 2u, 2u, 1u, params, 4u, init, param, process, 0, 0, 0};
"""
WIRE_UI = """[{"type": "vgroup", "label": "", "items": [{"type": "hslider", "label": "Level",
"varname": "level", "init": 1, "min": 0, "max": 1, "step": 0.01}]}]"""
# A sound that takes STEPS turns of a loop in each block and as long as it may in each call of idle; it
# reports the most blocks it has waited for a call.
BUSY = """\
/* declare helix_class "utility";
 * declare author "open-helixlt";
 * declare license "GPL-3.0-or-later"; */
#include "block.h"
typedef struct { uint32_t since, most; float at[CONTROLS]; } busy;
static void spend(uint32_t turns) { volatile uint32_t k; for (k = 0; k < turns; k++) {} }
static int init(void *s) { (void)s; return 1; }
static void param(void *s, uint32_t i, float v) { ((busy *)s)->at[i] = v; }
static int idle(void *s)
{
    busy *b = s;
    int left = b->since != 0u;
    b->since = 0;
    spend(IDLE);
    return left;
}
static void process(void *s, float *const *in, float *const *out, uint32_t n)
{
    busy *b = s;
    uint32_t i;
    float longest;
    for (i = 0; i < n; i++) {
        out[0][i] = in[0][i];
        out[1][i] = in[1][i];
    }
    b->most = ++b->since > b->most ? b->since : b->most;
    longest = (float)b->most;
    mod_meters(&longest, 1u);
    spend(STEPS);
}
static const blk_param params[CONTROLS] = {ROWS};
const blk_class module_class = {0u, 2u, 2u, CONTROLS, params, sizeof(busy), init, param, process, 0, 0, idle};
"""
CONTROLS = 40            # of each such sound: BLK_MAX_PARAMS
BUSY = BUSY.replace("CONTROLS", f"{CONTROLS}u").replace("ROWS", ", ".join(["{0.0f, 1.0f, 0.0f, PF_SMOOTH}"] * CONTROLS))
BUSY_UI = json.dumps([{"type": "vgroup", "label": "", "items": [
    {"type": "hslider", "label": f"Control {k}", "varname": f"c{k}", "init": 0, "min": 0, "max": 1, "step": 0.01}
    for k in range(CONTROLS)]}])
WAIT = 16                # blocks: the longest wait of eight sounds (docs/sound-modules.md section 6)
METERS = 10              # opcode of the report of a sound's meters
# Copies of a node of the mixer or of a sound, in slots 20 to 27.
COPIES = 8
# How all sounds change their bypass at once, over and over: ms until the next change, and the new mode. A ramp
# takes 10 ms, so what comes after 5 turns it round half-way.
PLAIN = (12, "off"), (12, "on")
TURNS = (*((12, mode) for mode in ("trails", "off", "on", "trails", "on", "off")),
         *((5, mode) for mode in ("trails", "off", "trails", "on", "off", "on", "trails", "on")), (12, "off"))


# TRLC-LINKS: REQ-FW-217
def moves(turns):
    """Every sound always in a parameter's ramp, and all in the same turn of their bypass."""
    text = "".join(f"{t} {{d}} param {20 + t % 8} 0 {t // 8 % 2} 20\n" for t in range(20, END))
    t, waits = 24, cycle(turns)
    while t < END:
        wait, mode = next(waits)
        text += "".join(f"{t} {{d}} bypass {20 + k} {mode}\n" for k in range(COPIES))
        t += wait
    return text


# Eight parameters of one node in every millisecond.
CHANGES = "".join(f"{t} {{d}} param 1 0 {-3 * (t % 2)} 5\n" * 8 for t in range(10, END))
# A snapshot every 60 ms: all controls of all sounds, over as many blocks as they need (REQ-FW-218). The notes
# take a part of each block, so a control moves for 27 ms here instead of 20: then 240 move at once, as many as
# with 20 ms and nothing beside them.
MOVING = 27
SNAPSHOTS = "".join(f"{t} {{d}} param {20 + k} {i} {t // 60 % 2} {MOVING}\n"
                    for t in range(60, END, 60) for i in range(CONTROLS) for k in range(COPIES))
# With each snapshot all sounds go into their trails or out of them. The messages come behind those of the controls:
# the last controls begin to move then, and the first ones still do.
TRAILS = "".join(f"{t + 1} {{d}} bypass {20 + k} {'trails' if t // 60 % 2 else 'off'}\n"
                 for t in range(60, END, 60) for k in range(COPIES))
# When the link starts and how much later each message comes (us): twelfths of a period, and of a frame of the
# link in another order, so that the two do not go together.
PERIOD, FRAME, TIMES = 667, 400, 12
MOMENTS = tuple((k * PERIOD // TIMES, 5 * k % TIMES * FRAME // TIMES) for k in range(TIMES))
# ms without any report, at most: a load report is due every 20 ms, and 20 ms later at the latest (REPORT_WAIT of
# hw_main.c) it goes before the host's work. A full DSP was silent for 277 ms and more in "snapshot" while the
# check of a module came before the reports, and for 50 to 60 ms without REPORT_WAIT.
QUIET = 40
# What each scene adds to the graph of a DSP, and what it sends while the graph runs.
SOUND = "m34 0 0 in=in7,in7 out=g24,g25"
FULL = "m35 0 0 in=in7,in7 out=g24,g25"
NODES = {
    "calm": ("", ""),
    "tuner": ("", "20 {d} command 2 1 1 50 0\n"),
    # (all before 300 ms, when the graph is built anew; no jump comes sooner than 4 ms after a first take)
    "looper": ("", "20 {d} command 3 1\n100 {d} command 3 3\n101 {d} command 3 2\n"
                   # the undone overdub is cleared while what played before the jump still goes to 0
                   "160 {d} command 3 3\n175 {d} command 3 9\n176 {d} command 3 5\n"
                   # the end of an overdub is written, the loop has jumped twice, the first place goes to 0, the
                   # second one fades out and the loop fades in; then the same at half speed
                   "185 {d} command 3 2\n200 {d} command 3 9\n201 {d} command 3 9\n"
                   "206 {d} command 3 8 1\n207 {d} command 3 2\n222 {d} command 3 9\n223 {d} command 3 9\n"
                   # a take, an overdub and two jumps at once: the jumps wait until the start of the loop is mixed
                   "230 {d} command 3 6\n231 {d} command 3 8 0\n231 {d} command 3 1\n"
                   "245 {d} command 3 2\n246 {d} command 3 9\n247 {d} command 3 9\n"
                   # the first of these in a loop of 2 ms, which stops at its end
                   "265 {d} command 3 6\n266 {d} command 3 1\n268 {d} command 3 3\n273 {d} command 3 2\n"
                   "285 {d} command 3 9\n286 {d} command 3 9\n"),
    "metronome": ("", "20 {d} param 4 0 1\n"),
    "strip": ("strip 0 add in=in7,in7 out=g24,g25", ""),
    "gain": ("gain 0 0 in=in7 out=g24", ""),
    "gain2": ("gain2 0 0 in=in7,in7 out=g24,g25", ""),
    "mono": ("mono 0 0 in=in7,in7 out=g24", ""),
    "sound": (SOUND, moves(PLAIN)),
    "sound_trails": (SOUND, moves(TURNS)),
}
# The scenes under stress: the engine alone, and with everything at once.
STRESSED = {
    "engine": ("", CHANGES + "".join(ECHO.format(t=t) for t in range(90, END, 50))),
    "full": (FULL, CHANGES),
    "snapshot": (FULL, SNAPSHOTS),
    "trails": (FULL, SNAPSHOTS + TRAILS),
    "all": (SOUND, CHANGES + moves(TURNS) + "".join(NODES[tool][1] for tool in ("tuner", "looper", "metronome"))),
}
MOVED = ("snapshot", "trails")  # those that run at every moment
# Without stress, both DSPs with sounds so long that the turn after every other block begins late (REQ-FW-227). It is
# there for how far such a turn reaches into a period: a DSP at its limit ends its blocks too early for one.
OVER = {"over": (FULL, "")}
BEYOND = 8_000           # cycles that its blocks end after the last moment for a turn in time, with the stress of "full"


# TRLC-LINKS: REQ-FW-217
def stress(out):
    """The pattern, the large module, the messages of every millisecond, and the question for the levels."""
    lines = [CROWD.format(out=out)]
    lines += [f"{t} both raw {LEVELS}\n" for t in range(100, END, 100)]
    lines += [LONG.format(t=t) for t in range(0, END, 50)]
    for t in range(10, END):
        lines.append(f"{t} both note_on 1 {40 + t % 40} 0.8\n"
                     f"{t} both note_off 1 {40 + (t - 1) % 40}\n{t} both control 1 1 {t % 100 / 100}\n")
    return "".join(lines)


# TRLC-LINKS: REQ-FW-217
def graph(t, node):
    """The graph of both DSPs, built at t ms: the nodes go in before each graph_end."""
    lines = []
    for line in GRAPH.format(t=t).splitlines(keepends=True):
        if line.endswith("graph_end\n"):
            dsp = line.split()[1]
            lines.append(TOOLS.format(t=t, d=dsp))
            lines += [f"{t} {dsp} node {20 + k} {node}\n" for k in range(COPIES if node else 0)]
        lines.append(line)
    return "".join(lines)


# TRLC-LINKS: REQ-FW-217
def scene(name, out, later=0):
    """The script of a scene, its messages `later` us later."""
    node, commands = (NODES | STRESSED | OVER)[name]
    module = f"0 both module 35 {out}/{'over' if name in OVER else 'busy'}.ohx\n" if node == FULL else ""
    parts = [SETUP.format(out=out, busy=module), stress(out) if name in STRESSED else "",
             graph(0, node), graph(300, node)]
    lines = "".join(parts + [commands.format(d=d) for d in "12"]).splitlines(keepends=True)
    lines.sort(key=lambda line: int(line.split()[0]))
    times = (line.split(" ", 1) for line in lines)
    return "".join(f"{int(t) + later / MS_US} {rest}" for t, rest in times)


# TRLC-LINKS: REQ-FW-217
def loads(log):
    """(DSP, load peak, longest time, longest step between blocks, longest reach) of each load report, in cycles."""
    for line in log.read_text().splitlines():
        _, dsp, *words = line.split()
        if int(words[0], 16) == LOAD:
            percent = struct.unpack(">f", bytes.fromhex(words[PEAK]))[0]
            yield (dsp, percent * limit_of("block") / 100, int(words[SPAN], 16), int(words[STEP], 16),
                   int(words[REACH], 16))


# TRLC-LINKS: REQ-FW-218, REQ-FW-219
def in_time(name, log):
    """Whether no message of the scene came late and no block was left out."""
    reports = [line.split()[2:] for line in log.read_text().splitlines()]
    counts = {what: max(int(r[k], 16) for r in reports if int(r[0], 16) == LOAD)
              for what, k in LATE.items()}
    if any(counts.values()):
        print(f"{name}: too late: {counts}", flush=True)
    return not any(counts.values())


# TRLC-LINKS: REQ-FW-217
def run_once(command, inputs, done):
    """Runs the command, unless it has run to its end with these very files and arguments."""
    state = hashlib.sha256(repr(command).encode())
    for path in inputs:
        state.update(hashlib.sha256(Path(path).read_bytes()).digest())
    if done.exists() and done.read_text() == state.hexdigest():
        return
    done.unlink(missing_ok=True)
    told = module_check.must(*command)
    if told.count("refused messages 0") != 2:
        sys.exit(f"{done.stem}: a DSP refused a message, so the scene is not the one to measure:\n{told[-800:]}")
    done.write_text(state.hexdigest())


# TRLC-LINKS: REQ-FW-217
def measure(run, moment=(0, 0)):
    """{DSP: [(longest block, longest time to the outputs, longest step, longest reach)] by report} of that scene."""
    start, later = moment
    script, wav, log = (Path(f"{run}{end}") for end in (".txt", ".in.wav", ".log"))
    script.write_text(scene(run.name.split("-")[0], run.parent, later))
    module_check.write(wav, [0.5 * families.math.sin(0.05 * k) for k in range(END * MS)])
    command = [module_check.RENDER, "--ldr", module_check.IMAGE, "--script", script,
               "--in", f"dsp1:13:7={wav}", "--out", f"dsp2:18={run}.wav:6,7",
               "--time", f"{END}ms", "--log", log, "--pins", PINS_ALL,
               "--link-start", f"{LINK + start / MS_US}ms"]
    inputs = [module_check.RENDER, module_check.IMAGE, script, wav, *sorted(run.parent.glob("*.ohx"))]
    run_once(command, inputs, Path(f"{run}.done"))
    return by_dsp(log)


# TRLC-LINKS: REQ-FW-217
def by_dsp(log):
    """The rows of each DSP; without a report of one of them nothing was measured."""
    rows = list(loads(log))
    found = {d: [r[1:] for r in rows if r[0] == d] for d in ("dsp1", "dsp2")}
    if not all(found.values()):
        sys.exit(f"{log.name}: no load report of {[d for d in found if not found[d]]}")
    return found


# TRLC-LINKS: REQ-FW-217
def added(cost, calm):
    """The most a block takes more than in the same 20 ms of the scene without the node."""
    return max(c[0] - e[0] for d in calm for c, e in zip(cost[d], calm[d], strict=True))


# TRLC-LINKS: REQ-FW-217
def wire(out):
    """Builds the wire; its own cycles."""
    source = out / "wire.c"
    source.write_text(WIRE)
    (out / "wire.ui.json").write_text(WIRE_UI)
    text = module_check.must(module_check.SOUNDC, "check", module_check.build(source, out))
    return int(re.search(r"(\d+) cycles/block", text)[1])


# TRLC-LINKS: REQ-FW-227
def busy(source, steps, idle):
    """Builds the busy sound in this file; its cycles."""
    source.write_text(BUSY.replace("STEPS", f"{steps}u").replace("IDLE", f"{idle}u"))
    source.with_suffix(".ui.json").write_text(BUSY_UI)
    text = module_check.must(module_check.SOUNDC, "check", module_check.build(source, source.parent))
    return int(re.search(r"(\d+) cycles/block", text)[1])


# TRLC-LINKS: REQ-FW-227
def fill(source, more=0):
    """Builds the busy sound so that eight of them fill a DSP to the limit, and take `more` cycles; its cycles."""
    room = limit_of("full") - max(map(limit_of, ("engine_dsp1", "engine_dsp2")))
    own = (room + more) // COPIES - limit_of("sound")
    few, many = busy(source, 100, 100), busy(source, 1100, 100)
    turn = (many - few) / 1000
    # (the loop of idle is slower)
    return busy(source, int(100 + (own - few) / turn), int(0.895 * limit_of("idle_cycles") / turn))


# TRLC-LINKS: REQ-FW-360
def silence(log):
    """The longest time without a report of a DSP, the end of the scene included, in ms."""
    lines = [line.split()[:2] for line in log.read_text().splitlines()]
    times = {dsp: [0.0, *(float(at) for at, sender in lines if sender == dsp), float(END)] for dsp in ("dsp1", "dsp2")}
    return max(b - a for row in times.values() for a, b in zip(row, row[1:], strict=False))


# TRLC-LINKS: REQ-FW-227, REQ-FW-360
def full_holds(run, spans):
    """Both DSPs full to the limit with sounds that always have idle work: the scene of that name."""
    words = [line.split()[2:] for line in run.with_suffix(".log").read_text().splitlines()]
    waits = [struct.unpack(">f", bytes.fromhex(w[-1]))[0] for w in words if int(w[0], 16) == METERS]
    reports, quiet = min(map(len, spans.values())), silence(run.with_suffix(".log"))
    longest = max(int(w[IDLE], 16) for w in words if int(w[0], 16) == LOAD)
    block, most, step, reach = (highest([spans], k) for k in range(4))
    print(f"{run.name}: longest block {block:.0f} cycles, longest step {step}, a turn reached {reach} into a period: "
          f"{block + max(step, reach):.0f} together")
    print(f"{run.name}, {COPIES} sounds with idle work: outputs after {most} cycles at most, "
          f"idle work up to {longest} us, a call in {max(waits):.0f} blocks (limit {WAIT}), "
          f"{reports} load reports of each DSP, no report for {quiet:.0f} ms at most (limit {QUIET})", flush=True)
    good = in_time(run.name, run.with_suffix(".log"))
    return all([good, max(waits) <= WAIT, reports >= END // 20 - 4, quiet <= QUIET])


# TRLC-LINKS: REQ-FW-217
def limit_of(what):
    return int(re.search(rf"^{what} = (\d+)$", LIMITS.read_text(), re.M)[1])


# TRLC-LINKS: REQ-FW-217
def within(what, cycles, name=None):
    """Compares a figure with the limit of that name, or of another one, and says so."""
    limit = limit_of(name or what)
    if not 0 < cycles < float("inf"):
        sys.exit(f"{what}: {cycles} is no measurement")
    print(f"{what}: {cycles:.0f} cycles, limit {limit}{'' if cycles <= limit else ': TOO MUCH'}",
          flush=True)
    return cycles <= limit


# TRLC-LINKS: REQ-FW-217
def nodes_hold(out, names):
    """The nodes of these names, each on an engine that has nothing else to do."""
    own = dict.fromkeys(("sound", "sound_trails"), wire(out))
    calm = measure(out / "calm") if names else None
    good = True
    for name in names:
        copies = COPIES if NODES[name][0] else 1
        cost = added(measure(out / name), calm) / copies
        good &= within(name, cost - own.get(name, 0), "sound" if name in own else name)
    return good


# TRLC-LINKS: REQ-FW-217
def highest(runs, column):
    """The highest figure of a column of measure() in these scenes, on either DSP."""
    return max(row[column] for run in runs for rows in run.values() for row in rows)


# TRLC-LINKS: REQ-FW-217, REQ-FW-218, REQ-FW-219
def engine_holds(engine, crowd, sounds):
    """The engine under stress; with everything at once it stays under the sum of the limits."""
    good = []
    for dsp, rows in engine.items():
        print(f"engine and what it waited, seen on {dsp}: {max(row[1] for row in rows)} cycles", flush=True)
        good.append(within(f"engine_{dsp}", max(row[0] for row in rows)))
    room = COPIES * sounds + sum(map(limit_of, ("tuner", "looper", "metronome")))
    for dsp, rows in crowd.items():
        block, limit = max(row[0] for row in rows), limit_of(f"engine_{dsp}") + room
        print(f"all at once on {dsp}: {block:.0f} cycles, sum of the limits {limit}", flush=True)
        good.append(block <= limit)
    return all(good)


# TRLC-LINKS: REQ-FW-217
def margin(runs):
    """The most that the longest block of a DSP differs between runs of one scene at several moments."""
    blocks = [[max(row[0] for row in run[dsp]) for run in runs] for dsp in ("dsp1", "dsp2")]
    return max(max(row) - min(row) for row in blocks)


# TRLC-LINKS: REQ-FW-217
def wait_holds(waits, blocks, spread):
    """What a block waits at most fits beside a full DSP, and the longest block, that wait and the margin into a
    period. A turn that is due has reached into a period in one of the scenes: else its wait was not measured."""
    period, reserve = limit_of("block"), limit_of("block") - limit_of("full")
    (step, reach), wait = waits, max(waits)
    total = blocks + wait + spread
    print(f"longest step between blocks: {step} cycles, a turn of idle work reached {reach} into a period, "
          f"reserve {reserve}\nlongest block of a full DSP {blocks:.0f}, the longer of the two, and {spread:.0f} by "
          f"which the block differs between {len(MOMENTS)} moments: {total:.0f} cycles, limit {period}", flush=True)
    return min(waits) > 0 and wait <= reserve and total <= period


# TRLC-LINKS: REQ-FW-217, REQ-FW-227
def stressed(out, share=(1, 1)):
    """{name: measure()} of the K-th of N shares of the scenes under stress: every scene is in one of them."""
    cycles = fill(out / "busy.c")
    print(f"the sounds that fill a DSP take {cycles} cycles each", flush=True)
    scenes = dict.fromkeys(("engine", "all", "full"), (0, 0))
    scenes |= {f"{name}-{k}": moment for name in MOVED for k, moment in enumerate(MOMENTS)}
    k, n = share
    return {name: measure(out / name, scenes[name]) for name in list(scenes)[k - 1::n]}


# TRLC-LINKS: REQ-FW-217, REQ-FW-227
def over(out, block):
    """measure() of the scene with late turns; `block` is the longest one of "full"."""
    last = limit_of("block") - limit_of("idle_cycles")
    fill(out / "over.c", int(last + BEYOND - block))
    return measure(out / "over")


# TRLC-LINKS: REQ-FW-217, REQ-FW-227
def stressed_hold(out):
    """All scenes under stress."""
    runs = stressed(out)
    full = {name: rows for name, rows in runs.items() if name not in ("engine", "all")}
    good = [engine_holds(runs["engine"], runs["all"], limit_of("sound") + wire(out))]
    good += [in_time(name, out / f"{name}.log") for name in ("engine", "all")]
    good += [full_holds(out / name, spans) for name, spans in full.items()]
    spread = max(margin([full[f"{name}-{k}"] for k in range(TIMES)]) for name in MOVED)
    late = over(out, highest([full["full"]], 0))
    good.append(in_time("over", out / "over.log"))
    waits = [highest([*runs.values(), late], column) for column in (2, 3)]
    good.append(wait_holds(waits, highest(full.values(), 0), spread))
    return all(good)


# TRLC-LINKS: REQ-FW-217
def share_of(text):
    """(K, N) of the argument K/N, None of any other."""
    share = re.fullmatch(r"([1-9]\d*)/([1-9]\d*)", text)
    if share and int(share[1]) > int(share[2]):
        sys.exit(f"{text}: no such share")
    return share and (int(share[1]), int(share[2]))


# TRLC-LINKS: REQ-FW-217
def main(args):
    out = Path(args[0]).resolve()
    out.mkdir(parents=True, exist_ok=True)
    lock = (out / "lock").open("w")
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        sys.exit(f"{out}: another run uses it")
    module_check.big_module(out)
    wire(out)
    names = args[1:] or [*NODES, "engine"]
    share = share_of(names[0])
    if share:
        stressed(out, share)
        return 0
    good = nodes_hold(out, [name for name in names if name not in ("calm", "engine")])
    if "engine" in names:
        good &= stressed_hold(out)
    return 0 if good else 1


if __name__ == "__main__":
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    sys.exit(main(sys.argv[1:]))
