#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
"""Machine-level check of the NAM image tables against the arenas they patch.

The NAM kernels (asm/snd_nam_*.s) are placed by nam/nam.c: an arena per bank (sizes in
nam/nam_<p>_sizes.h), then `init_nz` triples {bank, offset, value} written by C and the
relocations applied by the assembly `_wl_reloc`. A relocation is two words: the first is
(bank << 24) | offset and names the word patched, bases[bank] + offset; the second indexes
the base whose address is added to it (bases: 5 arena banks, then the kernel symbols of
`<p>_syms`). Bank 0 and bank 4 have no arena (null bases). None of this is visible to the IR
analysis (the writes go through table data), so this checks every entry:

  - init_nz: bank in 1..3, offset below the bank's size;
  - relocations: the patched word inside its bank, or inside the kernel symbol (sizes from
    the assembly's `.space` / `.word` data), and the added base an existing arena or symbol.

usage: nam_reloc_check.py DSP_DIR   (checks every nam/nam_*_img.inc)
"""
import glob
import os
import re
import sys


# TRLC-LINKS: REQ-FW-015
def arrays(text):
    out = {}
    for m in re.finditer(r"(\w+)\s*\[\d*\]\s*=\s*\{([^}]*)\}", text):
        out[m.group(1)] = m.group(2)
    return out


# TRLC-LINKS: REQ-FW-015
def ints(body):
    return [int(x, 0) for x in re.findall(r"0x[0-9A-Fa-f]+|\d+", body)]


# TRLC-LINKS: REQ-FW-015
def names(body):
    return [x.strip() for x in body.split(",") if x.strip()]


# TRLC-LINKS: REQ-FW-015
def defines(text):
    return {m.group(1): int(m.group(2), 0) for m in re.finditer(r"#define\s+(\w+)\s+(0x[0-9A-Fa-f]+|\d+)", text)}


LABEL = re.compile(r"^(\w+):$")


# TRLC-LINKS: REQ-FW-015
def label_words(following):
    """Words after a label: `.space N` or `.word` lines (further labels name the same object)."""
    n = 0
    for nxt in following:
        if LABEL.match(nxt):
            continue  # another label of the same object
        sm = re.match(r"^\.space\s+(\d+)\s*;", nxt)
        if sm:
            n += int(sm.group(1))
        elif nxt.startswith(".word"):
            n += 1
        else:
            break
    return n


# TRLC-LINKS: REQ-FW-015
def symbol_sizes(asm_text):
    """Words of each data label: `.space N` or the `.word` lines after it."""
    sizes = {}
    lines = [l.split("//")[0].strip() for l in asm_text.splitlines()]
    for i, l in enumerate(lines):
        m = LABEL.match(l)
        n = label_words(lines[i + 1:]) if m else 0
        if n:
            sizes[m.group(1)] = n
    return sizes


# TRLC-LINKS: REQ-FW-015
def init_errors(init, banks):
    errs = []
    for k in range(0, len(init) - 2, 3):
        b, off = init[k], init[k + 1]
        if b not in (1, 2, 3) or off >= banks[b]:
            errs.append(f"init_nz[{k // 3}]: bank {b} offset {off} outside the bank ({banks.get(b, 0)} words)")
    return errs


# TRLC-LINKS: REQ-FW-015
def patched_error(i, w, img):
    """Error of relocation i patching word w & 0xFFFFFF through base w >> 24, or None."""
    b, off = w >> 24, w & 0xFFFFFF
    if b in (1, 2, 3):
        if off >= img.banks[b]:
            return f"reloc[{i}]: patches bank {b} offset {off}, bank has {img.banks[b]} words"
        return None
    if not 5 <= b < img.nbases:
        return f"reloc[{i}]: patches through base {b} (no arena or symbol)"
    sym = img.syms[b - 5]
    if sym not in img.sizes:
        return f"reloc[{i}]: patches symbol {sym}, its size is not known"
    if off >= img.sizes[sym]:
        return f"reloc[{i}]: patches {sym} offset {off}, it has {img.sizes[sym]} words"
    return None


# TRLC-LINKS: REQ-FW-015
def reloc_errors(relocs, img):
    errs = []
    for k in range(0, len(relocs) - 1, 2):
        w, base = relocs[k], relocs[k + 1]
        err = patched_error(k // 2, w, img)
        if err:
            errs.append(err)
        if not ((base in (1, 2, 3) and img.banks[base] > 0) or 5 <= base < img.nbases):
            errs.append(f"reloc[{k // 2}]: adds base {base} (no arena or symbol)")
    return errs


class Image:
    """What a relocation may patch: the bank sizes, the symbols and their sizes."""

    # TRLC-LINKS: REQ-FW-015
    def __init__(self, banks, syms, sizes):
        self.banks, self.syms, self.sizes = banks, syms, sizes
        self.nbases = 5 + len(syms)


# TRLC-LINKS: REQ-FW-015
def asm_sizes(dsp):
    sizes = {}
    for s in glob.glob(os.path.join(dsp, "asm", "snd_nam_*.s")):
        sizes.update(symbol_sizes(open(s).read()))
    return sizes


# TRLC-LINKS: REQ-FW-015
def check(dsp, inc):
    p = re.match(r".*/nam_(\w+)_img\.inc$", inc).group(1)
    P = p.upper()
    text = open(inc).read()
    arr = arrays(text)
    d = defines(text)
    d.update(defines(open(os.path.join(dsp, "nam", f"nam_{p}_sizes.h")).read()))
    banks = {b: d.get(f"NAM_{P}_BANK{b}_WORDS", 0) for b in range(1, 5)}
    relocs = ints(arr[f"nam_{p}_relocs"])
    init = ints(arr[f"nam_{p}_init_nz"])
    syms = names(arr[f"nam_{p}_syms"])
    sizes = asm_sizes(dsp)
    errs = []
    nrel = d[f"NAM_{P}_RELOCS"]
    if len(relocs) != 2 * nrel:
        errs.append(f"{len(relocs)} relocation words for {nrel} relocations")
    if len(init) != 3 * d[f"NAM_{P}_INIT_NZ"]:
        errs.append(f"{len(init)} init_nz words for {d[f'NAM_{P}_INIT_NZ']} triples")
    errs += init_errors(init, banks)
    errs += reloc_errors(relocs, Image(banks, syms, sizes))
    print(f"nam_reloc_check {p}: {nrel} relocations, {len(init) // 3} init_nz, banks {banks}, "
          f"symbols {[(s, sizes.get(s)) for s in syms]}: {'ok' if not errs else str(len(errs)) + ' errors'}")
    for e in errs[:40]:
        print("  " + e)
    return not errs


# TRLC-LINKS: REQ-FW-015
def main():
    dsp = sys.argv[1]
    incs = sorted(glob.glob(os.path.join(dsp, "nam", "nam_*_img.inc")))
    results = [check(dsp, i) for i in incs]  # every image checked and printed
    ok = all(results)
    sys.exit(0 if ok and incs else 1)


if __name__ == "__main__":
    main()
