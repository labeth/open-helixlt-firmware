/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * The state of the tuner lies beside those of sounds. Whatever a sound that overruns its memory leaves in the
 * indices, counts and levels, the tuner stays inside its own memory (scripts/c-check.sh runs this under the
 * sanitizers) and finds the pitch again. */
#include "../../blocks/tuner.c" /* the state is known there only */ // NOLINT(bugprone-suspicious-include)
#include <stddef.h>
#include <stdlib.h>

/* The place of a word of the state. */
#define WORD(field) (offsetof(tuner_st, field) / sizeof(uint32_t))

static uint32_t n_reports; /* that named the pitch */

/* TRLC-LINKS: REQ-FW-070, REQ-FW-055 */
int engine_report(uint32_t id, const uint32_t *payload, uint32_t n)
{
    if (id == MSG_TUNER && n >= 1u && dm_fabs(u2f(payload[0]) - 110.0f) < 1.0f)
        n_reports++;
    return 1;
}

/* TRLC-LINKS: REQ-FW-070, REQ-FW-055 */
void engine_mute(int on) { (void)on; }

/* TRLC-LINKS: REQ-FW-070, REQ-FW-055 */
void mem_copy(void *dst, const void *src, uint32_t n)
{
    uint32_t i, *to = dst;
    const uint32_t *from = src;
    for (i = 0; i < n; i++)
        to[i] = from[i];
}

/* A quarter of a second of silence, then a string at 110 Hz up to the end of the second; the reports that named it. */
/* TRLC-LINKS: REQ-FW-070, REQ-FW-055 */
static uint32_t play(tuner_st *t)
{
    static float phase;
    float x[DSP_BLOCK], *in[1];
    uint32_t b, i;
    in[0] = x;
    n_reports = 0;
    for (b = 0; b < DSP_FS / DSP_BLOCK; b++) {
        for (i = 0; i < DSP_BLOCK; i++) {
            phase += 110.0f / DSP_FS_F;
            phase -= phase >= 1.0f ? 1.0f : 0.0f;
            x[i] = b < DSP_FS / DSP_BLOCK / 4u ? 0.0f : phase - 0.5f;
        }
        blk_tuner.process(t, in, 0, DSP_BLOCK);
    }
    return n_reports;
}

/* Whether the tuner finds the pitch again after a word was damaged, idle or at a step of its refinement,
 * while a string sounds or after it. */
/* TRLC-LINKS: REQ-FW-070, REQ-FW-055 */
static int recovers(tuner_st *t, uint32_t *word, uint32_t wild)
{
    uint32_t part;
    for (part = 0; part <= PARTS; part++) {
        t->part = part;
        t->level.over = part & 1u;
        *word = wild;
        (void)play(t); /* (it may miss the first) */
        if (play(t) == 0u)
            return 0;
    }
    return 1;
}

/* TRLC-LINKS: REQ-FW-070, REQ-FW-055 */
int main(void)
{
    static const size_t words[] = {
        WORD(wpos), WORD(fpos), WORD(hpos), WORD(nhist), WORD(tau),
        WORD(refine), WORD(rtop), WORD(dec), WORD(part), WORD(level.now),
        WORD(level.mean), WORD(level.hum), WORD(level.peak), WORD(level.over), WORD(level.struck),
        WORD(level.named),
        WORD(per), WORD(power), WORD(tone), WORD(row), WORD(hz)};
    /* (the last two as numbers: 999 and infinity) */
    static const uint32_t wild[] = {5u, 6u, 0x400u, 0x10000u, 0x7FFFFFFFu, 0x80000000u, 0xFFFFFFFFu, 0x4479C000u, 0x7F800000u};
    tuner_st *t = calloc(1, sizeof(tuner_st)); /* (the sanitizer sees a word before or behind it) */
    uint32_t *state = (uint32_t *)t, k, w;
    if (!t || !blk_tuner.init(t))
        return 1;
    for (k = 0; k < 4u; k++)
        blk_tuner.param(t, k, tuner_p[k].def);
    blk_tuner.param(t, 1u, 1.0f);
    if (play(t) == 0u)
        return 2;
    for (k = 0; k < sizeof(words) / sizeof(words[0]); k++)
        for (w = 0; w < sizeof(wild) / sizeof(wild[0]); w++)
            if (!recovers(t, state + words[k], wild[w]))
                return (int)(10u + k); /* the word */
    free(t);
    return 0;
}
