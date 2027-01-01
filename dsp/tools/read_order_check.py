#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
"""Whether the count of received buffers guards the DMA address in the code of the image (run by build.sh).

produced() in engine/hw_spi_dma.c reads the count, the address and the count again, and starts over when the
count changed. The compiler may put a copy of it into each caller, and has swapped the last two reads. This
looks at every function that reads the count and fails if its reads are not count, address, count, once or
several times over. It also fails if one of CALLERS has neither a copy nor a call, or is missing (the last may
be part of another): then the code has a form that this does not know.

usage: read_order_check.py ASSEMBLY
"""

import re
import sys
from pathlib import Path

COUNT = re.compile(r"= DM\(_spi_dma_rx_done\)")
SET = re.compile(r"\b(I\d+) = ([^;,]+)")
ADDRESS = "0x1080"  # IISPI
LOAD = re.compile(r"= DM\((?:0, (I\d+)|(I\d+), 0|(0x[0-9a-f]+))\)")  # through a register, or the address itself
CALL = re.compile(r"\b(?:CJUMP|CALL|JUMP) (_produced|_find_frame)\b")
CALLERS = ("_spi_dma_produced", "_spi_dma_snap", "_spi_dma_rx_pending", "_spi_dma_poll", "_find_frame")
ORDER = ["count", "address", "count"]


# TRLC-LINKS: REQ-FW-348
def functions(text):
    """(name, lines) of each function."""
    parts = re.split(r"^(_\w+):", text, flags=re.M)[1:]
    return [(name, body.splitlines()) for name, body in zip(parts[::2], parts[1::2], strict=True)]


# TRLC-LINKS: REQ-FW-348
def reads(lines):
    """What a function reads of the two, in order. Both in one instruction are one entry, which fits no order."""
    holds, found = set(), []
    for line in lines:
        loads = any("".join(place) in {*holds, ADDRESS} for place in LOAD.findall(line))
        found.append(" with ".join(["count"] * bool(COUNT.search(line)) + ["address"] * loads))
        for register, value in SET.findall(line):
            (holds.add if value.strip() == ADDRESS else holds.discard)(register)
    return [what for what in found if what]


# TRLC-LINKS: REQ-FW-348
def fault(name, lines):
    """What is wrong with this function, or None."""
    row = reads(lines)
    if "count" in " ".join(row):
        return None if row == ORDER * (len(row) // len(ORDER)) else f"{name} reads {', '.join(row)}"
    needs = name in CALLERS and not any(map(CALL.search, lines))
    return f"{name} has no copy and no call" if needs else None


# TRLC-LINKS: REQ-FW-348
def main(path):
    code = functions(Path(path).read_text())
    names = {name for name, _ in code}
    bad = [text for name, lines in code if (text := fault(name, lines))]
    bad += [f"{name} is not there" for name in CALLERS[:4] if name not in names]
    print(*(f"read_order_check: {text}" for text in bad), sep="\n", end="\n" if bad else "", file=sys.stderr)
    print(f"read_order_check: {len(code)} functions, {len(bad)} faults")
    return 1 if bad else 0


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    sys.exit(main(sys.argv[1]))
