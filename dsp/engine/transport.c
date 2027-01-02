/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * The transport: 16th-note steps advanced block by block, exact over any length (block.h
 * transport), following the host's clock.
 */
#include "dmath.h"
#include "engine.h"
#include "proto.h"

transport g_clock;
/* What sounds are given (block.h). The engine only writes it, so a sound that changes it misleads sounds at most. */
transport g_tp;

#define UNITS_F   720000000.0f /* TP_UNITS_PER_STEP */
#define POS_MAX   16777216.0f  /* the last position a float counts in whole steps */

/* TRLC-LINKS: REQ-FW-003, REQ-FW-055 */
static void share(void)
{
    g_tp = g_clock;
}

/* TRLC-LINKS: REQ-FW-003 */
void transport_reset(void)
{
    static const transport stopped = {
        .bpm = 120.0f, .inc = 120.0f * 4.0f / (60.0f * DSP_FS_F), .mbpm = 120000u};
    g_clock = stopped;
    share();
}

/* Swing offset (units) of step s. */
/* TRLC-LINKS: REQ-FW-073 */
static uint32_t swing_of(uint32_t s)
{
    return (s & 1u) ? (uint32_t)(g_clock.swing * UNITS_F) : 0u;
}

/* A jump to position pos; it starts the step with the swing as it is now. */
/* TRLC-LINKS: REQ-FW-003 */
static void jump(float pos)
{
    uint32_t whole = (uint32_t)dm_floor(pos);
    g_clock.slew = 0;
    g_clock.step = whole;
    g_clock.sw_step = swing_of(whole);
    g_clock.rem = (uint32_t)((pos - (float)whole) * UNITS_F);
    if (g_clock.rem >= TP_UNITS_PER_STEP)
        g_clock.rem = TP_UNITS_PER_STEP - 1u;
}

/* The host's position (MIDI clock, tap tempo) as a phase reference: a small error is slewed
 * away over the next blocks (no step is skipped or repeated), one over 2 steps is a jump. */
/* TRLC-LINKS: REQ-FW-003 */
static void follow(float pos)
{
    uint32_t whole = (uint32_t)dm_floor(pos);
    float err = (float)(int32_t)(whole - g_clock.step) +
                ((pos - (float)whole) - (float)g_clock.rem * (1.0f / UNITS_F));
    if (dm_fabs(err) > 2.0f)
        jump(pos);
    else
        g_clock.slew = (int32_t)(err * UNITS_F);
}

/* TRLC-LINKS: REQ-FW-003, REQ-FW-073 */
void transport_set(uint32_t flags, float bpm, float swing, float pos)
{
    uint32_t was = g_clock.playing;
    pos = dm_clamp(pos, 0.0f, POS_MAX);
    g_clock.bpm = dm_clamp(bpm, 20.0f, 400.0f);
    g_clock.mbpm = (uint32_t)(g_clock.bpm * 1000.0f + 0.5f);
    g_clock.swing = dm_clamp(swing, 0.0f, 0.5f);
    g_clock.inc = g_clock.bpm * 4.0f / (60.0f * DSP_FS_F);
    g_clock.playing = (flags & TP_PLAY) ? 1u : 0u;
    if (!g_clock.playing)
        g_clock.slew = 0;
    if (flags & TP_SET_POSITION)
        jump(pos);
    else if ((flags & TP_SYNC) && was && g_clock.playing)
        follow(pos);
    g_clock.frac = (float)g_clock.rem * (1.0f / UNITS_F);
    g_clock.started = (!was && g_clock.playing) ? 1u : 0u;
    share();
    graph_tempo();
    graph_part_event(PROTO_NONE, EV_TRANSPORT, 0, 0);
}

/* The correction of this block: at most 1/64 of its length. */
/* TRLC-LINKS: REQ-FW-003 */
static int32_t correction(uint32_t span)
{
    int32_t lim = (int32_t)(span >> 6);
    if (g_clock.slew > lim)
        return lim;
    return g_clock.slew < -lim ? -lim : g_clock.slew;
}

/* Lists step s, the n-th of this block, whose start lies d units into the block's `span` units: at
 * sample ceil(d / (span / DSP_BLOCK)), and span = DSP_BLOCK x mbpm unless a correction runs. */
/* TRLC-LINKS: REQ-FW-003 */
static void trigger(uint32_t n, uint32_t s, uint32_t d, uint32_t span)
{
    uint32_t off = g_clock.adj == 0 ? (d + g_clock.mbpm - 1u) / g_clock.mbpm
                                 : (d * (uint32_t)DSP_BLOCK + span - 1u) / span;
    g_clock.trig_off[n] = off < DSP_BLOCK ? off : DSP_BLOCK - 1u;
    g_clock.trig_step[n] = s;
}

/* Lists the step boundaries in this block, exactly: the block covers [rem, rem + span) units
 * after the start of step g_clock.step (half open, so a boundary at the start belongs to this
 * block); odd steps start later by swing x one step. All values fit 32 bits: a block spans at
 * most 32 x 400 000 units, a step 720 000 000. */
/* TRLC-LINKS: REQ-FW-003, REQ-FW-073 */
static void list_steps(void)
{
    uint32_t k, b, span, n = 0;
    g_clock.trig_n = 0;
    g_clock.adj = 0;
    if (!g_clock.playing || g_clock.mbpm == 0u)
        return;
    span = (uint32_t)DSP_BLOCK * g_clock.mbpm;
    g_clock.adj = correction(span);
    span = (uint32_t)((int32_t)span + g_clock.adj);
    g_clock.frac = (float)g_clock.rem * (1.0f / UNITS_F);
    for (k = 0; k < 2u; k++) { /* the present step (a swung one starts late) and the next */
        b = k == 0u ? g_clock.sw_step : TP_UNITS_PER_STEP + swing_of(g_clock.step + 1u);
        if (b >= g_clock.rem && b - g_clock.rem < span)
            trigger(n++, g_clock.step + k, b - g_clock.rem, span);
    }
    g_clock.trig_n = n;
}

/* TRLC-LINKS: REQ-FW-003, REQ-FW-055 */
void transport_prepare(void)
{
    list_steps();
    share();
}

/* TRLC-LINKS: REQ-FW-003, REQ-FW-073 */
static void go_on(void)
{
    g_clock.rem += (uint32_t)((int32_t)((uint32_t)DSP_BLOCK * g_clock.mbpm) + g_clock.adj);
    g_clock.slew -= g_clock.adj;
    while (g_clock.rem >= TP_UNITS_PER_STEP) {
        g_clock.rem -= TP_UNITS_PER_STEP;
        g_clock.step++;
        g_clock.sw_step = swing_of(g_clock.step);
    }
}

/* TRLC-LINKS: REQ-FW-003, REQ-FW-055 */
void transport_advance(void)
{
    g_clock.started = 0;
    if (g_clock.playing)
        go_on();
    share();
}

/* TRLC-LINKS: REQ-FW-001 */
float transport_phase(float period_steps)
{
    float p = ((float)(g_clock.step % 48u) + (float)g_clock.rem * (1.0f / UNITS_F)) / period_steps;
    return p - dm_floor(p);
}
