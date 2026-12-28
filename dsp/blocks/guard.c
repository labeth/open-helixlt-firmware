/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * The guard of the outputs (2 in -> 2 out), for one place: the mix, before it goes to the outputs. It
 * turns both sides down together while one of them is above the ceiling. When the mix is far over full
 * scale, or is no number, it fades out and stays silent until the host opens it (COMMAND 1) or a new
 * graph comes. The figures are those of [guard] in limits.toml; dsp-tests tests/guard.rs compares.
 */
#include "block.h"
#include "blocks.h"
#include "dmath.h"
#include "engine.h"
#include "proto.h"

#define CEILING      0.95f
#define AIM          0.9499f                       /* so that no rounding passes the ceiling */
#define DONE         0.999f                        /* the way back is over (0.01 dB): the steps after it would
                                                    * be too small to change a float */
#define FAR_POWER    1.2589254e22f                 /* 221 dB over full scale, as a mean square */
#define MEAN_RATE    ((float)DSP_BLOCK / 960.0f)   /* a block of the 20 ms of the mean */
#define RELEASE      (1.0f / 4800.0f)              /* a sample of the 100 ms of the way back */
#define FADE         224u                          /* samples to silence: 4.7 ms */
#define OPEN_BLOCKS  30u                           /* 20 ms from silence to the full level */
#define HOLD_BLOCKS  375u                          /* it holds until 250 ms without a peak are over */
#define STEADY       0.03f                         /* a constant level that may stay: it does no harm */
#define STEADY_RATE  (6.2831853f / 1500.0f)        /* a block of its mean: a corner of 1 Hz */
#define GUARD_OPEN   1u                            /* COMMAND */

typedef struct guard_st {
    float turn;    /* the gain of the limiter, above 0 and at most 1 */
    float power;   /* mean square of the louder side, full scale 1 */
    float last[2]; /* what went out last */
    float mean[2]; /* the slow mean of what the limiter lets out */
    float level[2]; /* what is taken away of it now */
    float fit;     /* the gain that makes room for it, above 0 and at most 1 */
    uint32_t left; /* samples to silence */
    uint32_t rise; /* blocks to the full level after it was opened */
    uint32_t hold; /* blocks for which it still counts as holding */
    uint32_t state, told; /* GUARD_* */
} guard_st;

/* Not among the states of the nodes: they lie beside those of the sounds, and a sound that writes past
 * its own would reach the guard, which is there for just that sound. A graph has one guard. */
extern guard_st guard_own;
guard_st guard_own;

/* TRLC-LINKS: REQ-FW-361 */
static int guard_init(void *s)
{
    uint32_t k;
    (void)s;
    for (k = 0; k < g_eng.n_nodes && k < ENGINE_MAX_NODES; k++)
        if (g_eng.nodes[k].type == T_GUARD)
            return 0;
    mem_zero(&guard_own, (uint32_t)(sizeof(guard_own) / sizeof(uint32_t)));
    return 1;
}

/* A level that the limiter can have let out; for anything else, silence. */
/* TRLC-LINKS: REQ-FW-361 */
static float sound_level(float v) { return dm_fabs(v) <= CEILING ? v : 0.0f; }

/* A wild pointer reaches every place. What cannot be goes back to where it does no harm; a NaN fails every
 * comparison. (A power too high or a state that says shut only makes it silent.) */
/* TRLC-LINKS: REQ-FW-361 */
static void heal(guard_st *g)
{
    uint32_t side;
    if (!(g->turn > 0.0f && g->turn <= 1.0f))
        g->turn = 1.0f;
    if (!(g->power >= 0.0f))
        g->power = 0.0f;
    if (!(g->fit > 0.0f && g->fit <= 1.0f))
        g->fit = 1.0f;
    for (side = 0; side < 2u; side++) {
        g->last[side] = sound_level(g->last[side]);
        g->mean[side] = sound_level(g->mean[side]);
        g->level[side] = sound_level(g->level[side]);
    }
    g->left = dm_umin(g->left, FADE);
    g->rise = dm_umin(g->rise, OPEN_BLOCKS);
    g->hold = dm_umin(g->hold, HOLD_BLOCKS);
}

/* TRLC-LINKS: REQ-FW-235 */
static void guard_param(void *s, uint32_t i, float v)
{
    (void)s;
    (void)i;
    (void)v;
}

/* It fades in, and the limiter starts anew: what it held before is over. (While it only holds, too: the
 * host has bypassed the sound that was too loud, and the way back would take half a second.) */
/* TRLC-LINKS: REQ-FW-236 */
static void guard_event(void *s, uint32_t kind, const uint32_t *a, uint32_t n)
{
    guard_st *g = &guard_own;
    (void)s;
    if (kind != EV_COMMAND || n < 1u || a[0] != GUARD_OPEN || g->state == GUARD_QUIET)
        return;
    g->turn = 1.0f;
    g->rise = OPEN_BLOCKS;
    g->power = 0.0f;
    g->hold = 0;
    g->last[0] = g->last[1] = 0.0f;
    g->mean[0] = g->mean[1] = g->level[0] = g->level[1] = 0.0f;
    g->fit = 1.0f;
    g->state = g->told = GUARD_QUIET;
}

/* Written so that what is no number fails: a NaN fails every comparison, and an infinity on the quieter
 * side makes the sum one. */
/* TRLC-LINKS: REQ-FW-236 */
static int in_control(guard_st *g, float *const *in)
{
    float l = eng_power(in[0]), r = eng_power(in[1]);
    g->power += (dm_max(l, r) - g->power) * MEAN_RATE;
    return g->power <= FAR_POWER && dm_finite(l + r);
}

/* TRLC-LINKS: REQ-FW-235 */
static float highest(const float *x)
{
    float top = 0.0f;
    uint32_t k;
    for (k = 0; k < DSP_BLOCK; k++)
        top = dm_max(top, dm_fabs(x[k]));
    return top;
}

/* The way back is slow in dB at every depth: a wave far over the ceiling keeps its shape. Where a sample
 * would pass the ceiling, the gain goes to what the highest one of the block needs: one
 * division a block, and no later sample of the block passes either. */
/* TRLC-LINKS: REQ-FW-235 */
static void turn_down(guard_st *g, float *const *in, float *const *out, float top)
{
    float turn = g->turn, least = top > CEILING ? AIM / top : 1.0f;
    uint32_t k;
    for (k = 0; k < DSP_BLOCK; k++) {
        float l = in[0][k], r = in[1][k];
        turn += turn * (1.0f - turn) * RELEASE;
        if (dm_max(dm_fabs(l), dm_fabs(r)) * turn > CEILING)
            turn = least;
        out[0][k] = l * turn;
        out[1][k] = r * turn;
    }
    g->turn = turn;
}

/* After the limiter, so that it only makes the output quieter. */
/* TRLC-LINKS: REQ-FW-236 */
static void fade_in(guard_st *g, float *const *out)
{
    const float step = 1.0f / (float)(OPEN_BLOCKS * DSP_BLOCK);
    float from = (float)(OPEN_BLOCKS - g->rise) * (1.0f / (float)OPEN_BLOCKS);
    eng_ramp(out[0], DSP_BLOCK, from, step);
    eng_ramp(out[1], DSP_BLOCK, from, step);
    g->rise--;
}

/* TRLC-LINKS: REQ-FW-235 */
static void limit(guard_st *g, float *const *in, float *const *out)
{
    float top = dm_max(highest(in[0]), highest(in[1]));
    if (top > CEILING)
        g->hold = HOLD_BLOCKS;
    else if (g->hold > 0u)
        g->hold--;
    if (top <= CEILING && g->turn >= DONE) {
        g->turn = 1.0f;
        eng_copy(out[0], in[0], DSP_BLOCK);
        eng_copy(out[1], in[1], DSP_BLOCK);
    } else {
        turn_down(g, in, out, top);
    }
    if (g->rise > 0u)
        fade_in(g, out);
    g->state = g->hold > 0u ? GUARD_HOLDS : GUARD_QUIET;
}

/* The mean moves on by a block. Returns what of it is too much. */
/* TRLC-LINKS: REQ-FW-427 */
static float too_steady(float *mean, const float *x)
{
    float sum = 0.0f;
    uint32_t k;
    for (k = 0; k < DSP_BLOCK; k++)
        sum += x[k];
    *mean += (sum * (1.0f / (float)DSP_BLOCK) - *mean) * STEADY_RATE;
    return *mean - dm_clamp(*mean, -STEADY, STEADY);
}

/* x = (x - level) * fit, both on their way to new values */
/* TRLC-LINKS: REQ-FW-427 */
static void shift(float *x, const float *level, const float *fit)
{
    const float up = (level[1] - level[0]) * (1.0f / (float)DSP_BLOCK);
    const float wider = (fit[1] - fit[0]) * (1.0f / (float)DSP_BLOCK);
    float at = level[0], gain = fit[0];
    uint32_t k;
    for (k = 0; k < DSP_BLOCK; k++) {
        at += up;
        gain += wider;
        x[k] = (x[k] - at) * gain;
    }
}

/* A constant level heats a loudspeaker and is no sound. What goes beyond STEADY is taken away behind the
 * limiter, so that it is right for a mix far over the ceiling too, and the mix is made as much smaller as this
 * needs to stay below the ceiling. Tones from 64 Hz up pass bit for bit, whatever their level. */
/* TRLC-LINKS: REQ-FW-427, REQ-FW-235 */
static void take_steady(guard_st *g, float *const *out)
{
    float l[2] = {g->level[0], 0.0f}, r[2] = {g->level[1], 0.0f}, fit[2] = {g->fit, 1.0f};
    float most;
    l[1] = too_steady(&g->mean[0], out[0]);
    r[1] = too_steady(&g->mean[1], out[1]);
    most = dm_max(dm_fabs(l[1]), dm_fabs(r[1]));
    if (most > 0.0f)
        fit[1] = AIM / (CEILING + most);
    if (most > 0.0f || g->fit < 1.0f) {
        shift(out[0], l, fit);
        shift(out[1], r, fit);
    }
    g->level[0] = l[1];
    g->level[1] = r[1];
    g->fit = fit[1];
}

/* From the last good sample down to nothing: what comes in now is not used. */
/* TRLC-LINKS: REQ-FW-236 */
static void fade_out(guard_st *g, float *const *out)
{
    uint32_t k;
    for (k = 0; k < DSP_BLOCK; k++) {
        float w;
        if (g->left > 0u)
            g->left--;
        w = (float)g->left * (1.0f / (float)FADE);
        out[0][k] = g->last[0] * w;
        out[1][k] = g->last[1] * w;
    }
}

/* A report that finds no room is made after the next block. */
/* TRLC-LINKS: REQ-FW-237 */
static void tell(guard_st *g)
{
    uint32_t m[2];
    if (g->state == g->told)
        return;
    m[0] = g->state;
    m[1] = f2u(g->power);
    if (engine_report(MSG_GUARD, m, 2))
        g->told = g->state;
}

/* TRLC-LINKS: REQ-FW-235, REQ-FW-236 */
static void guard_proc(void *s, float *const *in, float *const *out, uint32_t n)
{
    guard_st *g = &guard_own;
    (void)s;
    (void)n;
    heal(g);
    if (g->state != GUARD_SHUT && !in_control(g, in)) {
        g->state = GUARD_SHUT;
        g->left = FADE;
    }
    if (g->state == GUARD_SHUT) {
        fade_out(g, out);
    } else {
        limit(g, in, out);
        take_steady(g, out);
        g->last[0] = out[0][DSP_BLOCK - 1u];
        g->last[1] = out[1][DSP_BLOCK - 1u];
    }
    tell(g);
}

const blk_class blk_guard = {T_GUARD, 2, 2, 0, 0, 2, guard_init, guard_param, guard_proc,
                             guard_event, 0, 0};
