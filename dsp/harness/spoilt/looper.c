/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * The state of the looper lies beside those of sounds. Whatever a sound that overruns its memory leaves in a word of
 * it, the looper stays inside its own memory (scripts/c-check.sh runs this under the sanitizers) and records and
 * plays a loop again. */
#include "../../blocks/looper.c" /* the state is known there only */ // NOLINT(bugprone-suspicious-include)
#include <stddef.h>
#include <stdlib.h>

engine g_eng;
static float *buffer; /* the sanitizer sees a word before or behind it */

/* TRLC-LINKS: REQ-FW-074, REQ-FW-055 */
int engine_report(uint32_t id, const uint32_t *payload, uint32_t n)
{
    (void)id;
    (void)payload;
    (void)n;
    return 1;
}

/* TRLC-LINKS: REQ-FW-074, REQ-FW-055 */
void *mem_alloc(uint32_t sz, uint32_t region)
{
    (void)region;
    if (!buffer)
        buffer = calloc(1, sz);
    return buffer;
}

/* TRLC-LINKS: REQ-FW-074, REQ-FW-055 */
void mem_copy(void *dst, const void *src, uint32_t n)
{
    uint32_t i, *to = dst;
    const uint32_t *from = src;
    for (i = 0; i < n; i++)
        to[i] = from[i];
}

/* TRLC-LINKS: REQ-FW-074, REQ-FW-055 */
void mem_zero(void *p, uint32_t words)
{
    uint32_t i, *to = p;
    for (i = 0; i < words; i++)
        to[i] = 0u;
}

/* A command, then `blocks` blocks of a constant; the last sample played. */
/* TRLC-LINKS: REQ-FW-074, REQ-FW-055 */
static float play(looper_st *l, uint32_t command, float x, uint32_t blocks)
{
    static float in0[DSP_BLOCK], out0[DSP_BLOCK], out1[DSP_BLOCK];
    float *in[2] = {in0, in0}, *out[2] = {out0, out1};
    uint32_t a[2], i;
    a[0] = command;
    a[1] = 1u;
    for (i = 0; i < DSP_BLOCK; i++)
        in0[i] = x;
    blk_looper.event(l, EV_COMMAND, a, 2u);
    for (i = 0; i < blocks; i++)
        blk_looper.process(l, in, out, DSP_BLOCK);
    return out0[DSP_BLOCK - 1u];
}

/* A stereo loop of 1600 frames with an overdub that is being undone, played at half speed, backwards or forwards. */
/* TRLC-LINKS: REQ-FW-074, REQ-FW-055 */
static int start(looper_st *l, uint32_t backwards)
{
    static const looper_st blank;
    uint32_t i;
    *l = blank;
    if (!blk_looper.init(l))
        return 0;
    for (i = 0; i < 3u; i++)
        blk_looper.param(l, i, looper_p[i].def);
    blk_looper.param(l, 1u, 0.0f);
    (void)play(l, LOOP_RECORD, 0.5f, 50u);
    (void)play(l, LOOP_OVERDUB, 0.25f, 50u);
    (void)play(l, LOOP_PLAY, 0.0f, 3u);
    if (backwards)
        (void)play(l, LOOP_REVERSE, 0.0f, 1u);
    (void)play(l, LOOP_HALF_SPEED, 0.0f, 1u);
    return 1;
}

/* Whether a loop can be recorded and played after the word was damaged and command `next` came, or none (0). */
/* TRLC-LINKS: REQ-FW-074, REQ-FW-055 */
static int recovers(looper_st *l, uint32_t word, uint32_t wild, uint32_t next, uint32_t backwards)
{
    if (!start(l, backwards))
        return 0;
    if (next & 1u)
        (void)play(l, LOOP_UNDO, 0.0f, 1u); /* the sweep is on its way */
    ((uint32_t *)l)[word] = wild;
    (void)play(l, next, 0.0f, 20u);
    (void)play(l, LOOP_OVERDUB, 0.0f, 20u);
    (void)play(l, LOOP_CLEAR, 0.0f, 1u);
    blk_looper.param(l, 0u, 0.0f); /* (the levels are numbers only: the host sets them anew) */
    blk_looper.param(l, 1u, 0.0f);
    blk_looper.param(l, 2u, 2.0f);
    (void)play(l, LOOP_RECORD, 0.5f, 20u);
    return play(l, LOOP_PLAY, 0.0f, 14u) == 0.5f; /* behind the fades and the mended start of the loop */
}

/* A loop that is a few frames short of the whole memory, and the state says that a first take records: that one
 * ends in the block, behind the loop. */
/* TRLC-LINKS: REQ-FW-074, REQ-FW-055 */
static int recovers_near_the_end(looper_st *l)
{
    if (!start(l, 0u))
        return 0;
    l->len = capacity(l->ch) - 8u;
    l->pos = (float)(l->len - 8u);
    l->state = LS_RECORD;
    (void)play(l, 0u, 0.0f, 2u);
    return l->state == LS_EMPTY;
}

/* TRLC-LINKS: REQ-FW-074, REQ-FW-055 */
int main(void)
{
    /* (the last three as numbers: 999, infinity and none) */
    static const uint32_t wild[] = {0u,          1u,          2u,          3u,          0x640u,      0x641u,     0x1000u,
                                    0x7FFFFFFFu, 0x80000000u, 0xFFFFFFFFu, 0x4479C000u, 0x7F800000u, 0x7FC00000u};
    static const uint32_t words = offsetof(looper_st, wb) / sizeof(uint32_t);
    looper_st *l = calloc(1, sizeof(looper_st));
    uint32_t k, w, next, back;
    if (!l)
        return 1;
    for (k = 0; k < words; k++)
        for (w = 0; w < sizeof(wild) / sizeof(wild[0]); w++)
            for (next = 0; next <= LOOP_HALF_SPEED; next++)
                for (back = 0; back < 2u; back++)
                    if (!recovers(l, k, wild[w], next, back))
                        return (int)(10u + k); /* the word */
    if (!recovers_near_the_end(l))
        return 9;
    free(l);
    free(buffer);
    return 0;
}
