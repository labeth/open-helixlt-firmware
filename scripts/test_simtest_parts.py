# SPDX-License-Identifier: GPL-3.0-or-later
# ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
"""Tests of the division of the simulator scenarios (simtest_parts.py)."""

import contextlib
import io
import os
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import simtest_parts as parts


# TRLC-LINKS: REQ-FW-024
def names(part):
    return [s.name for group in part for s in group]


class Division(unittest.TestCase):
    # TRLC-LINKS: REQ-FW-024
    def test_each_scenario_is_in_exactly_one_part(self):
        found = parts.scenarios()
        self.assertGreater(len(found), 20)
        for n in (1, 3, 4, 7):
            divided = [name for part in parts.divide(found, n) for name in names(part)]
            self.assertEqual(sorted(divided), sorted(found))

    # TRLC-LINKS: REQ-FW-024
    def test_only_what_needs_the_panels_firmware_is_left_out(self):
        self.assertEqual({p.stem for p in parts.SIM.glob("*.txt")} - set(parts.scenarios()), {"panel"})

    # TRLC-LINKS: REQ-FW-024
    def test_a_scenario_follows_the_one_whose_image_it_starts_from(self):
        texts = {"c": "#! time 1s\n#! emmc-from b", "a": "#! time 2s", "b": "#! time 90s\n#! emmc-from a", "d": "#! time 3s"}
        found = {n: parts.read(n, t) for n, t in texts.items()}
        together = next(p for p in parts.divide(found, 2) if "a" in names(p))
        self.assertEqual(set(names(together)), {"a", "b", "c"})
        self.assertEqual(names(together)[0], "a")

    # TRLC-LINKS: REQ-FW-024
    def test_the_program_is_taken_from_where_cargo_builds(self):
        with tempfile.TemporaryDirectory() as work, mock.patch.dict(os.environ, {"CARGO_TARGET_DIR": work}):
            program = Path(work) / "debug/ohfw-xtask"
            program.parent.mkdir()
            program.write_text('#!/bin/sh\n[ "$*" = "simtest --complete a" ]\n')
            program.chmod(0o755)
            told = io.StringIO()
            with contextlib.redirect_stdout(told):
                passed = [parts.run_group([parts.read(name, "")], {}, Path(work)) for name in "ab"]
        self.assertEqual((passed, told.getvalue().split("\n")[:2]), ([True, False], ["passed: a", "FAILED: b"]))

    # TRLC-LINKS: REQ-FW-024
    def test_the_lines_of_a_scenario_are_read(self):
        s = parts.read("x", "#! time 5.4s\n#! needs dsp lost-link\n#! needs sounds\n0s press 1\n")
        self.assertEqual((s.seconds, s.needs, s.engine, s.after), (5.4, {"dsp", "sounds"}, "lost-link", None))

    # TRLC-LINKS: REQ-FW-024
    def test_what_a_scenario_with_an_engine_uploads_waits_in_a_folder_of_its_own(self):
        texts = [p.read_text() for p in parts.SIM.glob("*.txt")]
        lines = [line for t in texts if "#! needs sounds" in t for line in t.splitlines()]
        strangers = {Path(name).stem.replace("_", "-") for name in parts.STRANGERS}
        self.assertEqual({line.split()[3] for line in lines if " editor upload " in line}, parts.UPLOADS | strangers)

    # TRLC-LINKS: REQ-FW-024
    def test_no_part_is_much_dearer_than_the_mean(self):
        costs = [sum(map(parts.cost, p)) for p in parts.divide(parts.scenarios(), 4)]
        self.assertLess(max(costs), 1.25 * sum(costs) / 4)


class Check(unittest.TestCase):
    # TRLC-LINKS: REQ-FW-024
    def found(self, *reports, n=2):
        """The faults for parts with these reports; an empty one stands for a part without a report."""
        with tempfile.TemporaryDirectory() as folder:
            folders = []
            for i, text in enumerate(reports):
                folders.append(Path(folder) / str(i))
                (folders[-1] / "smoke/sim").mkdir(parents=True)
                if text:
                    (folders[-1] / "smoke/sim/report.txt").write_text(text)
            return parts.faults({"smoke", "tour"}, folders, n)

    # TRLC-LINKS: REQ-FW-024
    def test_a_complete_run_has_no_faults(self):
        self.assertEqual(self.found("smoke: PASS (1 expectations, 9 s wall)\n", "tour: PASS (2 expectations, 9 s wall)\n"), [])

    # TRLC-LINKS: REQ-FW-024
    def test_what_is_not_complete_is_named(self):
        smoke, tour = "smoke: PASS (1 expectations, 9 s wall)\n", "tour: PASS (2 expectations, 9 s wall)\n"
        cases = {
            "tour: passed in no part": (smoke, "tour: FAIL (2 expectations, 9 s wall)\n"),
            "tour: passed 2 times": (smoke + tour, tour),
            "gone: is no scenario of this commit": (smoke + tour, "gone: PASS (1 expectations, 9 s wall)\n"),
            "1 folders of reports, not 2": (smoke + tour,),
            "no report": (smoke + tour, ""),
        }
        for fault, reports in cases.items():
            with self.subTest(fault):
                found = self.found(*reports)
                self.assertEqual(len(found), 1, found)
                self.assertIn(fault, found[0])


if __name__ == "__main__":
    unittest.main()
