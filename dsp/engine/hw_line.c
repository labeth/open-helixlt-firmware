/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * The words of a data line to the converters (hw_line.h).
 */
#include "hw_line.h"
#include "engine.h"

/* hw_tdm.s: 8 channels, and the low bits of every word after the word that follows it */
void hw_tdm_out(const float *src, uint32_t *tdm, uint32_t scale);
void hw_tdm_signs(uint32_t *tdm);

/* Everything but the one word is the low level, also what a sound has written over it. */
/* TRLC-LINKS: REQ-FW-428 */
uint32_t line_scale(uint32_t word) { return word == OUTPUT_FULL ? 31u : 24u; }

/* TRLC-LINKS: REQ-FW-368, REQ-FW-428 */
void line_out(line_block *to, const line_block *before, const float *src, uint32_t scale)
{
    mem_copy(to->word, before->word + LINE_WORDS, LINE_SLOTS);
    hw_tdm_out(src, to->word + LINE_SLOTS, scale); /* the last frame waits for the next block */
    hw_tdm_signs(to->word);
}

/* TRLC-LINKS: REQ-FW-368, REQ-FW-229 */
void line_silence(line_block *b)
{
    mem_zero(b, (uint32_t)(sizeof(*b) / sizeof(uint32_t)));
}
