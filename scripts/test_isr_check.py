# SPDX-License-Identifier: GPL-3.0-or-later
# ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
"""Tests of dsp/tools/isr_check.py with a small program in the form that sharc-objdump gives."""

import contextlib
import io
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "dsp/tools"))
import isr_check as isr

START = 0x100
FRAME = ("DM(I7, M7) = R2", "DM(I7, M7) = PC")
BACK = ("JUMP (M14, I12) (DB)", "RFRAME", "NOP")


# TRLC-LINKS: REQ-FW-366
def listing(**functions):
    """The listing of these functions; `{name}` in an instruction becomes the address of that function."""
    at, starts = START, {}
    for name, body in functions.items():
        starts[name] = f"0x{at:X}"
        at += len(body)
    lines, at = [], START
    for name, body in functions.items():
        lines.append(f"{at:08x} <{name}>:")
        for text in body:
            lines.append(f"  {at:5x}:  {at:012X}  {text.format(**starts)};  // <a comment on S1>")
            at += 1
    return "\n".join(lines) + "\n"


# TRLC-LINKS: REQ-FW-366
def program(*body, **others):
    """A program that installs a handler with this body before its return."""
    install = ("R8 = {_handler}", "CJUMP {_sharc_install_isr} (DB)", *FRAME, *BACK)
    fast = ("PUSH STS", isr.ENTRY, "R0 = R0 + 1", "POP STS", "RTI")
    named = {"_main": install, "_handler": (*body, *BACK), "_sharc_install_isr": BACK, "_spi_fast_isr": fast}
    return listing(**(named | others))


class Handlers(unittest.TestCase):
    # TRLC-LINKS: REQ-FW-366
    def fails(self, text, listed):
        """One line is reported, and it ends with this text."""
        lines = isr.check(listed)
        self.assertEqual(len(lines), 1, (text, lines))
        self.assertTrue(lines[0].endswith(text), (text, lines))

    # TRLC-LINKS: REQ-FW-366
    def test_what_the_dispatcher_saves_is_allowed(self):
        body = ("R0 = DM(0x10)", "R15 = R0 + R1", "I4 = 0x20", "MR0F = R1", "F8 = F1 * F4", "PX = R0", "R0 = PX", "LCNTR = R1, DO (PC, 1) UNTIL LCE")
        self.assertEqual(isr.check(program(*body)), [])

    # TRLC-LINKS: REQ-FW-366
    def test_each_register_that_is_not_saved_fails(self):
        for text in ("USTAT1 = R0", "R0 = USTAT4", "B1 = 0x20", "S0 = R1", "SF12 = R1",
                     "R0 <-> S0", "MS0F = R1", "MSF = 0", "STKYX = R0", "BIT SET MODE1 0x200000", "BIT CLR MODE1 0x200000", "MODE2 = R0",
                     "BITREV(I0, 1)"):
            with self.subTest(text):
                self.fails(text, program("NOP", text))

    # TRLC-LINKS: REQ-FW-366
    def test_the_whole_way_is_followed(self):
        bad, call = "S0 = R1", ("CJUMP {_deep} (DB)", *FRAME)
        ways = {
            "a call": program(*call, _deep=(bad, *BACK)),
            "after a call": program(*call, bad, _deep=BACK),
            "after a call of an assembly function": program("CALL {_deep}", bad, _deep=BACK),
            "what a call takes along": program("CJUMP {_deep} (DB)", "NOP", bad, _deep=BACK),
            "the first that a return takes along": program(_handler=("JUMP (M14, I12) (DB)", bad, "NOP")),
            "the second that a return takes along": program(_handler=("RTS (DB)", "NOP", bad)),
            "a call of a call": program(*call, _deep=("CALL {_deeper}", *BACK), _deeper=(bad, "RTS")),
            "a jump": program("JUMP {_deep}", _deep=(bad, *BACK)),
            "a branch": program("IF EQ JUMP {_deep}", _deep=(bad, *BACK)),
            "after a branch": program("IF EQ JUMP {_deep} (DB)", "NOP", "NOP", bad, _deep=BACK),
            "after a return on a condition": program("IF EQ RTS", bad),
            "into the next function": program(*call, _deep=("NOP",), _next=(bad, *BACK)),
            "the vector's own handler": program(_spi_fast_isr=("PUSH STS", isr.ENTRY, bad, "POP STS", "RTI")),
            "a second handler": program(_other=("R8 = {_deep}", "CJUMP {_sharc_install_isr} (DB)", *FRAME, *BACK),
                                        _deep=(bad, *BACK)),
        }
        for way, listed in ways.items():
            with self.subTest(way):
                self.fails(bad, listed)

    # TRLC-LINKS: REQ-FW-366
    def test_what_is_not_reached_does_not_count(self):
        self.assertEqual(isr.check(program(_sound=("S0 = R0", *BACK))), [])
        self.assertEqual(isr.check(program("JUMP {_deep}", "S0 = R1", _deep=BACK)), [])

    # TRLC-LINKS: REQ-FW-366
    def test_a_way_that_nobody_knows_fails(self):
        for text in ("JUMP (M13, I13) (DB)", "CALL (M13, I13)", "IF EQ JUMP (M8, I12)"):
            with self.subTest(text):
                self.fails(text, program(text, "NOP", "NOP"))
        self.fails("no instruction", program("JUMP 0x5000"))

    # TRLC-LINKS: REQ-FW-366
    def test_a_handler_by_way_of_a_copy_is_found(self):
        body = ("I13 = {_handler}", "R8 = I13", "CJUMP {_sharc_install_isr} (DB)", *FRAME, *BACK)
        self.fails("S0 = R1", program("S0 = R1", _main=body))

    # TRLC-LINKS: REQ-FW-366
    def test_nothing_found_is_no_success(self):
        unknown = ("R8 = DM(0x10)", "CJUMP {_sharc_install_isr} (DB)", *FRAME, *BACK)
        whole = program()
        cases = ("", program(_main=BACK), program(_main=unknown), whole.replace("_spi_fast_isr", "_other"),
                 whole.replace("_sharc_install_isr", "_other"))
        for listed in cases:
            self.fails("nothing was checked", listed)

    # TRLC-LINKS: REQ-FW-366
    def test_the_build_stops(self):
        for body, status in ((), 0), (("S0 = R1",), 1):
            with tempfile.NamedTemporaryFile("w") as f, contextlib.redirect_stderr(io.StringIO()) as said:
                f.write(program(*body))
                f.flush()
                self.assertEqual(isr.main(f.name), status)
            self.assertEqual("S0 = R1" in said.getvalue(), bool(status))


if __name__ == "__main__":
    unittest.main()
