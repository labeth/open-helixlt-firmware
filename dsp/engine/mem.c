/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Bump arenas for block state (freed all at once when a new graph is built) and for downloaded
 * resources. Sizes are in sizeof units (32-bit words on the SHARC, bytes on the build host);
 * allocations are rounded to an even number of words, so SIMD pairs and long-word accesses
 * (and 8-byte host pointers) stay aligned.
 */
#include "arena.h"
#include "engine.h"

/* The internal state arena (reset with every new graph). */
static uint32_t int_pool[MEM_INT_WORDS];
#ifdef DSP_HOST
/* Of the build host; the board's are in DDR2 (mem_set_ext, mem_set_res; hw_main.c). */
#define HOST_EXT_WORDS (1u << 22)
#define HOST_RES_WORDS (1u << 20)
static uint32_t ext_pool[HOST_EXT_WORDS], res_pool[HOST_RES_WORDS];
#endif

static uint32_t *base[3];
static uint32_t size[3];
static uint32_t used[3];
/* The resource store (res.c): two banks, each a bump arena that is reset when the last
 * resource of the bank is freed, so a host alternating the banks between presets never
 * leaks. */
static uint32_t *res_base[2];
static uint32_t res_cap, res_top[2];
static uint32_t setup_done;
/* mem_alloc_hot's buffers in the external region, in allocation (graph) order; mem_promote
 * moves them to internal memory while it keeps MEM_HOT_RESERVE words free (room for a node
 * added live after the build; the host rebuilds whole graphs). */
#define MEM_HOT_MAX 16u
#define MEM_HOT_RESERVE 2048u
static float **hot_slot[MEM_HOT_MAX], *hot_from[MEM_HOT_MAX]; /* (the sound can write over *slot) */
static uint32_t hot_words[MEM_HOT_MAX], n_hot;

/* TRLC-LINKS: REQ-FW-122 */
void mem_setup(uint32_t *int_base, uint32_t int_words, uint32_t *ext_base, uint32_t ext_words)
{
    base[MEM_INT] = int_base;
    size[MEM_INT] = int_words;
    base[MEM_EXT] = ext_base;
    size[MEM_EXT] = ext_words;
    base[MEM_LOOP] = 0;
    size[MEM_LOOP] = 0;
    used[0] = used[1] = used[2] = 0;
    n_hot = 0;
    setup_done = 1;
}

/* TRLC-LINKS: REQ-FW-122 */
static void default_setup(void)
{
#ifdef DSP_HOST
    res_base[0] = res_pool;
    res_base[1] = res_pool + HOST_RES_WORDS / 2u;
    res_cap = HOST_RES_WORDS / 2u;
    mem_setup(int_pool, MEM_INT_WORDS, ext_pool, HOST_EXT_WORDS);
#else
    /* No external arena yet: external requests share the internal one. */
    mem_setup(int_pool, MEM_INT_WORDS, 0, 0);
#endif
}

/* TRLC-LINKS: REQ-FW-122 */
void mem_set_ext(uint32_t *ext_base, uint32_t ext_words)
{
    if (!setup_done)
        default_setup();
    base[MEM_EXT] = ext_base;
    size[MEM_EXT] = ext_words;
    used[MEM_EXT] = 0;
    n_hot = 0;
}

/* TRLC-LINKS: REQ-FW-209, REQ-FW-122 */
void mem_set_res(uint32_t *res_words, uint32_t words)
{
    if (!setup_done)
        default_setup();
    res_base[0] = res_words;
    res_base[1] = res_words + words / 2u;
    res_cap = words / 2u;
    res_top[0] = res_top[1] = 0;
}

/* TRLC-LINKS: REQ-FW-122, REQ-FW-074 */
void mem_set_loop(uint32_t *loop_base, uint32_t loop_words)
{
    if (!setup_done)
        default_setup();
    base[MEM_LOOP] = loop_base;
    size[MEM_LOOP] = loop_words;
    used[MEM_LOOP] = 0;
}

/* TRLC-LINKS: REQ-FW-122 */
void mem_reset(void)
{
    if (!setup_done)
        default_setup();
    used[0] = used[1] = used[2] = 0;
    n_hot = 0;
}

/* TRLC-LINKS: REQ-FW-122 */
static uint32_t region_of(uint32_t region)
{
    if (region == MEM_LOOP && size[MEM_LOOP] == 0)
        region = MEM_EXT;
    if (region == MEM_EXT && size[MEM_EXT] == 0)
        region = MEM_INT;
    if (region > MEM_LOOP)
        region = MEM_INT;
    return region;
}

/* TRLC-LINKS: REQ-FW-122 */
uint32_t mem_free_words(uint32_t region)
{
    if (!setup_done)
        default_setup();
    region = region_of(region);
    return (size[region] - used[region]) * (uint32_t)sizeof(uint32_t);
}

/* TRLC-LINKS: REQ-FW-122 */
static void *take(uint32_t **b, uint32_t sz, uint32_t *u, uint32_t bytes_or_words)
{
    /* (rounded up only once it fits, so that no sum wraps: on the SHARC w can be any word) */
    uint32_t w = bytes_or_words / (uint32_t)sizeof(uint32_t) +
                 ((bytes_or_words % (uint32_t)sizeof(uint32_t)) != 0u);
    uint32_t *p;
    if (*u > sz || w > ((sz - *u) & ~1u))
        return 0;
    w += w & 1u;
    p = *b + *u;
    *u += w;
    mem_zero(p, w);
    return p;
}

/* Words in a region itself (no fallback): 0 when it is not set up. */
/* TRLC-LINKS: REQ-FW-122 */
uint32_t mem_region_words(uint32_t region)
{
    if (!setup_done)
        default_setup();
    return region <= MEM_LOOP ? size[region] - used[region] : 0u;
}

/* Like mem_alloc in that region only, without clearing (the looper's arena: 24 MiB of DDR2
 * would take tens of milliseconds to clear, and the looper writes before it reads). */
/* TRLC-LINKS: REQ-FW-122, REQ-FW-074 */
void *mem_alloc_raw(uint32_t sz, uint32_t region)
{
    uint32_t w = (sz + (uint32_t)sizeof(uint32_t) - 1u) / (uint32_t)sizeof(uint32_t), *p;
    if (!setup_done)
        default_setup();
    if (region > MEM_LOOP || base[region] == 0 || w > ((size[region] - used[region]) & ~1u))
        return 0;
    w += w & 1u;
    p = base[region] + used[region];
    used[region] += w;
    return p;
}

/* TRLC-LINKS: REQ-FW-122 */
void *mem_alloc(uint32_t sz, uint32_t region)
{
    if (!setup_done)
        default_setup();
    region = region_of(region);
    return take(&base[region], size[region], &used[region], sz);
}

/* words of resource memory in a bank (0 or 1), not cleared: RES_DATA writes it, and the
 * readers check what they read (clearing up to 32 Ki words of DDR2 in
 * one host message would hold the main loop) */
/* TRLC-LINKS: REQ-FW-209, REQ-FW-122 */
void *res_alloc(uint32_t words, uint32_t bank)
{
    uint32_t w = (words + 1u) & ~1u, *p;
    if (!setup_done)
        default_setup();
    bank &= 1u;
    /* (w < words: the rounding wrapped) */
    if (!res_base[bank] || w < words || res_top[bank] > res_cap || w > res_cap - res_top[bank])
        return 0;
    p = res_base[bank] + res_top[bank];
    res_top[bank] += w;
    return p;
}

/* TRLC-LINKS: REQ-FW-122, REQ-FW-001 */
int mem_int_holds(uint32_t at, uint32_t words)
{
    uint32_t from = (at - (uint32_t)(uintptr_t)int_pool) & MEM_LOCAL;
    return at <= MEM_LOCAL && from < MEM_INT_WORDS && words <= MEM_INT_WORDS - from;
}

/* TRLC-LINKS: REQ-FW-209, REQ-FW-122 */
void res_bank_reset(uint32_t bank) { res_top[bank & 1u] = 0; }

/* TRLC-LINKS: REQ-FW-209, REQ-FW-122 */
void res_reset(void) { res_top[0] = res_top[1] = 0; }

/* TRLC-LINKS: REQ-FW-122 */
void *mem_alloc_hot(uint32_t sz, float **slot)
{
    uint32_t w = (sz + (uint32_t)sizeof(uint32_t) - 1u) / (uint32_t)sizeof(uint32_t);
    float *p;
    if (!setup_done)
        default_setup();
    p = (float *)mem_alloc(sz, MEM_EXT);
    *slot = p;
    if (p && region_of(MEM_EXT) == MEM_EXT && n_hot < MEM_HOT_MAX) {
        hot_slot[n_hot] = slot;
        hot_from[n_hot] = p;
        hot_words[n_hot] = (w + 1u) & ~1u;
        n_hot++;
    }
    return p;
}

/* TRLC-LINKS: REQ-FW-122 */
void mem_promote(void)
{
    uint32_t i, w, left;
    for (i = 0; i < n_hot && i < MEM_HOT_MAX; i++) {
        float *dst;
        w = hot_words[i];
        left = size[MEM_INT] - used[MEM_INT];
        if (w > left || left - w < MEM_HOT_RESERVE)
            continue;
        dst = (float *)mem_alloc_raw(w * (uint32_t)sizeof(uint32_t), MEM_INT);
        if (!dst)
            continue;
        mem_copy(dst, hot_from[i], w);
        *hot_slot[i] = dst;
    }
    n_hot = 0;
}
