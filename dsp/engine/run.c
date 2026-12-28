/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * One node for one block: parameter ramps (call.c), bypass with crossfade or trails, and its outputs into
 * the graph's buffers (NF_ADD: mixed in).
 */
#include "dmath.h"
#include "engine.h"
#include "module.h"
#include "proto.h"

typedef float *const *channels;

float tmp_out[BLK_MAX_IO][DSP_BLOCK];
static float tmp_in[BLK_MAX_IO][DSP_BLOCK];

/* A gain that moved is where it went to. */
/* TRLC-LINKS: REQ-FW-008, REQ-FW-449 */
static inline void land(float *g, float *step)
{
    if (*step != 0.0f)
        *g = *step > 0.0f ? 1.0f : 0.0f;
    *step = 0.0f;
}

/* The gains go on by a block, for as long as one moves; those that stand have a step of 0. */
/* TRLC-LINKS: REQ-FW-008, REQ-FW-449 */
static inline void step_gains(node *nd)
{
    nd->wet += nd->wet_step;
    nd->in_g += nd->in_step;
    nd->out_g += nd->out_step;
    if (--nd->wet_left == 0u) {
        land(&nd->wet, &nd->wet_step);
        land(&nd->in_g, &nd->in_step);
        land(&nd->out_g, &nd->out_step);
    }
}

/* The input fades: trails, and the way back from them. */
/* TRLC-LINKS: REQ-FW-008, REQ-FW-449 */
static inline void fade_inputs(const node *nd, float **in, const gain_way *gain)
{
    uint32_t n_in = node_ins(nd);
    if (gain->step == 0.0f && gain->from >= 1.0f)
        return;
    if (n_in > 0u)
        eng_fade(tmp_in[0], in, gain, n_in);
}

/* A bypassed node passes on its inputs (graph.c, connect). */
/* TRLC-LINKS: REQ-FW-008 */
static DSP_NOINLINE void run_dry(const node *nd, uint32_t n_out)
{
    uint32_t i;
    for (i = 0; i < n_out; i++)
        eng_copy(node_out(nd, i), buf_at(nd->in[i]), DSP_BLOCK);
}

/* The gains over this block: of the inputs, of the sound's output, and of the dry signal, which gets what the
 * sound lacks. */
/* TRLC-LINKS: REQ-FW-008, REQ-FW-449 */
static inline void ways_of(node *nd, gain_way *ways)
{
    const float each = 1.0f / (float)DSP_BLOCK;
    ways[0].from = nd->in_g;
    ways[0].step = nd->in_step * each;
    ways[1].from = nd->out_g;
    ways[1].step = nd->out_step * each;
    ways[2].from = 1.0f - nd->wet;
    ways[2].step = -nd->wet_step * each;
    step_gains(nd);
}

/* A sound that only rings on: it gets the silent buffer, as an input that nothing is connected to does, and the
 * signal passes beside it. */
/* TRLC-LINKS: REQ-FW-008, REQ-FW-449 */
static inline void run_ringing(node *nd, float **in, channels out, uint32_t n_out)
{
    uint32_t i;
    for (i = 0; i < BLK_MAX_IO; i++)
        in[i] = g_buf[BUF_ZERO];
    call_process(nd, in, out);
    for (i = 0; i < n_out; i++)
        eng_add(node_out(nd, i), buf_at(nd->in[i]), DSP_BLOCK);
}

/* A node that goes from one mode to another. */
/* TRLC-LINKS: REQ-FW-008, REQ-FW-449 */
static inline void run_mixed(node *nd, float **in, channels out, uint32_t n_out)
{
    gain_way ways[3];
    uint32_t i;
    ways_of(nd, ways);
    fade_inputs(nd, in, &ways[0]);
    call_process(nd, in, out);
    for (i = 0; i < n_out; i++)
        eng_mix(node_out(nd, i), buf_at(nd->in[i]), &ways[1]);
}

/* TRLC-LINKS: REQ-FW-004 */
static void store(const node *nd, uint32_t n_out)
{
    uint32_t i;
    for (i = 0; i < n_out; i++) {
        float *dst = buf_at(nd->out[i]);
        if (nd->flags & NF_ADD)
            eng_add(dst, tmp_out[i], DSP_BLOCK);
        else
            eng_copy(dst, tmp_out[i], DSP_BLOCK);
    }
}

/* Where the sound reads and writes: arrays for the sound, which can change them. */
/* TRLC-LINKS: REQ-FW-001, REQ-FW-004 */
static inline void channels_of(const node *nd, float **in, float **out)
{
    uint32_t i;
    for (i = 0; i < BLK_MAX_IO; i++)
        in[i] = buf_at(nd->in[i]);
    if (nd->direct) /* (asked once: four times would cost some 15 cycles for every node) */
        for (i = 0; i < BLK_MAX_IO; i++)
            out[i] = buf_at(nd->out[i]);
    else
        for (i = 0; i < BLK_MAX_IO; i++)
            out[i] = tmp_out[i];
}

/* TRLC-LINKS: REQ-FW-001, REQ-FW-004, REQ-FW-008, REQ-FW-450 */
static void process(node *nd)
{
    float *in[BLK_MAX_IO], *out[BLK_MAX_IO];
    uint32_t n_out = node_outs(nd);
    int ran = nd->bypass != BYP_BYPASS || nd->out_g > 0.0f;
    channels_of(nd, in, out);
    if (!ran) {
        nd->wet_left = 0; /* (bypassed once more) */
        run_dry(nd, n_out);
    } else if (nd->wet_left > 0u) {
        run_mixed(nd, in, out, n_out);
    } else if (nd->wet >= 1.0f) {
        call_process(nd, in, out);
    } else {
        run_ringing(nd, in, out, n_out);
    }
    if (nd->type >= T_MODULE)
        level_check(nd, ran);
    if (!nd->direct)
        store(nd, n_out);
}

/* TRLC-LINKS: REQ-FW-001, REQ-FW-204, REQ-FW-214 */
void node_run(uint32_t i)
{
    node *nd = &g_eng.nodes[i];
    uint32_t t = hw_cycles();
    route_enter(i);
    call_ramps(nd);
    process(nd);
    route_leave();
    if (nd->bypass == BYP_BYPASS && nd->wet_left == 0u)
        route_silence(i); /* the notes it left on */
    nd->cycles = hw_cycles() - t;
}
