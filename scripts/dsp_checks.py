#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
"""The checks of the engine on the simulated board, divided among several computers (docs/ci.md).

    scripts/dsp_checks.py list                  the parts and their checks
    scripts/dsp_checks.py run PART OUT [JOBS]   runs the checks of one part, JOBS at a time (3); logs go to OUT

`push` is the part of every push; the others together are the complete run. Needs SHARC_TOOLCHAIN_BIN, SOUNDC,
SOUNDCONV, DSP_RENDER and ENGINE_LDR (dsp/build.sh).
"""

import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

DSP = Path(__file__).resolve().parent.parent / "dsp"
PARTS = {
    "push": ("renders/link_check.sh", "tools/arrive_check.py"),
    "changes": ("tools/switch_check.py", "tools/arrive_check.py", "tools/guard_check.py", "tools/times_check.py",
                "renders/link_check.sh"),
    "costs": ("tools/item_cost.py", "tools/engine_cost.py", "renders/det_check.sh", "renders/age_check.sh",
              "renders/restarts.sh"),
    "sounds": (
        "renders/render_all.sh",
        "tools/module_check.py",
        "renders/ddr2_check.sh",
        "renders/latency.sh",
    ),
}


# TRLC-LINKS: REQ-FW-024
def run_check(check: str, out: Path) -> bool:
    """Runs one check, with a directory of its own for its files; its output goes to a log beside it."""
    name = Path(check).stem
    program = sys.executable if check.endswith(".py") else "sh"
    start = time.monotonic()
    with (out / f"{name}.log").open("w") as log:
        command = [program, check, str(out / name)]
        done = subprocess.run(command, cwd=DSP, stdout=log, stderr=subprocess.STDOUT, check=False)
    took = f"{time.monotonic() - start:.0f} s"
    print(f"{name}: {'passed' if done.returncode == 0 else 'FAILED'}, {took}", flush=True)
    if done.returncode:
        print("\n".join((out / f"{name}.log").read_text().splitlines()[-40:]), flush=True)
    return done.returncode == 0


# TRLC-LINKS: REQ-FW-024
def main(args: list[str]) -> int:
    match args:
        case ["list"]:
            print("\n".join(f"{part}: {' '.join(checks)}" for part, checks in PARTS.items()))
            return 0
        case ["run", part, out, *jobs] if part in PARTS and len(jobs) <= 1:
            folder = Path(out).resolve()
            folder.mkdir(parents=True, exist_ok=True)
            with ThreadPoolExecutor(int(jobs[0]) if jobs else 3) as pool:
                results = list(pool.map(lambda check: run_check(check, folder), PARTS[part]))
            return 0 if all(results) else 1
        case _:
            print(__doc__, file=sys.stderr)
            return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
