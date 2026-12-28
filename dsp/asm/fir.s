// SPDX-License-Identifier: GPL-3.0-or-later
// _fir_f_run(fir_f *f /* R4 */, const float *x /* R8 */, float *y /* R12 */): the SHARC
// version of lib/fir.c (struct layout in block.h).
//
// sharc-cc ABI (open-sharc-toolchain docs/abi.md): R0-R2, R4, R8, R12, I4, I12, I13, M4, M12
// are caller-saved; the callee-saved registers used here are pushed below the frame
// (I6-2 ...). Constant modify registers M6 = 1, M7 = -1, M14 = 1.
// Inner loop: F12 = F0*F4, F8 = F8+F12 with a DM (history, descending) and a PM
// (coefficients, ascending) fetch in one instruction (PGR multifunction compute + dual
// move); the loop is software-pipelined two deep, so it fetches two words past both ends.

    .section .text;
    .global _fir_f_run;
_fir_f_run:
    R2 = I0;
    DM(I7, M7) = R2;
    R2 = I1;
    DM(I7, M7) = R2;
    R2 = I2;
    DM(I7, M7) = R2;
    R2 = I3;
    DM(I7, M7) = R2;
    R2 = I5;
    DM(I7, M7) = R2;
    DM(I7, M7) = I8;
    DM(I7, M7) = I9;
    R2 = M0;
    DM(I7, M7) = R2;
    DM(I7, M7) = R3;
    DM(I7, M7) = R5;

    I0 = R4;
    I8 = DM(0, I0);          // h
    R5 = DM(1, I0);          // hist
    R2 = DM(2, I0);          // taps
    R1 = DM(3, I0);          // n
    R0 = 2;
    R5 = R5 + R0;            // b = hist + FIR_PAD
    I1 = R5;                 // b
    R3 = R5 + R2;
    R0 = 1;
    R3 = R3 - R0;            // b + taps - 1: newest-of-old position + 1 = first new sample
    I5 = R3;                 // newest sample of output 0
    I2 = R3;                 // write pointer of the new block
    I4 = R8;                 // x
    I3 = R12;                // y
    R2 = R2 - R0;            // taps - 1 (inner loop count)

    // append the new block
    LCNTR = R1, DO .Lfir_in UNTIL LCE;
    F0 = DM(I4, M6);
    NOP;
.Lfir_in:
    DM(I2, M6) = F0;

    // outputs
    LCNTR = R1, DO .Lfir_out UNTIL LCE;
    I0 = I5;
    I9 = I8;
    R8 = R8 - R8;
    F0 = DM(I0, M7), F4 = PM(I9, M14);
    F12 = F0 * F4, F0 = DM(I0, M7), F4 = PM(I9, M14);
    LCNTR = R2, DO .Lfir_tap UNTIL LCE;
.Lfir_tap:
    F12 = F0 * F4, F8 = F8 + F12, F0 = DM(I0, M7), F4 = PM(I9, M14);
    F8 = F8 + F12;
    DM(I3, M6) = F8;
.Lfir_out:
    MODIFY(I5, M6);

    // keep the last taps - 1 samples: b[k] = b[k + n]
    I0 = I1;
    M0 = R1;
    I2 = I1;
    MODIFY(I2, M0);
    R2 = PASS R2;
    IF EQ JUMP .Lfir_done;
    LCNTR = R2, DO .Lfir_sh UNTIL LCE;
    F0 = DM(I2, M6);
    NOP;
.Lfir_sh:
    DM(I0, M6) = F0;
.Lfir_done:
    I12 = DM(-1, I6);
    R2 = DM(-2, I6);
    I0 = R2;
    R2 = DM(-3, I6);
    I1 = R2;
    R2 = DM(-4, I6);
    I2 = R2;
    R2 = DM(-5, I6);
    I3 = R2;
    R2 = DM(-6, I6);
    I5 = R2;
    I8 = DM(-7, I6);
    I9 = DM(-8, I6);
    R2 = DM(-9, I6);
    M0 = R2;
    R3 = DM(-10, I6);
    R5 = DM(-11, I6);
    JUMP (M14, I12) (DB);
    NOP;
    RFRAME;
