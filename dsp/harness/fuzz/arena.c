/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * The blocks of the engine's arenas, whichever memory they lie in (fuzz.h). */
#include "fuzz.h"

static struct {
    uint32_t *p;
    uint32_t words, arena;
} blocks[BLOCKS_MAX];
static uint32_t n_blocks, refusals;

/* TRLC-LINKS: REQ-FW-201 */
int arena_full(void) { return n_blocks == BLOCKS_MAX; }

/* TRLC-LINKS: REQ-FW-202 */
void arena_refuse(void) { refusals++; }

/* TRLC-LINKS: REQ-FW-202 */
uint32_t arena_refusals(void) { return refusals; }

/* TRLC-LINKS: REQ-FW-201 */
void arena_add(uint32_t *p, uint32_t words, uint32_t arena)
{
    blocks[n_blocks].p = p;
    blocks[n_blocks].words = words;
    blocks[n_blocks++].arena = arena;
}

/* TRLC-LINKS: REQ-FW-201 */
void arena_drop(uint32_t arena)
{
    uint32_t i, kept = 0;
    for (i = 0; i < n_blocks; i++) {
        if (blocks[i].arena == arena)
            memory_release(blocks[i].p, blocks[i].words);
        else
            blocks[kept++] = blocks[i];
    }
    n_blocks = kept;
}

/* TRLC-LINKS: REQ-FW-201 */
uint32_t arena_last_words(void) { return n_blocks ? blocks[n_blocks - 1u].words : 0u; }

/* TRLC-LINKS: REQ-FW-201 */
const uint32_t *arena_last(void)
{
    return n_blocks ? blocks[n_blocks - 1u].p : 0;
}
