// SPDX-License-Identifier: GPL-3.0-or-later
// Memory and counter helpers in assembly.
// void mem_zero(uint32_t *p, uint32_t n): n words of zero from p (engine/mem.c; the compiled
// loop costs ~9 cycles a word, which made a node with large state cost most of a block to
// add). sharc-cc ABI (open-sharc-toolchain docs/abi.md): arguments R4, R8; R0-R2, R4, R8,
// R12, I4, I12, I13 caller-saved; M6 = 1.
    .section .text;
    .global _mem_zero;
_mem_zero:
    R8 = PASS R8;
    IF EQ JUMP .Lz_done;
    I4 = R4;
    R0 = 0;
    LCNTR = R8, DO .Lz UNTIL LCE;
.Lz:
    DM(I4, M6) = R0;
.Lz_done:
    I12 = DM(M7, I6);
    JUMP (M14, I12) (DB);
    NOP;
    RFRAME;

// void mem_copy(void *dst, const void *src, uint32_t n). I0, I1 are callee-saved and
// pushed through R2: a DAG register is never the data of an access through its own DAG (PGR
// 6-15). The loop needs three instructions and a count >= 1 (n = 0 skips it).
    .global _mem_copy;
_mem_copy:
    R2 = I0;
    DM(I7, M7) = R2;
    R2 = I1;
    DM(I7, M7) = R2;
    I0 = R4;
    I1 = R8;
    R12 = PASS R12;
    IF EQ JUMP .Lcp_done;
    LCNTR = R12, DO .Lcp_end UNTIL LCE;
    R0 = DM(I1, M6);
    DM(I0, M6) = R0;
.Lcp_end:
    NOP;
.Lcp_done:
    I12 = DM(-1, I6);
    R2 = DM(-2, I6);
    I0 = R2;
    R2 = DM(-3, I6);
    I1 = R2;
    JUMP (M14, I12) (DB);
    NOP;
    RFRAME;

// uint32_t mem_sum(const uint32_t *p, uint32_t n): the sum of n words, modulo 2^32. Half a cycle a word, for it
// runs over the tables of a neural model twice in each block (nam/nam.c): pairs from an even address on, in both
// processing elements, each added two instructions after its load, or the load would hold the core up. The word before
// them and up to three behind them go one by one.
#define M1_PEYEN 0x200000       // MODE1: both processing elements (PGR table A-2)
    .global _mem_sum;
_mem_sum:
    I4 = R4;
    R0 = 0;
    S0 = R0;
    S1 = R0;
    S2 = R0;
    R1 = 0;
    R2 = 0;
    R8 = PASS R8;
    IF EQ JUMP .Ls_done;
    BTST R4 BY 0;
    IF SZ JUMP .Ls_even;
    R0 = DM(I4, M6);
    R8 = R8 - 1;
.Ls_even:
    R12 = 3;
    R4 = LSHIFT R8 BY -2;
    R8 = R8 AND R12;
    R4 = PASS R4;
    IF EQ JUMP .Ls_rest;
    M4 = 2;
    BIT SET MODE1 M1_PEYEN;
    NOP;
    LCNTR = R4, DO .Ls UNTIL LCE;
    R0 = R0 + R1, R1 = DM(I4, M4);
.Ls:
    R0 = R0 + R2, R2 = DM(I4, M4);
    R0 = R0 + R1;
    R0 = R0 + R2;
    BIT CLR MODE1 M1_PEYEN;
    NOP;
    R1 = S0;
    R0 = R0 + R1;
.Ls_rest:
    R8 = PASS R8;
    IF EQ JUMP .Ls_done;
    LCNTR = R8, DO .Lsr UNTIL LCE;
    R1 = DM(I4, M6);
.Lsr:
    R0 = R0 + R1;
.Ls_done:
    I12 = DM(M7, I6);
    JUMP (M14, I12) (DB);
    NOP;
    RFRAME;

// uint32_t hw_cycles(void): low 32 bits of the core cycle counter (PGR: EMUCLK counts every core
// clock).
    .global _hw_cycles;
_hw_cycles:
    R0 = EMUCLK;
    I12 = DM(M7, I6);
    JUMP (M14, I12) (DB);
    NOP;
    RFRAME;

// void mod_code_changed(void): new instructions were written as data (engine/module.c); what the
// instruction cache holds of the old ones goes.
    .global _mod_code_changed;
_mod_code_changed:
    FLUSH CACHE;
    NOP;
    NOP;
    I12 = DM(M7, I6);
    JUMP (M14, I12) (DB);
    NOP;
    RFRAME;
