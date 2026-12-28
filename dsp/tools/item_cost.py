#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
"""What an item of the library adds to the module that plays it: a neural model by its shape, an
impulse response of any length. Measured on the engine image on the two simulated DSPs, with the
engine's own model code, FIR kernel and accelerator, and compared with the figures under [items] in
open-helixlt-sounds crates/soundpack/abi/limits.toml, which the host and the studio add up.

- An item adds what the longest block takes more than with nothing chosen, in the same 20 ms of a
  graph that plays it, while the other controls move from end to end. Length stays at its
  end, for a response of another length is read again: moved all the time, it would keep the response from
  playing. Each item sounds different, or it is not played.
- Every shape the engine has a kernel for (nam/nam_*_img.inc) has a figure, and no other has one.
- Every C module of the library that plays a response is measured, with short ones and the longest.
- The wait of the processor for memory that the FIR accelerator uses at the same moment is not in these
  figures: a longest block has only what happens to meet in it. limits.toml adds the most that it can be, `ir_wait`.
- As many responses as the limits allow on a DSP play at once: the accelerator must be ready with all
  of them in time, or the last one sounds different from one that plays alone. Here the two wait for each other.
- One response, two, and as many as may play, in every module that plays one, while the host sends another resource
  without a pause: the wait makes the longest block no longer than `ir_wait` for each.

Usage: item_cost.py OUTDIR
Tools as for module_check.py, and $SOUNDCONV. Exit status 0: the limits hold."""
import array
import json
import math
import os
import random
import re
import struct
import sys
import zlib
from pathlib import Path

import engine_cost
import module_check
from module_check import IMAGE, LIBRARY, MS, RENDER

SOUNDCONV = os.environ.get("SOUNDCONV", "soundconv")
MODELS = LIBRARY.parent / "crates/sound-bench/models"
KERNELS = module_check.DSP / "nam"
CAPTURE, CABINET = LIBRARY / "amp/capture.c", LIBRARY / "cab/ircab.c"
RES_IR, RES_MODEL = 1, 2  # kinds of a resource (block.h)
ITEM, MODULE = 2, 1       # resource ids
OTHER, SENDING = 40, 400  # one that nobody plays, in the other bank, and the ms that its way takes
# ms: the graph starts, with its item or without one, and the comparison with it. A graph waits for its item,
# 280 ms for the longest response: started at once, its dear first block would be compared with an ordinary
# one. What the arrival takes until then is the engine's (engine_cost.py).
START = 300
MOVING = 340              # ms: the controls begin to move
REPORT = 20               # ms: the engine reports its load
END = 1600                # ms: a room has read the longest response and plays all of it
LENGTHS = 64, 1920, 144000
# words of an image's header: its data and what it clears; internal memory of a node; inputs, then outputs
DATA, STATE, N_IN = 5, 10, 12
LENGTH = "Length"         # the control that says how much of an item is read
NO_WAITS = "--no-accelerator-waits"
LAST = 20                 # slot of the node that is heard
SCRIPT = """\
0 both load 20
0 1 module {module} {file}
0 1 resource {item} {kind} {words}
0 2 graph_begin
0 2 node 1 gain2 0 0 in=linkin0,linkin0 out=out6,out7
0 2 graph_end
{start} 1 graph_begin
{nodes}{chosen}{start} 1 graph_end
"""


class Sound:
    """A module that plays an item, with its controls in the order of its parameters."""

    # TRLC-LINKS: REQ-FW-221
    def __init__(self, source, out):
        self.file, self.controls = module_check.build(source, out), []
        self.walk(json.loads(source.with_suffix(".ui.json").read_text())["ui"])
        self.takes = next(k for k, c in enumerate(self.controls)
                          if any("resource" in m for m in c["meta"]))
        data = self.file.read_bytes()
        head = struct.unpack_from("<16I", data, data.index(b"1XHO"))
        self.data, self.state = sum(head[DATA:DATA + 2]), head[STATE]
        self.n_in, self.n_out = head[N_IN:N_IN + 2]

    # TRLC-LINKS: REQ-FW-221
    def walk(self, items):
        for item in items:
            if "items" in item:
                self.walk(item["items"])
            else:
                self.controls.append(item)

    # TRLC-LINKS: REQ-FW-221
    def node(self, slot):
        """The line of a node; only the last slot is heard."""
        first = "linkout0" if slot == LAST else f"g{slot}"
        outs = [first] + [f"g{slot + 20}"] * (self.n_out - 1)
        return f"{START} 1 node {slot} m{MODULE} 0 0 in={','.join(['in7'] * self.n_in)} out={','.join(outs)}\n"

    # TRLC-LINKS: REQ-FW-221
    def longest(self, slot, dsp, t):
        """The line that sets the length of a node's response to its end, if it has that control."""
        return "".join(f"{t} {dsp} param {slot} {k} {c['max']}\n"
                       for k, c in enumerate(self.controls) if c["label"] == LENGTH)

    # TRLC-LINKS: REQ-FW-221, REQ-FW-222
    def most_at_once(self):
        """So many of it, each with a response, have room in the internal memory of a DSP, up to the limit."""
        words = (engine_cost.limit_of("internal_words") - self.data) // self.state
        return min(words, engine_cost.limit_of("ir_nodes"))

    # TRLC-LINKS: REQ-FW-221
    def moves(self):
        """The controls beside the item go from end to end, one a millisecond; Length is at its end."""
        others = [k for k, c in enumerate(self.controls) if k != self.takes and c["label"] != LENGTH]
        lines = [self.longest(LAST, 1, START)]
        for t in range(MOVING, END):
            k = others[t % len(others)]
            end = self.controls[k][("min", "max")[t // len(others) % 2]]
            lines.append(f"{t} 1 param {LAST} {k} {end} 20\n")
        return "".join(lines)


# TRLC-LINKS: REQ-FW-221
def scene(sound, item, nodes=((LAST, ITEM),)):
    """Nodes of the sound by their slots, with the item that each chooses (0: none), and the item in
    memory."""
    kind, words = item
    chosen = (f"{START} 1 param {slot} {sound.takes} {of}\n" for slot, of in nodes)
    return SCRIPT.format(module=MODULE, file=sound.file, item=ITEM, kind=kind, words=words, start=START,
                         nodes="".join(sound.node(slot) for slot, _ in nodes), chosen="".join(chosen))


# TRLC-LINKS: REQ-FW-221
def play(run, text, *options):
    """Runs a scene; (what is heard, the load peak of DSP 1 in each report in cycles)."""
    script, wav, log = (run.with_suffix(e) for e in (".txt", ".in.wav", ".log"))
    script.write_text(text)
    module_check.write(wav, [0.5 * math.sin(0.05 * k) for k in range(END * MS)])
    told = module_check.must(RENDER, "--ldr", IMAGE, "--script", script, "--in", f"dsp1:13:7={wav}",
                             "--out", f"dsp2:18={run}.wav:6,7", "--time", f"{END}ms",
                             "--log", log, *options)
    for good in ("refused messages 0", "overruns 0"):
        if told.count(good) != 2:
            sys.exit(f"{run.name}: a DSP does not say '{good}':\n{told}")
    heard = module_check.read(run.with_suffix(".wav"))
    if max(map(abs, heard[-100 * MS:])) < 0.01:
        sys.exit(f"{run.name}: silent at the end")
    return heard, [peak for dsp, peak, *_ in engine_cost.loads(log) if dsp == "dsp1"]


# TRLC-LINKS: REQ-FW-221
def shape(words):
    """The key of a shape in limits.toml: its description, with the head scale (a weight) as 0."""
    return f"wavenet_{zlib.crc32(words[:4] + bytes(4) + words[8:]):08x}"


# TRLC-LINKS: REQ-FW-221
def kernels():
    """The shapes that the engine has kernels for."""
    found = set()
    for image in KERNELS.glob("nam_*_img.inc"):
        numbers = re.search(r"_arch\[\d+\] = \{([^}]*)\}", image.read_text())[1].split(",")
        found.add(shape(struct.pack(f"<{len(numbers)}I", *(int(n, 0) for n in numbers))))
    return found


# TRLC-LINKS: REQ-FW-221
def models(out):
    """{key: item} with one of the repository's models of each shape."""
    found = {}
    for nam in sorted(MODELS.glob("*.nam")):
        item = out / f"{nam.stem}.ohm"
        module_check.must(SOUNDCONV, "model", nam, "-o", item, "--licence", "GPL-3.0-or-later")
        data = item.read_bytes()
        at, size = struct.unpack_from("<II", data, data.index(b"ARCH") + 4)
        found[shape(data[at:at + size])] = (RES_MODEL, item)
    return found


# TRLC-LINKS: REQ-FW-216
def played_models(out):
    """The items of the shapes that the engine has kernels for, the smallest first."""
    shapes = kernels()
    return sorted((item for shape, item in models(out).items() if shape in shapes),
                  key=lambda item: item[1].stat().st_size)


# TRLC-LINKS: REQ-FW-221
def responses(out):
    """{key: item} with a decaying noise of each length, as the host sends it: floats."""
    found = {}
    for n in LENGTHS:
        noise = random.Random(n)
        x = [noise.uniform(-0.5, 0.5) * math.exp(-6 * k / n) for k in range(n)]
        file = out / f"response_{n}.f32"
        file.write_bytes(array.array("f", x).tobytes())
        found[f"ir_{n}"] = (RES_IR, file)
    return found


# TRLC-LINKS: REQ-FW-221
def added(out, sound, items):
    """{key: the cycles that each item adds to the sound}."""
    name = sound.file.stem
    nothing = scene(sound, next(iter(items.values())), [(LAST, 0)])
    heard, empty = play(out / f"nothing_{name}", nothing + sound.moves(), NO_WAITS)
    cost, others = {}, [heard]
    for key, item in items.items():
        heard, full = play(out / f"{key}_{name}", scene(sound, item) + sound.moves(), NO_WAITS)
        if any(heard[-100 * MS:] == other[-100 * MS:] for other in others):
            sys.exit(f"{name}, {key}: sounds like another item, or like none")
        others.append(heard)
        cost[key] = max(a - b for a, b in list(zip(full, empty, strict=True))[START // REPORT:])
        print(f"{name}, {key}: {cost[key]:+.0f} cycles", flush=True)
    return cost


# TRLC-LINKS: REQ-FW-221
def players(out):
    """The C modules of the library that play an impulse response."""
    takes = re.compile(r'"resource"\s*:\s*"ir"')
    found = (ui.with_name(ui.name.replace(".ui.json", ".c")) for ui in sorted(LIBRARY.glob("*/*.ui.json"))
             if takes.search(ui.read_text()))
    return [Sound(source, out) for source in found]


# TRLC-LINKS: REQ-FW-222
def accelerator_holds(out, sound, item):
    """As many responses as may play on a DSP: the last one sounds as if it played alone."""
    most = engine_cost.limit_of("ir_nodes")
    alone, one = play(out / "one_response", scene(sound, item))
    crowd, all_ = play(out / "all_responses", scene(sound, item, [(LAST - k, ITEM) for k in range(most)]))
    print(f"longest block of the DSP: {max(one):.0f} cycles with one, {max(all_):.0f} with {most}")
    print(f"ir_nodes: {most} at once {'sound as one alone' if crowd == alone else 'TOO MUCH'}", flush=True)
    return crowd == alone and max(map(abs, alone)) > 0.01


# TRLC-LINKS: REQ-FW-221
def waits_hold(out, sound, item):
    """What the wait for the accelerator adds to the longest block, with one response, two and as many as may play."""
    name, good = sound.file.stem, True
    sent = "".join(f"{t} 1 resource {OTHER} {item[0]} {item[1]}\n" for t in range(MOVING, END, SENDING))
    for n in sorted({min(n, sound.most_at_once()) for n in (1, 2, engine_cost.limit_of("ir_nodes"))}):
        text = scene(sound, item, [(LAST - k, ITEM) for k in range(n)]) + sound.moves() + sent
        runs = (play(out / f"{key}_{n}_{name}", text, *options)[1][START // REPORT:]
                for key, options in (("waits", ()), ("no_waits", (NO_WAITS,))))
        longer = max(a - b for a, b in zip(*runs, strict=True))
        most = n * engine_cost.limit_of("ir_wait")
        good = good and 0 < longer <= most
        print(f"{name}, {n} at once: the wait adds {longer:.0f} cycles, limit {most}", flush=True)
    return good


# TRLC-LINKS: REQ-FW-221, REQ-FW-222
def main(out):
    out.mkdir(parents=True, exist_ok=True)
    shapes = set(re.findall(r"^(wavenet_[0-9a-f]+) = ", engine_cost.LIMITS.read_text(), re.M))
    if shapes != kernels():
        sys.exit(f"limits.toml lists {sorted(shapes)}, the engine has kernels for {sorted(kernels())}")
    own, irs = models(out), responses(out)
    cost = added(out, Sound(CAPTURE, out), {key: own[key] for key in sorted(shapes)})
    played = players(out)
    cost["ir"] = max(c for sound in played for c in added(out, sound, irs).values())
    held = [engine_cost.within(key, cycles) for key, cycles in cost.items()]
    held.append(accelerator_holds(out, Sound(CABINET, out), irs["ir_1920"]))
    held += [waits_hold(out, sound, irs["ir_144000"]) for sound in played]
    return 0 if all(held) else 1


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    sys.exit(main(Path(sys.argv[1]).resolve()))
