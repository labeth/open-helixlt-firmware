/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * The arenas of engine/mem.c with a heap block for each allocation (fuzz.h). The room is that of
 * the board. */
#include <stdlib.h>
#include "arena.h"
#include "engine.h"
#include "fuzz.h"

#define EXT_WORDS     0x100000u
#define BANK_WORDS    0x80000u

static const uint32_t room[N_ARENAS] = {MEM_INT_WORDS, EXT_WORDS, EXT_WORDS, BANK_WORDS,
                                        BANK_WORDS};
static uint32_t used[N_ARENAS];

/* TRLC-LINKS: REQ-FW-201 */
void memory_release(void *p, uint32_t words)
{
    (void)words;
    free(p);
}

/* TRLC-LINKS: REQ-FW-201 */
static void drop(uint32_t arena)
{
    arena_drop(arena);
    used[arena] = 0;
}

/* TRLC-LINKS: REQ-FW-201 */
static void *take(uint32_t words, uint32_t arena)
{
    uint32_t *p;
    if (arena_full())
        return 0;
    if (words > room[arena] - used[arena]) {
        arena_refuse();
        return 0;
    }
    p = calloc(words ? words : 1u, sizeof(uint32_t));
    if (!p)
        return 0;
    used[arena] += words;
    arena_add(p, words, arena);
    return p;
}

/* TRLC-LINKS: REQ-FW-201 */
void memory_forget(void)
{
    uint32_t arena;
    for (arena = 0; arena < N_ARENAS; arena++)
        drop(arena);
}

/* ---- the interface of mem.c ---- */

/* TRLC-LINKS: REQ-FW-122 */
void mem_reset(void)
{
    drop(MEM_INT);
    drop(MEM_EXT);
    drop(MEM_LOOP);
    machine_cleared();
}

/* TRLC-LINKS: REQ-FW-122 */
void *mem_alloc(uint32_t sz, uint32_t region)
{
    return take(sz / 4u + (sz % 4u != 0u), region <= MEM_LOOP ? region : MEM_INT);
}

/* TRLC-LINKS: REQ-FW-122 */
void *mem_alloc_raw(uint32_t sz, uint32_t region)
{
    return region <= MEM_LOOP ? mem_alloc(sz, region) : 0;
}

/* TRLC-LINKS: REQ-FW-122 */
uint32_t mem_region_words(uint32_t region)
{
    return region <= MEM_LOOP ? room[region] - used[region] : 0u;
}

/* (no block of the engine and no stub of machine.c has a buffer to move) */
/* TRLC-LINKS: REQ-FW-122 */
void mem_promote(void) {}

/* TRLC-LINKS: REQ-FW-209 */
void *res_alloc(uint32_t words, uint32_t bank)
{
    return take(words, RES_BANK + (bank & 1u));
}

/* TRLC-LINKS: REQ-FW-209 */
void res_bank_reset(uint32_t bank)
{
    drop(RES_BANK + (bank & 1u));
}

/* TRLC-LINKS: REQ-FW-209 */
void res_reset(void)
{
    res_bank_reset(0);
    res_bank_reset(1);
}
