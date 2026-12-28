// SPDX-License-Identifier: GPL-3.0-or-later
// Buffer loops of the graph runtime (engine/graph.c; the C versions there are the build host's,
// with the same operation order): copy, add, gain ramp and crossfade over engine buffers. The compiled
// loops cost 6-12 cycles a word (pointers reloaded every word); these run at 1-3. sharc-cc ABI
// (open-sharc-toolchain docs/abi.md): arguments R4, R8, R12, then the stack at DM(1, I6);
// R0-R2, R4, R8, R12, I4, I12, I13, M4, M12 are caller-saved; M6 = M14 = 1. L registers stay
// 0. The return address is loaded into I12 at the end (I12 is a data pointer before that).
// Software-pipelined: in one instruction the compute reads the registers the previous accesses
// loaded and a store writes the value the previous compute produced (registers are read before
// they are written). Reads go over the DM bus (DAG1, I4), the other stream over the PM bus
// (DAG2, I12/I13); when both are in the same internal block the access pair costs one stall
// (PGR 4-110), never a wrong result. Every loop body has at least three instructions (PGR
// 4-55..4-60), so n is a multiple of 4 (DSP_BLOCK).

#define M1_PEYEN 0x200000       // MODE1: both processing elements (PGR table A-2)

    .section .text;
    .global _eng_copy;
    .global _eng_add;
    .global _eng_ramp;
    .global _eng_mix;
    .global _eng_fade;
    .global _eng_power;
    .global _eng_ramps;

// void eng_copy(float *dst, const float *src, uint32_t n)   dst[k] = src[k]; n >= 4, n % 4 == 0
_eng_copy:
    I4 = R8;
    I13 = R4;
    R12 = LSHIFT R12 BY -2;
    R12 = R12 - 1;              // loop passes after the first 4 words
    R0 = DM(I4, M6);                                            // read w0
    R0 = DM(I4, M6), PM(I13, M14) = R0;
    R0 = DM(I4, M6), PM(I13, M14) = R0;
    R0 = DM(I4, M6), PM(I13, M14) = R0;                         // store w2, read w3
    IF EQ JUMP .Lcp_tail;
    LCNTR = R12, DO .Lcp UNTIL LCE;
        R0 = DM(I4, M6), PM(I13, M14) = R0;
        R0 = DM(I4, M6), PM(I13, M14) = R0;
        R0 = DM(I4, M6), PM(I13, M14) = R0;
.Lcp:
        R0 = DM(I4, M6), PM(I13, M14) = R0;
.Lcp_tail:
    I12 = DM(M7, I6);
    PM(I13, M14) = R0;                                          // store the last word
    JUMP (M14, I12) (DB);
    NOP;
    RFRAME;

// void eng_add(float *dst, const float *src, uint32_t n)   dst[k] = dst[k] + src[k]; n a multiple of 8. Two
// instructions for two words, one in each processing element: the add of a pair with
// the reads of the next one, then its store.
_eng_add:
    I4 = R4;                    // dst, read
    I12 = R4;                   // dst, written
    I13 = R8;                   // src
    M4 = 2;
    M12 = 2;
    R12 = LSHIFT R12 BY -2;
    R12 = R12 - 1;              // loop passes, two pairs each, after the first pair
    BIT SET MODE1 M1_PEYEN;
    NOP;
    F0 = DM(I4, M4), F1 = PM(I13, M12);                         // read pair 0
    F2 = F0 + F1, F0 = DM(I4, M4), F1 = PM(I13, M12);           // add pair 0, read pair 1
    PM(I12, M12) = F2;                                          // store pair 0
    LCNTR = R12, DO .Ladd UNTIL LCE;
        F2 = F0 + F1, F0 = DM(I4, M4), F1 = PM(I13, M12);
        PM(I12, M12) = F2;
        F2 = F0 + F1, F0 = DM(I4, M4), F1 = PM(I13, M12);
.Ladd:
        PM(I12, M12) = F2;
    F2 = F0 + F1;                                               // add the last pair
    PM(I12, M12) = F2;
    BIT CLR MODE1 M1_PEYEN;
    NOP;
    I12 = DM(M7, I6);
    JUMP (M14, I12) (DB);
    NOP;
    RFRAME;

// void eng_ramp(float *p, uint32_t n, float g0, float dg)   p[k] = p[k] * g, then g = g + dg
// (graph.c's fade, word by word); dg is the first stack argument. n as above. Two
// instructions a word: the multiply with the read of the next word, then the step of g with
// the store.
_eng_ramp:
    R1 = LSHIFT R8 BY -1;
    R1 = R1 - 1;                // loop passes, two words each, before the last pair
    R8 = R12;                   // g = g0
    R12 = DM(1, I6);            // dg
    I4 = R4;                    // read
    I13 = R4;                   // written
    F0 = DM(I4, M6);                                            // read w0
    LCNTR = R1, DO .Lrp UNTIL LCE;
        F2 = F0 * F8, F0 = DM(I4, M6);
        F8 = F8 + F12, PM(I13, M14) = F2;
        F2 = F0 * F8, F0 = DM(I4, M6);
.Lrp:
        F8 = F8 + F12, PM(I13, M14) = F2;
    F2 = F0 * F8, F0 = DM(I4, M6);                              // w n-2, read w n-1
    F8 = F8 + F12, PM(I13, M14) = F2;
    F2 = F0 * F8;                                               // w n-1
    F8 = F8 + F12, PM(I13, M14) = F2;
    I12 = DM(M7, I6);
    JUMP (M14, I12) (DB);
    NOP;
    RFRAME;


// void eng_fade(float *y, float **in, const gain_way *gain, uint32_t n)   for each of the n > 0 inputs,
// y[k] = x[k] * g, then g = g + dg, over the 32 samples of a block, two at a time as in eng_mix; gain is {g, dg}. The faded
// blocks follow each other in y, and in[] points to them afterwards.
_eng_fade:
    I13 = R4;                   // y
    I4 = R12;
    I12 = R8;                   // in
    R0 = DM(1, I6);             // n
    F2 = DM(I4, M6);            // g of sample 0
    F1 = DM(I4, M6);            // dg
    F4 = F2 + F1;               // g of sample 1
    F12 = F1 + F1;
    S12 = R12;
    M4 = 2;
    M12 = 2;
    LCNTR = R0, DO .Lfc UNTIL LCE;
        R0 = PM(0, I12);
        R1 = I13;
        PM(I12, M14) = R1;
        I4 = R0;                // x
        S8 = R4;
        F8 = PASS F2;
        BIT SET MODE1 M1_PEYEN;
        NOP;
        F0 = DM(I4, M4);                                        // x0
        LCNTR = 7, DO .Lfd UNTIL LCE;
            F1 = F0 * F8, F0 = DM(I4, M4);
            F8 = F8 + F12, PM(I13, M12) = F1;
            F1 = F0 * F8, F0 = DM(I4, M4);
.Lfd:
            F8 = F8 + F12, PM(I13, M12) = F1;
        F1 = F0 * F8, F0 = DM(I4, M4);                          // the last two pairs
        F8 = F8 + F12, PM(I13, M12) = F1;
        F1 = F0 * F8;
        PM(I13, M12) = F1;
        BIT CLR MODE1 M1_PEYEN;
.Lfc:
        NOP;
    I12 = DM(M7, I6);
    JUMP (M14, I12) (DB);
    NOP;
    RFRAME;

// float eng_power(const float *x)   the mean square of the 32 samples of a block: two sums, added at the end.
_eng_power:
    I4 = R4;
    R8 = 0;
    S8 = R8;
    M4 = 2;
    BIT SET MODE1 M1_PEYEN;
    NOP;
    F0 = DM(I4, M4);
    F1 = F0 * F0, F0 = DM(I4, M4);
    LCNTR = 7, DO .Lpw UNTIL LCE;
        F8 = F8 + F1;
        F1 = F0 * F0, F0 = DM(I4, M4);
        F8 = F8 + F1;
.Lpw:
        F1 = F0 * F0, F0 = DM(I4, M4);
    F8 = F8 + F1;
    F1 = F0 * F0;
    F8 = F8 + F1;
    BIT CLR MODE1 M1_PEYEN;
    NOP;
    R1 = S8;
    F0 = F8 + F1;
    R1 = 0x3D000000;            // 1 / 32
    I12 = DM(M7, I6);
    JUMP (M14, I12) (DB);
    F0 = F0 * F1;
    RFRAME;

// void eng_mix(float *y, const float *dry, const gain_way *gains)   y[k] = y[k] * g + dry[k] * w over the 32
// samples of a block, then g = g + dg and w = w + dw; gains is {g, dg, w, dw}. Two samples in four instructions: the even ones in
// the first processing element, the odd ones in the second, each with steps of two. One access to memory in each
// instruction, as all buffers may lie in the same block.
_eng_mix:
    I4 = R12;
    I12 = R8;                   // dry
    I13 = R4;                   // y, written
    R1 = R4;
    DM(I7, M7) = R5;
    DM(I7, M7) = R6;
    DM(I7, M7) = R7;
    F4 = DM(I4, M6);            // g
    F6 = DM(I4, M6);            // dg
    F0 = F4 + F6, F5 = DM(I4, M6);      // w
    F6 = F6 + F6, F7 = DM(I4, M6);      // dw
    I4 = R1;                    // y, read
    S4 = R0;                    // g and w of sample 1
    F0 = F5 + F7;
    S5 = R0;
    F7 = F7 + F7;
    S6 = R6;
    S7 = R7;
    M4 = 2;
    M12 = 2;
    BIT SET MODE1 M1_PEYEN;
    NOP;
    F0 = DM(I4, M4);                                            // y0
    F1 = PM(I12, M12);                                          // dry0
    F8 = F0 * F4;
    F12 = F1 * F5, F0 = DM(I4, M4);                             // y1
    F4 = F4 + F6;
    F5 = F5 + F7, F1 = PM(I12, M12);                            // dry1
    LCNTR = 14, DO .Lmx UNTIL LCE;
        F8 = F0 * F4, F2 = F8 + F12;
        F12 = F1 * F5, F0 = DM(I4, M4);
        F4 = F4 + F6, PM(I13, M12) = F2;
.Lmx:
        F5 = F5 + F7, F1 = PM(I12, M12);
    F8 = F0 * F4, F2 = F8 + F12;                                // the last pair
    F12 = F1 * F5;
    PM(I13, M12) = F2;
    F2 = F8 + F12;
    PM(I13, M12) = F2;
    BIT CLR MODE1 M1_PEYEN;
    NOP;
    I12 = DM(M7, I6);
    R5 = DM(-2, I6);
    R6 = DM(-3, I6);
    JUMP (M14, I12) (DB);
    R7 = DM(-4, I6);
    RFRAME;

// uint32_t eng_ramps(moving *p, const ramp_call *to, uint32_t moves)   a step of each of the 40 places of p
// {cur, to, step, left} that still has one left, until `moves` of them are done, and to->param(to->st, i, cur) for it.
// Returns how many had their last one: that is `to` itself.
_eng_ramps:
    DM(I7, M7) = R3;
    DM(I7, M7) = R5;
    DM(I7, M7) = R6;
    DM(I7, M7) = R7;
    DM(I7, M7) = R9;
    R2 = I0;
    DM(I7, M7) = R10;
    DM(I7, M7) = R2;
    I0 = R4;
    I4 = R8;
    R6 = R12;                   // places to do
    R3 = 0;                     // had their last step
    R7 = 0;                     // i
    R9 = DM(0, I4);             // param
    R5 = DM(1, I4);             // st
    R10 = 40;
    R0 = DM(3, I0);
.Lrs:
    R0 = PASS R0, F1 = DM(0, I0);
    IF EQ JUMP .Lrs_next;       // it stands
    R0 = R0 - 1, F2 = DM(2, I0);
    IF EQ JUMP .Lrs_land;
    F12 = F1 + F2, DM(3, I0) = R0;
.Lrs_call:
    I13 = R9;
    R6 = R6 - 1, DM(0, I0) = R12;
    R4 = R5;
    R8 = R7;
    R2 = I6;
    I6 = I7;
    JUMP (M13, I13) (DB);
    DM(I7, M7) = R2;
    DM(I7, M7) = PC;
.Lrs_next:
    R7 = R7 + 1;
    COMP(R7, R10);
    IF GE JUMP .Lrs_end;
    R6 = PASS R6, R0 = DM(7, I0);                               // left of the next place
    IF GT JUMP .Lrs (DB);
    MODIFY(I0, 4);
    NOP;
.Lrs_end:
    R0 = R3;
    R2 = DM(-8, I6);
    I0 = R2;
    R3 = DM(-2, I6);
    R5 = DM(-3, I6);
    R6 = DM(-4, I6);
    R7 = DM(-5, I6);
    I12 = DM(M7, I6);
    R9 = DM(-6, I6);
    JUMP (M14, I12) (DB);
    R10 = DM(-7, I6);
    RFRAME;
.Lrs_land:
    R3 = R3 + 1, DM(3, I0) = R0;
    JUMP .Lrs_call (DB);
    R12 = DM(1, I0);
    NOP;
