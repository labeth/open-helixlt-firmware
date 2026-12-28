#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
"""Link-time check of the room for the engine's code (run by build.sh after the link).

A mend must not fail for want of room, so words of the region CODE2 (board/engine21469.mem) stay free.
A map that names no free part of the region counts as a full one.

usage: room_check.py engine.map WORDS
"""
import re
import sys

REGION = "CODE2"
FREE = re.compile(rf"\s+free pm48 0x([0-9a-f]+) \.\. 0x([0-9a-f]+)\s+\d+ units\s+{REGION}$", re.M)


# TRLC-LINKS: REQ-FW-475
def free_words(text):
    """The words of the region that nothing uses, by the map's list of blocks."""
    return sum(int(last, 16) + 1 - int(first, 16) for first, last in FREE.findall(text))


# TRLC-LINKS: REQ-FW-475
def main(argv):
    with open(argv[1]) as f:
        free = free_words(f.read())
    needed = int(argv[2])
    if free < needed:
        print(f"room_check: {REGION} has {free} words free, {needed} are to stay free", file=sys.stderr)
        return 1
    print(f"room_check: {REGION} has {free} words free")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
