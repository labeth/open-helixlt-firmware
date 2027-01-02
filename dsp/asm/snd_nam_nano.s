// SPDX-License-Identifier: GPL-3.0-or-later
// Generated from open-sharc-sounds sound_dsp::wavenet::generate_shared(nano, 32) + wload::load_asm + wload::reloc_asm
// (GPL-3.0-or-later; docs/third-party.md): NAM WaveNet nano kernel _wn_run(ctx, x, y) (nam/nam.c). Do not edit; regenerate.
// Function entry/exit for hand-written kernels following the sharc-cc ABI
// (open-sharc-toolchain docs/abi.md): every callee-saved register is pushed on entry, so a
// kernel may use all data, I, M (except M5-M7, M13-M15 and I6/I7) and L registers freely.
// L registers are cleared and SIMD/broadcast/circular modes restored before returning.
// ENTER sets CBUFEN (circular buffering, MODE1 bit 24, PGR A-4) whatever the caller had.
// MODE1 is saved too. A DAG1 register (I0-I5, M0-M3) is never the data of an access through
// I7/I6, DAG1 index registers themselves (PGR 6-15, 9-13): those move through R2 (scratch, and
// free on entry and exit). Cost: about 42 cycles in, 47 out, per call (amortised over a block).

#define ENTER \
    DM(I7, M7) = R3;  DM(I7, M7) = R5;  DM(I7, M7) = R6;  DM(I7, M7) = R7; \
    DM(I7, M7) = R9;  DM(I7, M7) = R10; DM(I7, M7) = R11; DM(I7, M7) = R13; \
    DM(I7, M7) = R14; DM(I7, M7) = R15; \
    R2 = I0; DM(I7, M7) = R2; R2 = I1; DM(I7, M7) = R2; \
    R2 = I2; DM(I7, M7) = R2; R2 = I3; DM(I7, M7) = R2; \
    R2 = I5; DM(I7, M7) = R2; DM(I7, M7) = I8; \
    DM(I7, M7) = I9;  DM(I7, M7) = I10; DM(I7, M7) = I11; DM(I7, M7) = I14; \
    DM(I7, M7) = I15; \
    R2 = M0; DM(I7, M7) = R2; R2 = M1; DM(I7, M7) = R2; \
    R2 = M2; DM(I7, M7) = R2; R2 = M3; DM(I7, M7) = R2; \
    DM(I7, M7) = M8;  DM(I7, M7) = M9;  DM(I7, M7) = M10; \
    DM(I7, M7) = M11; DM(I7, M7) = MODE1; \
    BIT SET MODE1 0x1000000

// MODE1 (SIMD, broadcast, circular buffering bits), L registers zero, saved registers back,
// return. The return address is loaded first, so the JUMP does not wait for it (DAG register
// load stall, PGR 4-114).
#define LEAVE \
    I12 = DM(-1, I6); \
    L0 = 0; L1 = 0; L2 = 0; L3 = 0; L4 = 0; L5 = 0; L8 = 0; L9 = 0; \
    L10 = 0; L11 = 0; L12 = 0; L13 = 0; L14 = 0; L15 = 0; \
    R3 = DM(-2, I6);  R5 = DM(-3, I6);  R6 = DM(-4, I6);  R7 = DM(-5, I6); \
    R9 = DM(-6, I6);  R10 = DM(-7, I6); R11 = DM(-8, I6); R13 = DM(-9, I6); \
    R14 = DM(-10, I6); R15 = DM(-11, I6); \
    R2 = DM(-12, I6); I0 = R2; R2 = DM(-13, I6); I1 = R2; \
    R2 = DM(-14, I6); I2 = R2; R2 = DM(-15, I6); I3 = R2; \
    R2 = DM(-16, I6); I5 = R2; I8 = DM(-17, I6); \
    I9 = DM(-18, I6); I10 = DM(-19, I6); I11 = DM(-20, I6); I14 = DM(-21, I6); \
    I15 = DM(-22, I6); \
    R2 = DM(-23, I6); M0 = R2; R2 = DM(-24, I6); M1 = R2; \
    R2 = DM(-25, I6); M2 = R2; R2 = DM(-26, I6); M3 = R2; \
    M8 = DM(-27, I6); M9 = DM(-28, I6); M10 = DM(-29, I6); \
    M11 = DM(-30, I6); MODE1 = DM(-31, I6); NOP; \
    JUMP (M14, I12) (DB); \
    NOP; \
    RFRAME

// MODE1 bits (PGR table A-2).
#define M1_PEYEN 0x200000
#define M1_BDCST9 0x400000
#define M1_BDCST1 0x800000
#define M1_CBUFEN 0x1000000

    .section .bss;
    .align 2;
    .global wn_cond;
wn_cond:
    .space 64;
    .section .bss3;
    .align 2;
    .global wn_z;
wn_z:
    .space 128;
    .section .bss;
    .align 2;
    .global wn_a;
wn_a:
    .space 128;
    .section .bss;
    .align 2;
    .global wn_y2;
wn_y2:
    .space 64;
    .section .data;
    .align 2;
    .global wn_n;
wn_n:
    .word 0;
    .section .data;
    .align 2;
    .global wn_xy;
wn_xy:
    .word 0;
    .word 0;
    .section .data;
    .align 2;
    .global wn_tanhc;
wn_tanhc:
    .word 0x3a2bb13f, 0x3c4f14e8, 0x3dd0544e, 0x3ede7752, 0x3f7ff38d, 0x3f800000, 0x40000000;
    .section .data;
    .align 2;
    .global wn_tanhf;
wn_tanhf:
    .word 0x40a00000;
    .section .bss;
    .align 2;
    .global wn_head0;
wn_head0:
    .space 128;
    .section .bss;
    .align 2;
    .global wn_out0;
    .global _wn_out0;
_wn_out0:
wn_out0:
    .space 128;
    .section .data;
    .align 2;
    .global wn_outp0;
    .global _wn_outp0;
_wn_outp0:
wn_outp0:
    .word wn_out0;
    .section .bss;
    .align 2;
    .global wn_head1;
wn_head1:
    .space 64;
    .section .bss;
    .align 2;
    .global wn_out1;
    .global _wn_out1;
_wn_out1:
wn_out1:
    .space 64;
    .section .data;
    .align 2;
    .global wn_outp1;
    .global _wn_outp1;
_wn_outp1:
wn_outp1:
    .word wn_out1;
    .section .bss;
    .align 2;
    .global wn_cur;
wn_cur:
    .space 29;
    .section .text;
    .global wn_layer0;
wn_layer0:
    // R0 = layer descriptor
    I12 = R0;
    I4 = R0;
    NOP;
    B1 = PM(0, I12);
    L1 = PM(1, I12);
    I1 = PM(2, I12);
    M0 = PM(13, I12);
    M2 = PM(10, I12);
    M3 = PM(12, I12);
    MODIFY(I1, M0);
    M0 = PM(11, I12);
    M1 = 1;
    B8 = DM(6, I4);
    L8 = DM(7, I4);
    M8 = 2;
    I3 = wn_z;
    L3 = 0;
    M4 = 2;
    I5 = wn_cond;
    R2 = DM(wn_n);
    LCNTR = R2, DO .Lconv_1 UNTIL LCE;
    F2 = DM(I5, M4);
    F8 = PM(I8, M8);
    F0 = DM(I1, M1), F4 = PM(I8, M8);
    F12 = F2 * F4, F4 = PM(I8, M8);
    F12 = F0 * F4, F8 = F8 + F12, F0 = DM(I1, M1), F4 = PM(I8, M8);
    F12 = F0 * F4, F8 = F8 + F12, F0 = DM(I1, M1), F4 = PM(I8, M8);
    F12 = F0 * F4, F8 = F8 + F12, F0 = DM(I1, M2), F4 = PM(I8, M8);
    F12 = F0 * F4, F8 = F8 + F12, F0 = DM(I1, M1), F4 = PM(I8, M8);
    F12 = F0 * F4, F8 = F8 + F12, F0 = DM(I1, M1), F4 = PM(I8, M8);
    F12 = F0 * F4, F8 = F8 + F12, F0 = DM(I1, M1), F4 = PM(I8, M8);
    F12 = F0 * F4, F8 = F8 + F12, F0 = DM(I1, M2), F4 = PM(I8, M8);
    F12 = F0 * F4, F8 = F8 + F12, F0 = DM(I1, M1), F4 = PM(I8, M8);
    F12 = F0 * F4, F8 = F8 + F12, F0 = DM(I1, M1), F4 = PM(I8, M8);
    F12 = F0 * F4, F8 = F8 + F12, F0 = DM(I1, M1), F4 = PM(I8, M8);
    F12 = F0 * F4, F8 = F8 + F12, F0 = DM(I1, M3), F4 = PM(I8, M8);
    F12 = F0 * F4, F8 = F8 + F12;
    F8 = F8 + F12;
    DM(I3, M4) = F8, F9 = PM(I8, M8);
    F0 = DM(I1, M1), F4 = PM(I8, M8);
    F13 = F2 * F4, F4 = PM(I8, M8);
    F13 = F0 * F4, F9 = F9 + F13, F0 = DM(I1, M1), F4 = PM(I8, M8);
    F13 = F0 * F4, F9 = F9 + F13, F0 = DM(I1, M1), F4 = PM(I8, M8);
    F13 = F0 * F4, F9 = F9 + F13, F0 = DM(I1, M2), F4 = PM(I8, M8);
    F13 = F0 * F4, F9 = F9 + F13, F0 = DM(I1, M1), F4 = PM(I8, M8);
    F13 = F0 * F4, F9 = F9 + F13, F0 = DM(I1, M1), F4 = PM(I8, M8);
    F13 = F0 * F4, F9 = F9 + F13, F0 = DM(I1, M1), F4 = PM(I8, M8);
    F13 = F0 * F4, F9 = F9 + F13, F0 = DM(I1, M2), F4 = PM(I8, M8);
    F13 = F0 * F4, F9 = F9 + F13, F0 = DM(I1, M1), F4 = PM(I8, M8);
    F13 = F0 * F4, F9 = F9 + F13, F0 = DM(I1, M1), F4 = PM(I8, M8);
    F13 = F0 * F4, F9 = F9 + F13, F0 = DM(I1, M1), F4 = PM(I8, M8);
    F13 = F0 * F4, F9 = F9 + F13, F0 = DM(I1, M0), F4 = PM(I8, M8);
    F13 = F0 * F4, F9 = F9 + F13;
    F9 = F9 + F13;
.Lconv_1:
    DM(I3, M4) = F9;
    M0 = PM(16, I12);
    MODIFY(I1, M0);
    I9 = I1;
    I10 = wn_z;
    I11 = wn_z;
    R2 = DM(wn_n);
    R1 = 2;
    R2 = R2 * R1 (SSI);
    I1 = wn_tanhf;
    L1 = 0;
    M1 = 1;
    F14 = DM(I1, M1);
    B1 = wn_tanhc;
    L1 = 7;
    M10 = 2;
    I0 = wn_head0;
    L0 = 0;
    M4 = 2;
    LCNTR = R2, DO .Ltanh_2 UNTIL LCE;
    F12 = PM(I10, M10), F1 = DM(I1, M1);
    F0 = CLIP F12 BY F14, F2 = DM(I1, M1);
    F4 = F0 * F0, F8 = DM(I1, M1);
    F12 = F1 * F4, F9 = DM(I1, M1);
    F13 = F2 * F4, F3 = F8 + F12, F8 = DM(I1, M1);
    F12 = F3 * F4, F2 = F9 + F13, F9 = DM(I1, M1);
    F13 = F2 * F4, F5 = F8 + F12, F8 = DM(I1, M1);
    F3 = F0 * F5, F2 = F9 + F13;
    F4 = RECIPS F2, F10 = DM(I0, M5);
    F13 = F2 * F4;
    F5 = F3 * F4, F1 = F8 - F13;
    F12 = F1 * F5;
    F10 = F10 + F12, PM(I11, M10) = F12;
.Ltanh_2:
    DM(I0, M4) = F10;
    L1 = 0;
    // flag duplicated in words 14 and 15: the SIMD load fills R0 and S0
    R0 = DM(14, I4);
    R0 = PASS R0;
    IF EQ JUMP .Lno1x1_3;
    B0 = PM(0, I12);
    L0 = PM(1, I12);
    I0 = PM(2, I12);
    B3 = PM(3, I12);
    L3 = PM(4, I12);
    I13 = DM(5, I4);
    B8 = DM(8, I4);
    L8 = DM(9, I4);
    NOP;
    I3 = PM(0, I13);
    I1 = wn_z;
    L1 = 0;
    R2 = DM(wn_n);
    M1 = 1;
    M2 = -3;
    M3 = 1;
    M8 = 2;
    M4 = 2;
    LCNTR = R2, DO .Ldense_4 UNTIL LCE;
    F8 = DM(I0, M4), F4 = PM(I8, M8);
    F8 = F8 + F4, F0 = DM(I1, M1), F4 = PM(I8, M8);
    F12 = F0 * F4, F0 = DM(I1, M1), F4 = PM(I8, M8);
    F12 = F0 * F4, F8 = F8 + F12, F0 = DM(I1, M1), F4 = PM(I8, M8);
    F12 = F0 * F4, F8 = F8 + F12, F0 = DM(I1, M2), F4 = PM(I8, M8);
    F12 = F0 * F4, F8 = F8 + F12;
    F8 = F8 + F12;
    F9 = DM(I0, M4), F4 = PM(I8, M8);
    F9 = F9 + F4, F0 = DM(I1, M1), F4 = PM(I8, M8);
    F13 = F0 * F4, F0 = DM(I1, M1), F4 = PM(I8, M8);
    F13 = F0 * F4, F9 = F9 + F13, F0 = DM(I1, M1), F4 = PM(I8, M8);
    F13 = F0 * F4, F9 = F9 + F13, F0 = DM(I1, M3), F4 = PM(I8, M8);
    F13 = F0 * F4, F9 = F9 + F13;
    F9 = F9 + F13, DM(I3, M4) = F8;
.Ldense_4:
    DM(I3, M4) = F9;
.Lno1x1_3:
    // in SISD: a SIMD store of I9 would write it to word 3 as well (PGR 2-13, 6-4)
    BIT CLR MODE1 0x200000;
    NOP;
    DM(2, I4) = I9;
    BIT SET MODE1 0x200000;
    // (takes effect after the next instruction)
    RTS;
    .global wn_layer1;
wn_layer1:
    // R0 = layer descriptor
    I12 = R0;
    I4 = R0;
    NOP;
    B1 = PM(0, I12);
    L1 = PM(1, I12);
    I1 = PM(2, I12);
    M0 = PM(13, I12);
    M2 = PM(10, I12);
    M3 = PM(12, I12);
    MODIFY(I1, M0);
    M0 = PM(11, I12);
    M1 = 1;
    B8 = DM(6, I4);
    L8 = DM(7, I4);
    M8 = 2;
    I3 = wn_z;
    L3 = 0;
    M4 = 2;
    I5 = wn_cond;
    R2 = DM(wn_n);
    LCNTR = R2, DO .Lconv_5 UNTIL LCE;
    F2 = DM(I5, M4);
    F8 = PM(I8, M8);
    F0 = DM(I1, M1), F4 = PM(I8, M8);
    F12 = F2 * F4, F4 = PM(I8, M8);
    F12 = F0 * F4, F8 = F8 + F12, F0 = DM(I1, M2), F4 = PM(I8, M8);
    F12 = F0 * F4, F8 = F8 + F12, F0 = DM(I1, M1), F4 = PM(I8, M8);
    F12 = F0 * F4, F8 = F8 + F12, F0 = DM(I1, M2), F4 = PM(I8, M8);
    F12 = F0 * F4, F8 = F8 + F12, F0 = DM(I1, M1), F4 = PM(I8, M8);
    F12 = F0 * F4, F8 = F8 + F12, F0 = DM(I1, M0), F4 = PM(I8, M8);
    F12 = F0 * F4, F8 = F8 + F12;
    F8 = F8 + F12;
.Lconv_5:
    DM(I3, M4) = F8;
    M0 = PM(16, I12);
    MODIFY(I1, M0);
    I9 = I1;
    I10 = wn_z;
    I11 = wn_z;
    R2 = DM(wn_n);
    R1 = 1;
    R2 = R2 * R1 (SSI);
    I1 = wn_tanhf;
    L1 = 0;
    M1 = 1;
    F14 = DM(I1, M1);
    B1 = wn_tanhc;
    L1 = 7;
    M10 = 2;
    I0 = wn_head1;
    L0 = 0;
    M4 = 2;
    LCNTR = R2, DO .Ltanh_6 UNTIL LCE;
    F12 = PM(I10, M10), F1 = DM(I1, M1);
    F0 = CLIP F12 BY F14, F2 = DM(I1, M1);
    F4 = F0 * F0, F8 = DM(I1, M1);
    F12 = F1 * F4, F9 = DM(I1, M1);
    F13 = F2 * F4, F3 = F8 + F12, F8 = DM(I1, M1);
    F12 = F3 * F4, F2 = F9 + F13, F9 = DM(I1, M1);
    F13 = F2 * F4, F5 = F8 + F12, F8 = DM(I1, M1);
    F3 = F0 * F5, F2 = F9 + F13;
    F4 = RECIPS F2, F10 = DM(I0, M5);
    F13 = F2 * F4;
    F5 = F3 * F4, F1 = F8 - F13;
    F12 = F1 * F5;
    F10 = F10 + F12, PM(I11, M10) = F12;
.Ltanh_6:
    DM(I0, M4) = F10;
    L1 = 0;
    // flag duplicated in words 14 and 15: the SIMD load fills R0 and S0
    R0 = DM(14, I4);
    R0 = PASS R0;
    IF EQ JUMP .Lno1x1_7;
    B0 = PM(0, I12);
    L0 = PM(1, I12);
    I0 = PM(2, I12);
    B3 = PM(3, I12);
    L3 = PM(4, I12);
    I13 = DM(5, I4);
    B8 = DM(8, I4);
    L8 = DM(9, I4);
    NOP;
    I3 = PM(0, I13);
    I1 = wn_z;
    L1 = 0;
    R2 = DM(wn_n);
    M1 = 1;
    M2 = -1;
    M3 = 1;
    M8 = 2;
    M4 = 2;
    LCNTR = R2, DO .Ldense_8 UNTIL LCE;
    F8 = DM(I0, M4), F4 = PM(I8, M8);
    F8 = F8 + F4, F0 = DM(I1, M1), F4 = PM(I8, M8);
    F12 = F0 * F4, F0 = DM(I1, M3), F4 = PM(I8, M8);
    F12 = F0 * F4, F8 = F8 + F12;
    F8 = F8 + F12;
.Ldense_8:
    DM(I3, M4) = F8;
.Lno1x1_7:
    // in SISD: a SIMD store of I9 would write it to word 3 as well (PGR 2-13, 6-4)
    BIT CLR MODE1 0x200000;
    NOP;
    DM(2, I4) = I9;
    BIT SET MODE1 0x200000;
    // (takes effect after the next instruction)
    RTS;
    .global _wn_run;
_wn_run:
    // R4 = context (frames in its last word), R8 = x, R12 = y
    ENTER;
    I0 = R4;
    I1 = wn_cur;
    LCNTR = 29, DO .Lctx_9 UNTIL LCE;
    R0 = DM(I0, M6);
.Lctx_9:
    DM(I1, M6) = R0;
    R4 = PASS R8;
    R8 = PASS R12;
    R12 = DM(wn_cur + 28);
    DM(wn_n) = R12;
    DM(wn_xy) = R4;
    DM(wn_xy + 1) = R8;
    BIT SET MODE1 0x1a00000;
    NOP;
    I1 = R4;
    L1 = 0;
    I2 = wn_cond;
    M1 = 1;
    M4 = 2;
    LCNTR = R12, DO .Lcond_10 UNTIL LCE;
    F0 = DM(I1, M1);
.Lcond_10:
    DM(I2, M4) = F0;
    // layer array 0
    L0 = 0;
    L1 = 0;
    L3 = 0;
    R2 = DM(wn_n);
    I0 = wn_head0;
    R0 = R0 - R0;
    LCNTR = R2, DO .Lzh_11 UNTIL LCE;
    DM(I0, M4) = F0;
.Lzh_11:
    DM(I0, M4) = F0;
    I1 = DM(wn_xy);
    I12 = DM(wn_cur + 4);
    NOP;
    NOP;
    B3 = PM(0, I12);
    L3 = PM(1, I12);
    I3 = PM(2, I12);
    B8 = DM(wn_cur + 0);
    L8 = DM(wn_cur + 1);
    R2 = DM(wn_n);
    M1 = 1;
    M2 = 0;
    M3 = 1;
    M8 = 2;
    M4 = 2;
    LCNTR = R2, DO .Ldense_12 UNTIL LCE;
    F8 = PM(I8, M8);
    F0 = DM(I1, M2), F4 = PM(I8, M8);
    F12 = F0 * F4;
    F8 = F8 + F12;
    DM(I3, M4) = F8, F9 = PM(I8, M8);
    F0 = DM(I1, M3), F4 = PM(I8, M8);
    F13 = F0 * F4;
    F9 = F9 + F13;
.Ldense_12:
    DM(I3, M4) = F9;
    R0 = DM(wn_cur + 4);
    CALL wn_layer0;
    R0 = DM(wn_cur + 5);
    CALL wn_layer0;
    R0 = DM(wn_cur + 6);
    CALL wn_layer0;
    R0 = DM(wn_cur + 7);
    CALL wn_layer0;
    R0 = DM(wn_cur + 8);
    CALL wn_layer0;
    R0 = DM(wn_cur + 9);
    CALL wn_layer0;
    R0 = DM(wn_cur + 10);
    CALL wn_layer0;
    L1 = 0;
    L3 = 0;
    I1 = wn_head0;
    I3 = wn_head1;
    B8 = DM(wn_cur + 2);
    L8 = DM(wn_cur + 3);
    R2 = DM(wn_n);
    M1 = 1;
    M2 = -3;
    M3 = 1;
    M8 = 2;
    M4 = 2;
    LCNTR = R2, DO .Ldense_13 UNTIL LCE;
    F8 = PM(I8, M8);
    F0 = DM(I1, M1), F4 = PM(I8, M8);
    F12 = F0 * F4, F0 = DM(I1, M1), F4 = PM(I8, M8);
    F12 = F0 * F4, F8 = F8 + F12, F0 = DM(I1, M1), F4 = PM(I8, M8);
    F12 = F0 * F4, F8 = F8 + F12, F0 = DM(I1, M3), F4 = PM(I8, M8);
    F12 = F0 * F4, F8 = F8 + F12;
    F8 = F8 + F12;
.Ldense_13:
    DM(I3, M4) = F8;
    // layer array 1
    L0 = 0;
    L1 = 0;
    L3 = 0;
    R2 = DM(wn_n);
    I1 = wn_out0;
    I12 = DM(wn_cur + 15);
    NOP;
    NOP;
    B3 = PM(0, I12);
    L3 = PM(1, I12);
    I3 = PM(2, I12);
    B8 = DM(wn_cur + 11);
    L8 = DM(wn_cur + 12);
    R2 = DM(wn_n);
    M1 = 1;
    M2 = -3;
    M3 = 1;
    M8 = 2;
    M4 = 2;
    LCNTR = R2, DO .Ldense_14 UNTIL LCE;
    F8 = PM(I8, M8);
    F0 = DM(I1, M1), F4 = PM(I8, M8);
    F12 = F0 * F4, F0 = DM(I1, M1), F4 = PM(I8, M8);
    F12 = F0 * F4, F8 = F8 + F12, F0 = DM(I1, M1), F4 = PM(I8, M8);
    F12 = F0 * F4, F8 = F8 + F12, F0 = DM(I1, M3), F4 = PM(I8, M8);
    F12 = F0 * F4, F8 = F8 + F12;
    F8 = F8 + F12;
.Ldense_14:
    DM(I3, M4) = F8;
    R0 = DM(wn_cur + 15);
    CALL wn_layer1;
    R0 = DM(wn_cur + 16);
    CALL wn_layer1;
    R0 = DM(wn_cur + 17);
    CALL wn_layer1;
    R0 = DM(wn_cur + 18);
    CALL wn_layer1;
    R0 = DM(wn_cur + 19);
    CALL wn_layer1;
    R0 = DM(wn_cur + 20);
    CALL wn_layer1;
    R0 = DM(wn_cur + 21);
    CALL wn_layer1;
    R0 = DM(wn_cur + 22);
    CALL wn_layer1;
    R0 = DM(wn_cur + 23);
    CALL wn_layer1;
    R0 = DM(wn_cur + 24);
    CALL wn_layer1;
    R0 = DM(wn_cur + 25);
    CALL wn_layer1;
    R0 = DM(wn_cur + 26);
    CALL wn_layer1;
    R0 = DM(wn_cur + 27);
    CALL wn_layer1;
    L1 = 0;
    L3 = 0;
    I1 = wn_head1;
    I3 = wn_y2;
    B8 = DM(wn_cur + 13);
    L8 = DM(wn_cur + 14);
    R2 = DM(wn_n);
    M1 = 1;
    M2 = -1;
    M3 = 1;
    M8 = 2;
    M4 = 2;
    LCNTR = R2, DO .Ldense_15 UNTIL LCE;
    F8 = PM(I8, M8);
    F0 = DM(I1, M1), F4 = PM(I8, M8);
    F12 = F0 * F4, F0 = DM(I1, M3), F4 = PM(I8, M8);
    F12 = F0 * F4, F8 = F8 + F12;
    F8 = F8 + F12;
.Ldense_15:
    DM(I3, M4) = F8;
    BIT CLR MODE1 0xa00000;
    NOP;
    L0 = 0;
    L1 = 0;
    I0 = wn_y2;
    I1 = DM(wn_xy + 1);
    M4 = 2;
    R2 = DM(wn_n);
    LCNTR = R2, DO .Lout_16 UNTIL LCE;
    F0 = DM(I0, M4);
.Lout_16:
    DM(I1, M6) = F0;
    LEAVE;
// Function entry/exit for hand-written kernels following the sharc-cc ABI
// (open-sharc-toolchain docs/abi.md): every callee-saved register is pushed on entry, so a
// kernel may use all data, I, M (except M5-M7, M13-M15 and I6/I7) and L registers freely.
// L registers are cleared and SIMD/broadcast/circular modes restored before returning.
// ENTER sets CBUFEN (circular buffering, MODE1 bit 24, PGR A-4) whatever the caller had.
// MODE1 is saved too. A DAG1 register (I0-I5, M0-M3) is never the data of an access through
// I7/I6, DAG1 index registers themselves (PGR 6-15, 9-13): those move through R2 (scratch, and
// free on entry and exit). Cost: about 42 cycles in, 47 out, per call (amortised over a block).

#define ENTER \
    DM(I7, M7) = R3;  DM(I7, M7) = R5;  DM(I7, M7) = R6;  DM(I7, M7) = R7; \
    DM(I7, M7) = R9;  DM(I7, M7) = R10; DM(I7, M7) = R11; DM(I7, M7) = R13; \
    DM(I7, M7) = R14; DM(I7, M7) = R15; \
    R2 = I0; DM(I7, M7) = R2; R2 = I1; DM(I7, M7) = R2; \
    R2 = I2; DM(I7, M7) = R2; R2 = I3; DM(I7, M7) = R2; \
    R2 = I5; DM(I7, M7) = R2; DM(I7, M7) = I8; \
    DM(I7, M7) = I9;  DM(I7, M7) = I10; DM(I7, M7) = I11; DM(I7, M7) = I14; \
    DM(I7, M7) = I15; \
    R2 = M0; DM(I7, M7) = R2; R2 = M1; DM(I7, M7) = R2; \
    R2 = M2; DM(I7, M7) = R2; R2 = M3; DM(I7, M7) = R2; \
    DM(I7, M7) = M8;  DM(I7, M7) = M9;  DM(I7, M7) = M10; \
    DM(I7, M7) = M11; DM(I7, M7) = MODE1; \
    BIT SET MODE1 0x1000000

// MODE1 (SIMD, broadcast, circular buffering bits), L registers zero, saved registers back,
// return. The return address is loaded first, so the JUMP does not wait for it (DAG register
// load stall, PGR 4-114).
#define LEAVE \
    I12 = DM(-1, I6); \
    L0 = 0; L1 = 0; L2 = 0; L3 = 0; L4 = 0; L5 = 0; L8 = 0; L9 = 0; \
    L10 = 0; L11 = 0; L12 = 0; L13 = 0; L14 = 0; L15 = 0; \
    R3 = DM(-2, I6);  R5 = DM(-3, I6);  R6 = DM(-4, I6);  R7 = DM(-5, I6); \
    R9 = DM(-6, I6);  R10 = DM(-7, I6); R11 = DM(-8, I6); R13 = DM(-9, I6); \
    R14 = DM(-10, I6); R15 = DM(-11, I6); \
    R2 = DM(-12, I6); I0 = R2; R2 = DM(-13, I6); I1 = R2; \
    R2 = DM(-14, I6); I2 = R2; R2 = DM(-15, I6); I3 = R2; \
    R2 = DM(-16, I6); I5 = R2; I8 = DM(-17, I6); \
    I9 = DM(-18, I6); I10 = DM(-19, I6); I11 = DM(-20, I6); I14 = DM(-21, I6); \
    I15 = DM(-22, I6); \
    R2 = DM(-23, I6); M0 = R2; R2 = DM(-24, I6); M1 = R2; \
    R2 = DM(-25, I6); M2 = R2; R2 = DM(-26, I6); M3 = R2; \
    M8 = DM(-27, I6); M9 = DM(-28, I6); M10 = DM(-29, I6); \
    M11 = DM(-30, I6); MODE1 = DM(-31, I6); NOP; \
    JUMP (M14, I12) (DB); \
    NOP; \
    RFRAME

// MODE1 bits (PGR table A-2).
#define M1_PEYEN 0x200000
#define M1_BDCST9 0x400000
#define M1_BDCST1 0x800000
#define M1_CBUFEN 0x1000000

    .section .text;
    .global _wl_load;
_wl_load:
    ENTER;
    I3 = R4;
    I2 = R8;
    R9 = PASS R12;
    R10 = DM(1, I6);
    // clear the regions
    R0 = DM(0, I2);
    I5 = I2;
    MODIFY(I5, 1);
    R2 = 0;
.Lwl_r:
    R1 = DM(0, I5);
    I0 = R1;
    R1 = DM(1, I5);
    R1 = PASS R1;
    IF EQ JUMP .Lwl_rn;
    LCNTR = R1, DO .Lwl_z UNTIL LCE;
.Lwl_z:
    DM(I0, M6) = R2;
.Lwl_rn:
    MODIFY(I5, 2);
    R0 = R0 - 1;
    IF NE JUMP .Lwl_r;
    // head scale
    R5 = 0x3F800000;  // 1.0
    R10 = PASS R10;
    IF LT JUMP .Lwl_h;
    R1 = R9 + R10;
    I4 = R1;
    NOP;
    F5 = DM(0, I4);
.Lwl_h:
    R11 = DM(I3, M6);
    R11 = PASS R11;
    IF EQ JUMP .Lwl_x;
.Lwl_run:
    R0 = DM(I3, M6);
    R0 = R0 + R0;
    R0 = R0 + 1;
    R1 = I2;
    R0 = R0 + R1;
    I4 = R0;
    NOP;
    R0 = DM(0, I4);
    R1 = DM(I3, M6);
    R0 = R0 + R1;
    I0 = R0;
    R13 = DM(I3, M6);
    R1 = DM(I3, M6);
    M0 = R1;
    R14 = DM(I3, M6);
    R1 = DM(I3, M6);
    R1 = R1 + R9;
    I1 = R1;
    R1 = DM(I3, M6);
    M1 = R1;
    R1 = DM(I3, M6);
    R1 = R1 + R9;
    I5 = R1;
    R1 = DM(I3, M6);
    M2 = R1;
    F4 = DM(I3, M6);
    R13 = PASS R13;
    IF EQ JUMP .Lwl_next;
    R1 = 1;
    COMP(R14, R1);
    IF EQ JUMP .Lwl_k1;
    R1 = 2;
    COMP(R14, R1);
    IF EQ JUMP .Lwl_k2;
    R1 = 3;
    COMP(R14, R1);
    IF EQ JUMP .Lwl_k3;
    LCNTR = R13, DO .Lwl_e0 UNTIL LCE;
    F0 = DM(I1, M1);
    F0 = F0 * F4;
.Lwl_e0:
    DM(I0, M0) = F0;
    JUMP .Lwl_next;
.Lwl_k1:
    LCNTR = R13, DO .Lwl_e1 UNTIL LCE;
    F0 = DM(I1, M1);
    F0 = F0 * F4;
    F0 = F0 * F5;
.Lwl_e1:
    DM(I0, M0) = F0;
    JUMP .Lwl_next;
.Lwl_k2:
    LCNTR = R13, DO .Lwl_e2 UNTIL LCE;
    F0 = DM(I1, M1);
    F1 = DM(I5, M2);
    F0 = F0 + F1;
    F0 = F0 * F4;
.Lwl_e2:
    DM(I0, M0) = F0;
    JUMP .Lwl_next;
.Lwl_k3:
    LCNTR = R13, DO .Lwl_e3 UNTIL LCE;
.Lwl_e3:
    DM(I0, M0) = F4;
.Lwl_next:
    R11 = R11 - 1;
    IF NE JUMP .Lwl_run;
.Lwl_x:
    LEAVE;
// Function entry/exit for hand-written kernels following the sharc-cc ABI
// (open-sharc-toolchain docs/abi.md): every callee-saved register is pushed on entry, so a
// kernel may use all data, I, M (except M5-M7, M13-M15 and I6/I7) and L registers freely.
// L registers are cleared and SIMD/broadcast/circular modes restored before returning.
// ENTER sets CBUFEN (circular buffering, MODE1 bit 24, PGR A-4) whatever the caller had.
// MODE1 is saved too. A DAG1 register (I0-I5, M0-M3) is never the data of an access through
// I7/I6, DAG1 index registers themselves (PGR 6-15, 9-13): those move through R2 (scratch, and
// free on entry and exit). Cost: about 42 cycles in, 47 out, per call (amortised over a block).

#define ENTER \
    DM(I7, M7) = R3;  DM(I7, M7) = R5;  DM(I7, M7) = R6;  DM(I7, M7) = R7; \
    DM(I7, M7) = R9;  DM(I7, M7) = R10; DM(I7, M7) = R11; DM(I7, M7) = R13; \
    DM(I7, M7) = R14; DM(I7, M7) = R15; \
    R2 = I0; DM(I7, M7) = R2; R2 = I1; DM(I7, M7) = R2; \
    R2 = I2; DM(I7, M7) = R2; R2 = I3; DM(I7, M7) = R2; \
    R2 = I5; DM(I7, M7) = R2; DM(I7, M7) = I8; \
    DM(I7, M7) = I9;  DM(I7, M7) = I10; DM(I7, M7) = I11; DM(I7, M7) = I14; \
    DM(I7, M7) = I15; \
    R2 = M0; DM(I7, M7) = R2; R2 = M1; DM(I7, M7) = R2; \
    R2 = M2; DM(I7, M7) = R2; R2 = M3; DM(I7, M7) = R2; \
    DM(I7, M7) = M8;  DM(I7, M7) = M9;  DM(I7, M7) = M10; \
    DM(I7, M7) = M11; DM(I7, M7) = MODE1; \
    BIT SET MODE1 0x1000000

// MODE1 (SIMD, broadcast, circular buffering bits), L registers zero, saved registers back,
// return. The return address is loaded first, so the JUMP does not wait for it (DAG register
// load stall, PGR 4-114).
#define LEAVE \
    I12 = DM(-1, I6); \
    L0 = 0; L1 = 0; L2 = 0; L3 = 0; L4 = 0; L5 = 0; L8 = 0; L9 = 0; \
    L10 = 0; L11 = 0; L12 = 0; L13 = 0; L14 = 0; L15 = 0; \
    R3 = DM(-2, I6);  R5 = DM(-3, I6);  R6 = DM(-4, I6);  R7 = DM(-5, I6); \
    R9 = DM(-6, I6);  R10 = DM(-7, I6); R11 = DM(-8, I6); R13 = DM(-9, I6); \
    R14 = DM(-10, I6); R15 = DM(-11, I6); \
    R2 = DM(-12, I6); I0 = R2; R2 = DM(-13, I6); I1 = R2; \
    R2 = DM(-14, I6); I2 = R2; R2 = DM(-15, I6); I3 = R2; \
    R2 = DM(-16, I6); I5 = R2; I8 = DM(-17, I6); \
    I9 = DM(-18, I6); I10 = DM(-19, I6); I11 = DM(-20, I6); I14 = DM(-21, I6); \
    I15 = DM(-22, I6); \
    R2 = DM(-23, I6); M0 = R2; R2 = DM(-24, I6); M1 = R2; \
    R2 = DM(-25, I6); M2 = R2; R2 = DM(-26, I6); M3 = R2; \
    M8 = DM(-27, I6); M9 = DM(-28, I6); M10 = DM(-29, I6); \
    M11 = DM(-30, I6); MODE1 = DM(-31, I6); NOP; \
    JUMP (M14, I12) (DB); \
    NOP; \
    RFRAME

// MODE1 bits (PGR table A-2).
#define M1_PEYEN 0x200000
#define M1_BDCST9 0x400000
#define M1_BDCST1 0x800000
#define M1_CBUFEN 0x1000000

    .section .text;
    .global _wl_reloc;
_wl_reloc:
    ENTER;
    I3 = R4;
    R9 = PASS R12;
    R8 = PASS R8;
    IF EQ JUMP .Lwr_x;
    R10 = 0xFFFFFF;
    LCNTR = R8, DO .Lwr_l UNTIL LCE;
    R0 = DM(I3, M6);
    R1 = LSHIFT R0 BY -24;
    R1 = R1 + R9;
    I4 = R1;
    R0 = R0 AND R10;
    R1 = DM(0, I4);
    R0 = R0 + R1;
    I0 = R0;
    R1 = DM(I3, M6);
    R1 = R1 + R9;
    I4 = R1;
    NOP;
    R1 = DM(0, I4);
    R0 = DM(0, I0);
    R0 = R0 + R1;
.Lwr_l:
    DM(0, I0) = R0;
.Lwr_x:
    LEAVE;
