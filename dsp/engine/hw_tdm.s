// SPDX-License-Identifier: GPL-3.0-or-later
// Converter TDM buffers <-> engine buffers in assembly (the C loops cost
// ~17 % of a DSP with today's compiler). sharc-cc ABI (open-sharc-toolchain docs/abi.md):
// arguments R4, R8, R12, then the stack at DM(1, I6)...; R0-R2, R4, R8, R12, I4, I12, I13,
// M4, M12, B registers are caller-saved; others used here are saved and restored. L registers
// are zero on entry and exit (the interrupt dispatcher saves and clears them, hw_crt0.s). A
// DAG1 register (I0-I7, M0-M7) is never the data of an access through I6/I7 (same DAG, PGR
// 6-15, 9-13): such saves and restores go through R2. The return address is loaded early, so
// the JUMP does not stall on it (PGR 4-114); RFRAME resets I7, so the pops leave it alone.
//
// TDM layout: DMA buffers of DSP_BLOCK frames x 8 slots (slot-major per frame); samples left
// aligned in 32-bit slots (two's complement). Engine buffers: one channel = DSP_BLOCK floats,
// channel c at base + c * DSP_BLOCK. FLOAT/FIX with scale (PGR "fixed-point to floating-point
// conversion", "FIX ... BY"): with MODE1.ALUSAT set FIX saturates, so +1.0 becomes
// 0x7FFFFFFF.
//
// Speed: one word per instruction in, two instructions per word out. The engine side is
// walked in order on the PM bus (DAG2, I13), the TDM side on the DM bus (DAG1, I0) as a
// circular buffer of length 255 with modifier 8: word e = 32 c + k of the engine buffer is
// TDM word 8 k + c = 8 e mod 255 (256 = 1 mod 255), for every e < 255. The last word
// (e = 255, TDM word 255 = 0 mod 255) goes through I4. The loops are software-pipelined: in
// one instruction the compute reads the register the previous access loaded and the store
// writes the value the previous compute produced (registers are read before they are
// written, PGR "Instruction pipeline"). The TDM buffers (block 1), the engine buffers
// (block 2) and the code (block 0) are in different blocks, so the two accesses of an
// instruction do not conflict (data sheet, internal memory). Every loop body has at least
// three instructions (PGR 4-55..4-60).

#define BLK 32
#define SLOTS 8
#define WRAP 255

.section .text
.global _hw_tdm_in
.global _hw_tdm_out
.global _hw_tdm_out_usb
.global _hw_tdm_signs

// void hw_tdm_in(const int32_t *tdm, float *dst)   8 channels: dst[c*BLK + k] = tdm[k*8 + c] / 2^31
_hw_tdm_in:
    R2 = I0;
    DM(I7, M7) = R2;
    B0 = R4;                    // I0 = tdm, circular over 255 words
    L0 = WRAP;
    I13 = R8;
    R0 = WRAP;
    R0 = R0 + R4;
    I4 = R0;                    // the last word, TDM word 255
    M4 = SLOTS;
    R2 = -31;
    R0 = DM(I0, M4);                                            // read e0
    F1 = FLOAT R0 BY R2, R0 = DM(I0, M4);                       // convert e0, read e1
    F1 = FLOAT R0 BY R2, R0 = DM(I0, M4), PM(I13, M14) = F1;    // store e0, ..., read e2
    // 252 more: store e1..e252, read e3..e254
    LCNTR = 63, DO .Lin UNTIL LCE;
        F1 = FLOAT R0 BY R2, R0 = DM(I0, M4), PM(I13, M14) = F1;
        F1 = FLOAT R0 BY R2, R0 = DM(I0, M4), PM(I13, M14) = F1;
        F1 = FLOAT R0 BY R2, R0 = DM(I0, M4), PM(I13, M14) = F1;
.Lin:
        F1 = FLOAT R0 BY R2, R0 = DM(I0, M4), PM(I13, M14) = F1;
    F1 = FLOAT R0 BY R2, R0 = DM(I4, M5), PM(I13, M14) = F1;    // store e253, read e255
    I12 = DM(M7, I6);
    F1 = FLOAT R0 BY R2, PM(I13, M14) = F1;                     // store e254, convert e255
    PM(I13, M14) = F1;                                          // store e255
    L0 = 0;
    R2 = DM(1, I7);
    JUMP (M14, I12) (DB);
    I0 = R2;
    RFRAME;

// void hw_tdm_out(const float *src, int32_t *tdm, uint32_t scale)  8 channels: tdm[k*8 + c] = clip(src[c*BLK + k]) * 2^scale
// Nothing passes the ceiling of the outputs (limits.toml [guard]; tests/hwconv.rs compares): this comes after
// every node, and uses a constant, no value from memory that a sound could have written over. A NaN becomes
// all ones (PGR 11-32), -1 of 2^31. Two instructions a word: the CLIP, then the FIX; the store of a word goes
// with the CLIP of the next one. The CLIP comes first, on floats: after a FIX that saturates it would have to
// take the magnitude of 0x80000000, which 32 bits do not hold, and we have no source for what the chip does then.
#define CEILING 0x3F733333      // 0.95 in single precision; times 2^31 it is 0x79999980
_hw_tdm_out:
    R2 = I0;
    DM(I7, M7) = R2;
    B0 = R8;                    // I0 = tdm, circular over 255 words
    L0 = WRAP;
    I13 = R4;
    R0 = WRAP;
    R0 = R0 + R8;
    I4 = R0;                    // the last word, TDM word 255
    M4 = SLOTS;
    R2 = R12;                   // the scale: 31 full level, 24 is 42 dB lower
    R12 = CEILING;
    F0 = PM(I13, M14);                                          // read e0
    F8 = CLIP F0 BY F12, F0 = PM(I13, M14);                     // clip e0, read e1
    R1 = FIX F8 BY R2;
    // e1..e254: 127 x 2
    LCNTR = 127, DO .Lout UNTIL LCE;
        F8 = CLIP F0 BY F12, DM(I0, M4) = R1, F0 = PM(I13, M14); // store the one before, clip, read the next
        R1 = FIX F8 BY R2;
        F8 = CLIP F0 BY F12, DM(I0, M4) = R1, F0 = PM(I13, M14);
.Lout:
        R1 = FIX F8 BY R2;
    F8 = CLIP F0 BY F12, DM(I0, M4) = R1;                       // store e254, clip e255
    R1 = FIX F8 BY R2;
    DM(I4, M5) = R1;                                            // store e255
    I12 = DM(M7, I6);
    L0 = 0;
    R2 = DM(1, I7);
    JUMP (M14, I12) (DB);
    I0 = R2;
    RFRAME;

// void hw_tdm_signs(uint32_t *tdm)  tdm[i] = (tdm[i] & ~255) | (tdm[i + 1] < 0 ? 255 : 0), i = 0..255; reads 257 words
// The low 8 bits of a word repeat the sign of the word that follows it on the line. Nobody has measured the
// format of the converters: one for which our words come 1 to 8 bits late begins with the last bits of the
// word before, and gets a quieter sample this way, not one of full scale with a wrong sign. One in step sees at most
// bits below its 24. Three instructions a word (the AND, the sign, the OR), two words a turn: the word at hand
// and the next one change places between R0 and R4; the store of a word goes with the AND of the next one.
_hw_tdm_signs:
    I4 = R4;
    I13 = R4;
    R8 = 0xFFFFFF00;
    R0 = DM(I4, M6);
    R4 = DM(I4, M6);
    R1 = R0 AND R8;                                             // word 0
    R2 = ASHIFT R4 BY -31, R0 = DM(I4, M6);
    R1 = R1 OR FDEP R2 BY 0:8;
    // words 1..254: 127 x 2
    LCNTR = 127, DO .Lsigns UNTIL LCE;
        R1 = R4 AND R8, PM(I13, M14) = R1;                      // store the one before
        R2 = ASHIFT R0 BY -31, R4 = DM(I4, M6);
        R1 = R1 OR FDEP R2 BY 0:8;
        R1 = R0 AND R8, PM(I13, M14) = R1;
        R2 = ASHIFT R4 BY -31, R0 = DM(I4, M6);
.Lsigns:
        R1 = R1 OR FDEP R2 BY 0:8;
    R1 = R4 AND R8, PM(I13, M14) = R1;                          // word 255; R0 is word 256
    R2 = ASHIFT R0 BY -31;
    R1 = R1 OR FDEP R2 BY 0:8;
    PM(I13, M14) = R1;
    I12 = DM(M7, I6);
    JUMP (M14, I12) (DB);
    NOP;
    RFRAME;

// void hw_tdm_out_usb(const float *src, int32_t *tdm): hw_tdm_out with the spec 05 §3.3
// alignment marker: bit 0 of slot 0 (channel 0) set, of the other slots clear. Two
// instructions a word: the FIX, then the OR (channel 0) or AND (channels 1-7); the store of
// a word goes with the FIX of the next one.
_hw_tdm_out_usb:
    R2 = I0;
    DM(I7, M7) = R2;
    BIT SET MODE1 0x2000;       // ALUSAT, as in hw_tdm_out
    B0 = R8;
    L0 = WRAP;
    I13 = R4;
    R0 = WRAP;
    R0 = R0 + R8;
    I4 = R0;
    M4 = SLOTS;
    R2 = 31;
    R12 = 1;                    // channel 0: OR 1
    R4 = -2;                    // channels 1-7: AND ~1
    F0 = PM(I13, M14);                                          // read e0
    R1 = FIX F0 BY R2, F0 = PM(I13, M14);                       // convert e0, read e1
    R8 = R1 OR R12;                                             // mark e0
    R1 = FIX F0 BY R2, DM(I0, M4) = R8, F0 = PM(I13, M14);      // store e0, convert e1, read e2
    R8 = R1 OR R12;                                             // mark e1
    // e2..e31: 15 x 2
    LCNTR = 15, DO .Lusb0 UNTIL LCE;
        R1 = FIX F0 BY R2, DM(I0, M4) = R8, F0 = PM(I13, M14);
        R8 = R1 OR R12;
        R1 = FIX F0 BY R2, DM(I0, M4) = R8, F0 = PM(I13, M14);
.Lusb0:
        R8 = R1 OR R12;
    R1 = FIX F0 BY R2, DM(I0, M4) = R8, F0 = PM(I13, M14);      // e32
    R8 = R1 AND R4;
    // e33..e254: 111 x 2
    LCNTR = 111, DO .Lusb1 UNTIL LCE;
        R1 = FIX F0 BY R2, DM(I0, M4) = R8, F0 = PM(I13, M14);
        R8 = R1 AND R4;
        R1 = FIX F0 BY R2, DM(I0, M4) = R8, F0 = PM(I13, M14);
.Lusb1:
        R8 = R1 AND R4;
    R1 = FIX F0 BY R2, DM(I0, M4) = R8;                         // store e254, convert e255
    R8 = R1 AND R4;
    DM(I4, M5) = R8;                                            // store e255
    BIT CLR MODE1 0x2000;
    I12 = DM(M7, I6);
    L0 = 0;
    R2 = DM(1, I7);
    JUMP (M14, I12) (DB);
    I0 = R2;
    RFRAME;
