# SPDX-License-Identifier: GPL-3.0-or-later
# ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
"""Tests of dsp/tools/read_order_check.py on short pieces of assembly."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "dsp" / "tools"))
import read_order_check as check

COUNT = "\tR2 = DM(_spi_dma_rx_done);"
DIRECT = "\tR4 = DM(0x1080);"
THROUGH = ["\tI4 = 0x1080;", "\tR4 = DM(0, I4);"]


class Order(unittest.TestCase):
    # TRLC-LINKS: REQ-FW-348
    def test_the_address_between_two_counts_is_right_in_both_forms(self):
        for address in ([DIRECT], THROUGH):
            self.assertIsNone(check.fault("_spi_dma_snap", [COUNT, *address, COUNT]))

    # TRLC-LINKS: REQ-FW-348
    def test_swapped_or_missing_reads_are_faults_in_both_forms(self):
        for address in ([DIRECT], THROUGH):
            self.assertIn("count, count, address", check.fault("_spi_dma_snap", [COUNT, COUNT, *address]))
            self.assertIn("address, count", check.fault("_spi_dma_snap", [*address, COUNT]))

    # TRLC-LINKS: REQ-FW-348
    def test_another_register_of_the_chip_is_not_the_address(self):
        self.assertEqual(check.reads([COUNT, "\tR4 = DM(0x1081);", "\tDM(0x1080) = R4;", COUNT]), ["count", "count"])


if __name__ == "__main__":
    unittest.main()
