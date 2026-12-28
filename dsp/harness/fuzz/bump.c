/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * The arenas of engine/mem.c themselves (fuzz.h): build.sh compiles that file with the names below, and
 * here is what the engine calls. Memory that a block had and none has now is poisoned for AddressSanitizer. */
#include <sanitizer/asan_interface.h>
#include "arena.h"
#include "engine.h"
#include "fuzz.h"

#define LOOP_WORDS 0x100000u

void real_mem_reset(void);
void *real_mem_alloc(uint32_t sz, uint32_t region);
void *real_mem_alloc_raw(uint32_t sz, uint32_t region);
void *real_res_alloc(uint32_t words, uint32_t bank);
void real_res_bank_reset(uint32_t bank);

/* Of each arena: its start, the end of its last block, and the end of all it has ever handed out. */
static uint32_t *start[N_ARENAS], *top[N_ARENAS], *high[N_ARENAS];
static uint32_t loop_pool[LOOP_WORDS];

/* The rest of the arena that has been used before: mem.c may write there while it makes a block. */
/* TRLC-LINKS: REQ-FW-201 */
static void unlock(uint32_t arena)
{
    if (start[arena])
        ASAN_UNPOISON_MEMORY_REGION(top[arena], (size_t)(high[arena] - top[arena]) * sizeof(uint32_t));
}

/* TRLC-LINKS: REQ-FW-201 */
static void lock(uint32_t arena)
{
    if (start[arena])
        ASAN_POISON_MEMORY_REGION(top[arena], (size_t)(high[arena] - top[arena]) * sizeof(uint32_t));
}

/* The block at p, when there is one, is the last of its arena now. */
/* TRLC-LINKS: REQ-FW-201 */
static void *made(uint32_t *p, uint32_t words, uint32_t arena)
{
    if (p) {
        if (!start[arena])
            start[arena] = high[arena] = p;
        top[arena] = p + words;
        if (p + (words + 1u) / 2u * 2u > high[arena])
            high[arena] = p + (words + 1u) / 2u * 2u;
        arena_add(p, words, arena);
    } else {
        arena_refuse();
    }
    lock(arena);
    return p;
}

/* TRLC-LINKS: REQ-FW-201 */
void memory_release(void *p, uint32_t words)
{
    ASAN_POISON_MEMORY_REGION(p, words * sizeof(uint32_t));
}

/* TRLC-LINKS: REQ-FW-201 */
static void drop(uint32_t arena)
{
    arena_drop(arena);
    top[arena] = start[arena];
}

/* TRLC-LINKS: REQ-FW-201 */
void memory_forget(void)
{
    mem_reset();
    res_reset();
    mem_set_loop(loop_pool, LOOP_WORDS);
}

/* ---- the interface of mem.c that the engine uses to get and return blocks ---- */

/* TRLC-LINKS: REQ-FW-122 */
void mem_reset(void)
{
    real_mem_reset();
    drop(MEM_INT);
    drop(MEM_EXT);
    drop(MEM_LOOP);
    machine_cleared();
}

/* TRLC-LINKS: REQ-FW-122 */
static void *state_block(void *(*make)(uint32_t, uint32_t), uint32_t sz, uint32_t region)
{
    uint32_t arena = region <= MEM_LOOP ? region : MEM_INT;
    if (arena_full())
        return 0;
    unlock(arena);
    return made(make(sz, region), sz / 4u + (sz % 4u != 0u), arena);
}

/* TRLC-LINKS: REQ-FW-122 */
void *mem_alloc(uint32_t sz, uint32_t region) { return state_block(real_mem_alloc, sz, region); }

/* TRLC-LINKS: REQ-FW-122 */
void *mem_alloc_raw(uint32_t sz, uint32_t region)
{
    return state_block(real_mem_alloc_raw, sz, region);
}

/* TRLC-LINKS: REQ-FW-209 */
void *res_alloc(uint32_t words, uint32_t bank)
{
    uint32_t arena = RES_BANK + (bank & 1u);
    if (arena_full())
        return 0;
    unlock(arena);
    return made(real_res_alloc(words, bank), words, arena);
}

/* TRLC-LINKS: REQ-FW-209 */
void res_bank_reset(uint32_t bank)
{
    real_res_bank_reset(bank);
    drop(RES_BANK + (bank & 1u));
}

/* TRLC-LINKS: REQ-FW-209 */
void res_reset(void)
{
    res_bank_reset(0);
    res_bank_reset(1);
}
