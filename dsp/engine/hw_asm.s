// SPDX-License-Identifier: GPL-3.0-or-later
// Small hardware helpers for hw_main.c (sharc-cc ABI, open-sharc-toolchain docs/abi.md).
#include "board_dsp.h"

.section .text
.global _ready_init
.global _ready_assert
.global _hw_idle

// Ready line (spec 03 §2: active low after boot): make its FLAG pin and FLAG2, whose purpose is
// unknown (board_dsp.h), outputs driving high. FLAG2 stays so.
// (PGR Table A-5: FLGn value, FLGnO output select; 4-90: value and select not in one bit
// operation, so first the values, then the selects with the values once more.) Nothing is read back:
// while FLGnO = 0 a read of FLAGS gives the level of the pin in FLGn, and a line that the board or the
// boot holds low would then be driven low here, long before the link is set up; the host starts
// clocking a fixed time after it sees FLAG3 go low. All other flags stay inputs.
_ready_init:
    r0 = HIGH_FLAGS_VALUE;
    flags = r0;
    r1 = HIGH_FLAGS_OUTPUT;
    r0 = r0 or r1;
    flags = r0;
    i12 = dm(m7, i6);
    jump (m14, i12) (db);
    nop;
    rframe;

_ready_assert:
    bit clr flags READY_FLAG_VALUE;
    i12 = dm(m7, i6);
    jump (m14, i12) (db);
    nop;
    rframe;

// Wait for the next interrupt (PGR: IDLE halts the core until an unmasked interrupt).
_hw_idle:
    idle;
    i12 = dm(m7, i6);
    jump (m14, i12) (db);
    nop;
    rframe;
