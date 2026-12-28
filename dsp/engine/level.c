/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * How loud each sound is: one that is far too loud, or gives out what is no number, is bypassed before
 * it can spoil what comes after it; the levels now and a second or two ago tell the host which sound grew
 * when the guard of the outputs (blocks/guard.c) has shut.
 */
#include "engine.h"
#include "dmath.h"
#include "module.h"
#include "proto.h"

#define LOUD_POWER   3.9810717e20f                 /* 206 dB over full scale, as a mean square */
#define MEAN_RATE    ((float)DSP_BLOCK / 960.0f)   /* a block of the 20 ms of the mean */
#define AGE_BLOCKS   1500u                         /* 1 s */
#define NO_LEVEL     (-1.0f)
#define REPORT_WORDS (1u + 3u * ENGINE_MAX_NODES)

static uint32_t turn; /* 0 .. AGE_BLOCKS - 1: the node whose level is kept in this block */

/* TRLC-LINKS: REQ-FW-237 */
void level_start(node *nd)
{
    nd->power = 0.0f;
    nd->before[0] = nd->before[1] = NO_LEVEL;
}

/* One node in each block, so that the work is spread; each comes again after a second. */
/* TRLC-LINKS: REQ-FW-237 */
void level_age(void)
{
    if (turn < graph_count()) {
        node *nd = &g_eng.nodes[turn];
        nd->before[1] = nd->before[0];
        nd->before[0] = nd->power;
    }
    turn = turn + 1u == AGE_BLOCKS ? 0u : turn + 1u;
}

/* Its outputs are silent for this block, and it is bypassed from the next one on. Told is the first output with a
 * NaN or an infinity, or how loud it was. (x * 0 is NaN for both.) */
/* TRLC-LINKS: REQ-FW-215, REQ-FW-238 */
static DSP_NOINLINE void stop_sound(node *nd, uint32_t n_out)
{
    uint32_t i, k, bad = n_out, place = (uint32_t)(nd - g_eng.nodes);
    for (i = 0; i < n_out; i++) {
        float *y = node_out(nd, i), sum = 0.0f;
        for (k = 0; k < DSP_BLOCK; k++)
            sum += y[k] * 0.0f;
        if (bad == n_out && !(sum == 0.0f))
            bad = i;
        mem_zero(y, DSP_BLOCK);
    }
    if (bad < n_out)
        graph_fault(place, FAULT_NOT_FINITE, bad);
    else
        graph_fault(place, FAULT_LOUD, f2u(nd->power));
    nd->power = 0.0f;
}

/* `ran`: the sound had a part in this block. (A NaN fails every comparison. What a sound passes on
 * that did not run is not its own; a level that is no number is not kept either way.) */
/* TRLC-LINKS: REQ-FW-215, REQ-FW-238, REQ-FW-450 */
void level_check(node *nd, int ran)
{
    float now = 0.0f;
    uint32_t i, n_out = node_outs(nd);
    for (i = 0; i < n_out; i++)
        now += eng_power(node_out(nd, i));
    nd->power += (now - nd->power) * MEAN_RATE;
    if (nd->power <= LOUD_POWER)
        return;
    if (ran)
        stop_sound(nd, n_out);
    else if (!dm_finite(nd->power))
        nd->power = 0.0f;
}

/* TRLC-LINKS: REQ-FW-237 */
void level_report(void)
{
    static uint32_t m[REPORT_WORDS]; /* (too much for the stack) */
    uint32_t len = 1u, i, count = graph_count();
    for (i = 0; i < count && len <= REPORT_WORDS - 3u; i++) {
        const node *nd = &g_eng.nodes[i];
        if (nd->type < T_MODULE)
            continue;
        m[len] = nd->slot;
        m[len + 1u] = f2u(nd->power);
        m[len + 2u] = f2u(nd->before[1]);
        len += 3u;
    }
    m[0] = len / 3u;
    (void)engine_report(MSG_NODE_LEVELS, m, len);
}
