#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
"""Link-time check of the DDR2 layout (run by build.sh after the link).

Every DDR2 section of the linked image (engine.map) and the two run-time arenas
(engine/board_dsp.h: the delay-line arena and the looper's arena) must be disjoint, the
sections must lie inside DDR2_NEEDED_WORDS from the start of DDR2 (the boot probe in
hw_main.c refuses to run the engine on a smaller part), and everything inside the 32 MiB the
arena sizes assume.

Units: DDR2 data addresses of 32-bit words (normal-word addresses, HWR table 4-9): one word =
4 bytes = two columns of the x16 part, so 0x400000-0x9FFFFF = 6 Mi words = 24 MiB. Code is
placed by ISA instruction address: ISA 0x200000 is data word 0x300000 and an instruction takes
1.5 words, so data = 0x300000 + (isa - 0x200000) * 3 / 2.

usage: ddr2_check.py engine.map board_dsp.h
"""
import re
import sys

DDR2_BASE = 0x200000
ASSUMED_WORDS = 32 << 18  # 32 MiB in 32-bit words


# TRLC-LINKS: REQ-FW-014
def defines(path):
    d = {}
    for m in re.finditer(r"#define\s+(\w+)\s+(0x[0-9A-Fa-f]+|\d+)u\b", open(path).read()):
        d[m.group(1)] = int(m.group(2), 0)
    return d


SECTION = re.compile(r"(\S+)\s+(nw32|pm48)\s+0x([0-9a-f]+) \.\. 0x([0-9a-f]+)\s+\d+ words .* region (\w+)")
ARENAS = (("delay arena", "EXT_ARENA"), ("message queue", "MSGQ_ARENA"), ("loop arena", "LOOP_ARENA"),
          ("resources", "RES_ARENA"))


# TRLC-LINKS: REQ-FW-014
def section_range(line):
    """(name, first word, last word + 1, "section") of a DDR2 section line of the map, or None."""
    m = SECTION.match(line)
    if not m or m.group(5) not in ("EXT", "EXTCODE"):
        return None
    name, kind, a, b = m.group(1), m.group(2), int(m.group(3), 16), int(m.group(4), 16)
    if kind == "pm48":
        lo = 0x300000 + (a - 0x200000) * 3 // 2
        hi = 0x300000 + ((b + 1 - 0x200000) * 3 + 1) // 2
    else:
        lo, hi = a, b + 1
    return (name, lo, hi, "section")


# TRLC-LINKS: REQ-FW-014
def layout(mp, h):
    """Every DDR2 range (name, first word, last word + 1, kind), sorted by address."""
    ranges = [r for r in map(section_range, open(mp)) if r]
    if not ranges:
        sys.exit(f"ddr2_check: {mp} names no section in DDR2: is its form another one?")
    for name, key in ARENAS:
        ranges.append((name, h[key + "_BASE"], h[key + "_BASE"] + h[key + "_WORDS"], "arena"))
    ranges.sort(key=lambda r: r[1])
    return ranges


# TRLC-LINKS: REQ-FW-014
def overlaps(ranges):
    return [f"{x[0]} 0x{x[1]:x}-0x{x[2] - 1:x} overlaps {y[0]} 0x{y[1]:x}-0x{y[2] - 1:x}"
            for x, y in zip(ranges, ranges[1:]) if y[1] < x[2]]


# TRLC-LINKS: REQ-FW-014
def range_bounds(r, need_end):
    bad = []
    if r[1] < DDR2_BASE:
        bad.append(f"{r[0]} below DDR2")
    if r[3] == "section" and r[2] > need_end:
        bad.append(f"{r[0]} ends at 0x{r[2]:x}, past DDR2_NEEDED_WORDS (0x{need_end:x})")
    if r[2] > DDR2_BASE + ASSUMED_WORDS:
        bad.append(f"{r[0]} ends at 0x{r[2]:x}, past the assumed 32 MiB (0x{DDR2_BASE + ASSUMED_WORDS:x})")
    return bad


# TRLC-LINKS: REQ-FW-014
def arena_ends(h, need_end):
    return [f"{what} past DDR2_NEEDED_WORDS"
            for what, key in (("delay arena", "EXT_ARENA"), ("resource arena", "RES_ARENA"),
                              ("message queue", "MSGQ_ARENA"))
            if h[key + "_BASE"] + h[key + "_WORDS"] > need_end]


# TRLC-LINKS: REQ-FW-014
def bank_geometry(hdr):
    """The bank geometry the allocator places by (include/dsp.h) against the controller set-up
    of the boot stream (board/ddr2.ext DDR2CTL0, HWR table A-17): page interleaving
    (DDR2ADDRMODE 0), x16 data, DDR2CAW columns per page, 4 or 8 banks."""
    dsp = defines(hdr.replace("engine/board_dsp.h", "include/dsp.h"))
    ext = open(hdr.replace("engine/board_dsp.h", "board/ddr2.ext")).read()
    m = re.search(r"^ddr2ctl0\s+0x([0-9A-Fa-f]+)", ext, re.M)
    c0 = int(m.group(1), 16) if m else None
    if c0 is None:
        return ["board/ddr2.ext: no ddr2ctl0"]
    bad = []
    page = (256 << ((c0 >> 5) & 7)) // 2  # 16-bit columns per page, two per word
    banks = 4 if (c0 >> 2) & 3 == 1 else 8
    if c0 >> 14 & 1:
        bad.append("DDR2CTL0 DDR2ADDRMODE = 1: the bank placement assumes page interleaving")
    if not c0 >> 16 & 1:
        bad.append("DDR2CTL0 DDR2WDTHx16 clear")
    if dsp.get("DDR2_PAGE_WORDS") != page:
        bad.append(f"DDR2_PAGE_WORDS {dsp.get('DDR2_PAGE_WORDS')} != {page} words per page of DDR2CTL0 0x{c0:x}")
    print(f"ddr2: banks: {banks} x pages of {page} words (DDR2CTL0 0x{c0:x}, page interleaving)")
    return bad


# TRLC-LINKS: REQ-FW-014
def shim_arenas(hdr, h):
    """The test shim's copies of the arenas (harness/dsp-tests/c/shim.c cannot include the
    board header): the same addresses and sizes as board_dsp.h."""
    shim = open(hdr.replace("engine/board_dsp.h", "harness/dsp-tests/c/shim.c")).read()
    bad = []
    for fn, name in (("mem_set_ext", "EXT_ARENA"), ("mem_set_loop", "LOOP_ARENA"), ("mem_set_res", "RES_ARENA")):
        want = (h[name + "_BASE"], h[name + "_WORDS"])
        got = [(int(a, 16), int(b, 16)) for a, b in re.findall(fn + r"\(\(uint32_t \*\)0x([0-9A-Fa-f]+)u, 0x([0-9A-Fa-f]+)u\)", shim)]
        if not got or any(g != want for g in got):
            bad.append(f"harness/dsp-tests/c/shim.c {fn}: {got} != board_dsp.h {name} 0x{want[0]:x}, 0x{want[1]:x}")
    return bad


# TRLC-LINKS: REQ-FW-014
def main():
    mp, hdr = sys.argv[1], sys.argv[2]
    h = defines(hdr)
    ranges = layout(mp, h)
    bad = overlaps(ranges)
    need_end = DDR2_BASE + h["DDR2_NEEDED_WORDS"]
    for r in ranges:
        bad += range_bounds(r, need_end)
    bad += arena_ends(h, need_end)
    for r in ranges:
        w = r[2] - r[1]
        print(f"ddr2: {r[0]:<12} words 0x{r[1]:07x}-0x{r[2] - 1:07x}  {w:8d} words = {w * 4 / 1048576:6.2f} MiB")
    bad += bank_geometry(hdr)
    bad += shim_arenas(hdr, h)
    if bad:
        for b in bad:
            print("ddr2_check: " + b, file=sys.stderr)
        sys.exit(1)
    print("ddr2_check: DDR2 sections and arenas disjoint, inside the layout")


if __name__ == "__main__":
    main()
