#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
"""Checks that each image carries the mark of a program of this project (REQ-FW-344).

usage: own_mark.py IMAGE...
"""
import sys
from pathlib import Path

MARK = b"open-helixlt:"


# TRLC-LINKS: REQ-FW-344
def main(images):
    if not images:
        sys.exit("own_mark.py: no image given")
    without = [i for i in images if MARK not in Path(i).read_bytes()]
    if without:
        sys.exit(f"own_mark.py: without the mark {MARK.decode()}: {', '.join(without)}")


if __name__ == "__main__":
    main(sys.argv[1:])
