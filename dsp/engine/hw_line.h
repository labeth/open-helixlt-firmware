/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * One data line to the converters: DSP_BLOCK frames of LINE_SLOTS words a block.
 */
#ifndef HW_LINE_H
#define HW_LINE_H

#include "dsp.h"

#define LINE_SLOTS 8u
#define LINE_WORDS (DSP_BLOCK * LINE_SLOTS)

/* What goes out in a block, and behind it the frame that goes out first in the next one: only so is it known
 * which word follows the last of the block. The sound comes one sample later for it. */
typedef struct line_block {
    uint32_t word[LINE_WORDS + LINE_SLOTS];
} line_block;

/* The word of HELLO that asks for the full level. */
#define OUTPUT_FULL 0x46554C4Cu
/* The power of two for full scale, from the word of HELLO: 2^31 for full level, else 2^24, which is 42 dB lower. The
 * host asks for full level only when it has stored that the format of the converters was measured on this kind
 * of unit. Nothing that has a level comes behind it. */
uint32_t line_scale(uint32_t word);
/* The block after `before` (which may be `to` itself), from LINE_SLOTS channels of the engine in a row. */
void line_out(line_block *to, const line_block *before, const float *src, uint32_t scale);
/* A block of silence, with no frame waiting. */
void line_silence(line_block *b);

#endif
