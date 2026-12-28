# SPDX-License-Identifier: GPL-3.0-or-later
# ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
"""Tests of the division of the engine's checks (dsp_checks.py)."""

import contextlib
import io
import tempfile
import unittest
from pathlib import Path

import dsp_checks as checks

# run by the build of the engine image or by another check, not by themselves
WITHIN_ANOTHER = {
    "tools/stack_check.py",
    "tools/isr_check.py",
    "tools/room_check.py",
    "tools/nam_reloc_check.py",
    "tools/fade_check.py",
    "tools/ddr2_check.py",
    "tools/read_order_check.py",
    "renders/pins_check.sh",
}


class Division(unittest.TestCase):
    # TRLC-LINKS: REQ-FW-024
    def test_each_check_of_the_engine_is_in_one_part_of_the_complete_run(self):
        kinds = ("tools/*_check.py", "tools/*_cost.py", "renders/*_check.sh")
        there = {str(p.relative_to(checks.DSP)) for kind in kinds for p in checks.DSP.glob(kind)}
        there |= {"renders/latency.sh", "renders/render_all.sh", "renders/restarts.sh"}
        complete = [c for part, names in checks.PARTS.items() if part != "push" for c in names]
        self.assertEqual(sorted(complete), sorted(there - WITHIN_ANOTHER))
        self.assertLess(set(checks.PARTS["push"]), set(complete))

    # TRLC-LINKS: REQ-FW-024
    def test_a_check_within_another_is_called_there(self):
        files = ("build.sh", "renders/link_check.sh", "renders/ddr2_check.sh")
        callers = "".join((checks.DSP / f).read_text() for f in files)
        for check in WITHIN_ANOTHER:
            self.assertIn(Path(check).name, callers)


class Run(unittest.TestCase):
    # TRLC-LINKS: REQ-FW-024
    def run_with(self, *scripts):
        """The status and the text of a part with these shell scripts as its checks."""
        with tempfile.TemporaryDirectory() as folder:
            dsp, parts = checks.DSP, checks.PARTS
            names = [f"check{i}.sh" for i in range(len(scripts))]
            for name, text in zip(names, scripts, strict=True):
                (Path(folder) / name).write_text(text)
            told = io.StringIO()
            try:
                checks.DSP, checks.PARTS = Path(folder), {"part": names}
                with contextlib.redirect_stdout(told):
                    status = checks.main(["run", "part", f"{folder}/out", "2"])
            finally:
                checks.DSP, checks.PARTS = dsp, parts
        return status, told.getvalue()

    # TRLC-LINKS: REQ-FW-024
    def test_one_check_that_fails_fails_the_part_and_the_others_still_run(self):
        self.assertEqual(self.run_with("exit 0", "exit 0")[0], 0)
        status, told = self.run_with("echo too late; exit 1", "exit 0")
        self.assertEqual(status, 1)
        self.assertIn("check0: FAILED", told)
        self.assertIn("too late", told)
        self.assertIn("check1: passed", told)


if __name__ == "__main__":
    unittest.main()
