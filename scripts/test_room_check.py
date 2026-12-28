# SPDX-License-Identifier: GPL-3.0-or-later
# ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
"""Tests of dsp/tools/room_check.py with the list of blocks of a linker map."""

import contextlib
import io
import re
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "dsp/tools"))
import room_check as room

DSP = Path(__file__).resolve().parents[1] / "dsp"

# 1 000 words of CODE2 are free; the other regions have more
BLOCKS = """BLOCK1   size     98304 used     95720 free      2584  = 861 pm48 / 1292 nw32 words
    free pm48 0x0093000 .. 0x0093fff     12288 units  CODE
    free pm48 0x00b2418 .. 0x00b27ff      3000 units  CODE2
    free nw32 0x00bb000 .. 0x00bdff7     24560 units  DATA
"""


class Room(unittest.TestCase):
    # TRLC-LINKS: REQ-FW-475
    def run_with(self, text):
        """The status and what the check writes to the error output."""
        told = io.StringIO()
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "engine.map"
            path.write_text(text)
            with contextlib.redirect_stderr(told), contextlib.redirect_stdout(io.StringIO()):
                status = room.main(["room_check.py", str(path), "1000"])
        return status, told.getvalue()

    # TRLC-LINKS: REQ-FW-475
    def test_an_image_that_leaves_the_words_free_passes(self):
        self.assertEqual(self.run_with(BLOCKS), (0, ""))

    # TRLC-LINKS: REQ-FW-475
    def test_an_image_one_word_too_large_is_refused_with_both_numbers(self):
        status, told = self.run_with(BLOCKS.replace("b2418", "b2419"))
        self.assertEqual(status, 1)
        self.assertIn("999 words free, 1000 are to stay free", told)

    # TRLC-LINKS: REQ-FW-475
    def test_a_map_from_which_the_room_cannot_be_read_is_refused(self):
        for text in ("", re.sub(r".* CODE2\n", "", BLOCKS), BLOCKS.replace("units", "words")):
            status, told = self.run_with(text)
            self.assertEqual(status, 1, text)
            self.assertIn(" 0 words free", told)

    # TRLC-LINKS: REQ-FW-475
    def test_the_build_of_the_image_keeps_a_thousand_words(self):
        self.assertIn('room_check.py" "$OUT/engine.map" 1000\n', (DSP / "build.sh").read_text())


if __name__ == "__main__":
    unittest.main()
