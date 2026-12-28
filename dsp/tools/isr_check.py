#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
"""Whether an interrupt handler leaves alone what the dispatcher does not save (run by build.sh).

The dispatcher of engine/hw_crt0.s keeps R0 to R15, PX and what compiled code may change, but not USTAT1 to 4,
the B registers, the registers of the second unit (S), the sticky flags and the sets that MODE1 swaps. A handler
that used one of them would change a number of the sound that it interrupts. This follows every handler that the
program installs, and the one that the link's vector enters directly, instruction by instruction through the
finished image. It fails if one of them, or anything it calls, touches such a register, or calls through
a pointer, for then nobody knows what runs. It also fails if it finds no handler: then it has checked nothing.

usage: isr_check.py DISASSEMBLY  (sharc-objdump -d engine.elf)
"""

import re
import sys
from pathlib import Path

LINE = re.compile(r"^ *([0-9a-f]+): +[0-9A-F]+ +(.*?);? *(?://.*)?$", re.M)
LABEL = re.compile(r"^([0-9a-f]+) <(\w+)>:", re.M)
INSTALL, DIRECT = "_sharc_install_isr", "_spi_fast_isr"
UNSAVED = re.compile(r"\b(?:S[F]?\d+|B\d+|MS\d?[FB]|STKY\w*|USTAT\d*|MODE[12]|BITREV)\b")
# leaves the modes of the interrupted code; POP STS brings them back
ENTRY = "BIT CLR MODE1 0xE0A4FF"
BRANCH = re.compile(r"\b(JUMP|CJUMP|CALL|RTS|RTI)\b *(.*)")
TARGET = re.compile(r"0x([0-9A-F]+)\b")
RETURN = "(M14, I12)"
SET = re.compile(r"\b([RI]\d+) = (0x[0-9A-F]+|[RI]\d+)\b")


# TRLC-LINKS: REQ-FW-366
def argument(code, call):
    """The second argument of the call at this address, R8, when it is a number set shortly before."""
    known = {}
    for at in range(call - 16, call):
        for register, value in SET.findall(code.get(at, "")):
            known[register] = known.get(value, value)
    value = known.get("R8", "")
    return int(value, 16) if value.startswith("0x") else None


# TRLC-LINKS: REQ-FW-366
def handlers(code, labels):
    """Addresses of all handlers; None stands for one that cannot be told."""
    names = {name: at for at, name in labels.items()}
    install = f"CJUMP 0x{names.get(INSTALL, 0):X} "
    calls = [at for at, text in code.items() if install in text]
    return [names.get(DIRECT), *(argument(code, at) for at in calls)]


# TRLC-LINKS: REQ-FW-366
def along(at, text):
    """The addresses that run together from this one on: a delayed branch takes the next two along."""
    return [at, at + 1, at + 2] if BRANCH.search(text) and "(DB)" in text else [at]


# TRLC-LINKS: REQ-FW-366
def touches(text):
    """Whether an instruction uses what the dispatcher does not save; no instruction at all counts as well."""
    return not text or (UNSAVED.search(text) is not None and text != ENTRY)


# TRLC-LINKS: REQ-FW-366
def onward(at, text):
    """Where the program goes on after the instruction at this address; None: nobody knows."""
    found = BRANCH.search(text)
    if not found:
        return [at + 1]
    kind, where = found.groups()
    stays = text.startswith("IF ") or kind in ("CJUMP", "CALL")
    after = [at + 1] if stays else []
    if kind in ("RTS", "RTI") or where.startswith(RETURN):
        return after
    target = TARGET.match(where)
    return [int(target[1], 16), *after] if target else None


# TRLC-LINKS: REQ-FW-366
def faults(code, start):
    """What is wrong with the handler that starts there, and with what it calls: addresses and texts."""
    todo, seen, wrong = [start], set(), {}
    while todo:
        at = todo.pop()
        if at in seen:
            continue
        seen.add(at)
        text = code.get(at, "")
        wrong |= {a: code.get(a, "no instruction") for a in along(at, text) if touches(code.get(a, ""))}
        following = onward(at, text) if text else []
        if following is None:
            wrong[at] = text
        todo += following or []
    return wrong


# TRLC-LINKS: REQ-FW-366
def where(labels, at):
    """The function that holds this address."""
    return labels.get(max((a for a in labels if a <= at), default=None), "?")


# TRLC-LINKS: REQ-FW-366
def check(listing):
    """What is wrong with the handlers of this image, one line each."""
    code = {int(at, 16): text for at, text in LINE.findall(listing)}
    labels = {int(at, 16): name for at, name in LABEL.findall(listing)}
    starts = handlers(code, labels)
    if len(starts) < 2 or None in starts:
        return ["the handlers of the interrupts are not to be found: nothing was checked"]
    wrong = {at: text for start in starts for at, text in faults(code, start).items()}
    return [f"{where(labels, at)}, {at:x}: {text}" for at, text in sorted(wrong.items())]


# TRLC-LINKS: REQ-FW-366
def main(path):
    lines = check(Path(path).read_text())
    for line in lines:
        print(f"isr_check: {line}", file=sys.stderr)
    return 1 if lines else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1]))
