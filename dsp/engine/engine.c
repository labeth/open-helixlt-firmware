/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * One audio block: transport, sequencer, every node, the graph fade used for preset changes, the
 * output mute, meters and the load report. docs/dsp-engine.md describes the behaviour.
 */
#include "engine.h"
#include "dmath.h"
#include "proto.h"

engine g_eng;
float g_buf[BUF_COUNT][DSP_BLOCK];

/* Blocks without a new frame of the host's program until the outputs fall silent: 1 s. Its longest pass is
 * 10 ms, and it starts a DSP again that has said nothing for 0.6 s. */
#define HOST_SILENT 1500u

/* Step of the output mute: 8 blocks (5.3 ms) each way. */
#define MUTE_STEP       0.125f
#define CYCLES_PER_US   450u

#ifdef DSP_HOST
/* TRLC-LINKS: REQ-FW-004 */
void eng_copy(float *dst, const float *src, uint32_t n)
{
    uint32_t k;
    for (k = 0; k < n; k++)
        dst[k] = src[k];
}

/* TRLC-LINKS: REQ-FW-004 */
void eng_add(float *dst, const float *src, uint32_t n)
{
    uint32_t k;
    for (k = 0; k < n; k++)
        dst[k] = dst[k] + src[k];
}

/* TRLC-LINKS: REQ-FW-053 */
void eng_ramp(float *p, uint32_t n, float g0, float dg)
{
    uint32_t k;
    float g = g0;
    for (k = 0; k < n; k++) {
        p[k] = p[k] * g;
        g += dg;
    }
}

/* TRLC-LINKS: REQ-FW-120 */
uint32_t eng_ramps(moving *p, const ramp_call *to, uint32_t moves)
{
    uint32_t i, landed = 0;
    for (i = 0; moves > 0u && i < BLK_MAX_PARAMS; i++, p++) {
        if (p->left == 0u)
            continue;
        moves--;
        p->left--;
        landed += p->left == 0u;
        p->cur = p->left == 0u ? p->to : p->cur + p->step;
        to->param(to->st, i, p->cur);
    }
    return landed;
}

/* (two samples at a time, as the assembly) */
/* TRLC-LINKS: REQ-FW-008, REQ-FW-449 */
void eng_fade(float *y, float **in, const gain_way *gain, uint32_t n)
{
    const float step = gain->step + gain->step;
    uint32_t i, k;
    for (i = 0; i < n; i++, y += DSP_BLOCK) {
        float g = gain->from, g1 = g + gain->step;
        for (k = 0; k < DSP_BLOCK; k += 2u) {
            y[k] = in[i][k] * g;
            y[k + 1u] = in[i][k + 1u] * g1;
            g += step;
            g1 += step;
        }
        in[i] = y;
    }
}

/* TRLC-LINKS: REQ-FW-236, REQ-FW-238 */
float eng_power(const float *x)
{
    float even = 0.0f, odd = 0.0f;
    uint32_t k;
    for (k = 0; k < DSP_BLOCK; k += 2u) {
        even += x[k] * x[k];
        odd += x[k + 1u] * x[k + 1u];
    }
    return (even + odd) * (1.0f / (float)DSP_BLOCK);
}

/* (two samples at a time, as the assembly: the gains of the odd ones go their own way) */
/* TRLC-LINKS: REQ-FW-008, REQ-FW-449 */
void eng_mix(float *y, const float *dry, const gain_way *gains)
{
    float g = gains[0].from, dg = gains[0].step, w = gains[1].from, dw = gains[1].step;
    float g1 = g + dg, w1 = w + dw;
    uint32_t k;
    dg += dg;
    dw += dw;
    for (k = 0; k < DSP_BLOCK; k += 2u) {
        y[k] = y[k] * g + dry[k] * w;
        y[k + 1u] = y[k + 1u] * g1 + dry[k + 1u] * w1;
        g += dg;
        g1 += dg;
        w += dw;
        w1 += dw;
    }
}
#endif

/* TRLC-LINKS: REQ-FW-001, REQ-FW-004 */
void engine_init(void)
{
    mem_zero(&g_eng, (uint32_t)(sizeof(g_eng) / sizeof(uint32_t)));
    mem_zero(g_buf, (uint32_t)(sizeof(g_buf) / sizeof(uint32_t)));
    call_start();
    g_eng.master = 1.0f;
    g_eng.mute_g = 1.0f;
    volume_start(0);
    graph_clear();
    res_reset_all();
    proto_reset();
    route_reset();
    seq_reset();
    transport_reset();
}

/* TRLC-LINKS: REQ-FW-071 */
void engine_mute(int on)
{
    g_eng.mute = on ? 1u : 0u;
}

/* Its hardware sends the last frames again by itself, valid ones, so only their number tells that the program
 * made a new one. */
/* TRLC-LINKS: REQ-FW-426 */
void engine_host(uint32_t frame)
{
    if (frame != g_eng.host_frame)
        g_eng.host_gone = 0;
    else if (g_eng.host_gone < HOST_SILENT)
        g_eng.host_gone++;
    g_eng.host_frame = frame;
}

/* TRLC-LINKS: REQ-FW-053 */
void graph_fade(float to, uint32_t blocks)
{
    g_eng.master_step = (to - g_eng.master) / (float)blocks;
    g_eng.master_left = blocks;
}

/* ---- meters ---- */

/* TRLC-LINKS: REQ-FW-121 */
static void measure(uint32_t i)
{
    const float *b = buf_at(g_eng.meter_ids[i]);
    float pk = g_eng.meter_peak[i], sq = g_eng.meter_sq[i];
    uint32_t k;
    for (k = 0; k < DSP_BLOCK; k++) {
        pk = dm_max(pk, dm_fabs(b[k]));
        sq += b[k] * b[k];
    }
    g_eng.meter_peak[i] = pk;
    g_eng.meter_sq[i] = sq;
}

/* TRLC-LINKS: REQ-FW-121 */
static void report_levels(uint32_t count)
{
    uint32_t msg[1 + 3 * ENGINE_MAX_METERS], *m = msg + 1, i;
    float nsamp = (float)(g_eng.meter_count * DSP_BLOCK);
    msg[0] = count;
    for (i = 0; i < count; i++, m += 3) {
        m[0] = g_eng.meter_ids[i];
        m[1] = f2u(g_eng.meter_peak[i]);
        m[2] = f2u(dm_sqrt(g_eng.meter_sq[i] / nsamp));
        g_eng.meter_peak[i] = 0.0f;
        g_eng.meter_sq[i] = 0.0f;
    }
    (void)engine_report(MSG_METERS, msg, 1u + 3u * count);
    g_eng.meter_count = 0;
}

/* (a sound can write over their number) */
/* TRLC-LINKS: REQ-FW-121, REQ-FW-055 */
static void meters(void)
{
    uint32_t i, count = dm_umin(g_eng.n_meters, ENGINE_MAX_METERS);
    if (count == 0u || g_eng.meter_period == 0u)
        return;
    for (i = 0; i < count; i++)
        measure(i);
    if (++g_eng.meter_count >= g_eng.meter_period)
        report_levels(count);
}

/* ---- the block ---- */

/* The gain of everything the graph sends out, moved on by one block: the graph fade times the
 * mute. */
/* TRLC-LINKS: REQ-FW-053, REQ-FW-071, REQ-FW-426 */
static float step_gain(void)
{
    const int silent = g_eng.mute || g_eng.host_gone >= HOST_SILENT;
    if (g_eng.master_left > 0u) {
        g_eng.master_left--;
        g_eng.master = dm_clamp(g_eng.master + g_eng.master_step, 0.0f, 1.0f);
    }
    g_eng.mute_g = dm_clamp(g_eng.mute_g + (silent ? -MUTE_STEP : MUTE_STEP), 0.0f, 1.0f);
    return g_eng.master * g_eng.mute_g;
}

/* TRLC-LINKS: REQ-FW-053, REQ-FW-071 */
static void fade(uint32_t from, uint32_t to, float g0, float g1)
{
    uint32_t i;
    float dg = (g1 - g0) * (1.0f / (float)DSP_BLOCK);
    if (g0 >= 1.0f && g1 >= 1.0f)
        return;
    for (i = from; i < to; i++)
        eng_ramp(g_buf[i], DSP_BLOCK, g0, dg);
}

/* The converter outputs that this DSP sends: none of DSP 1, and 8 to 15 only when the host lets it. */
/* TRLC-LINKS: REQ-FW-432 */
static uint32_t outputs_end(void)
{
    if (g_eng.dsp == 1u)
        return BUF_HW_OUT;
    return g_eng.dsp == 2u && !(g_eng.pins & PINS_OUTPUTS_B) ? BUF_HW_OUT + 8u : BUF_USB_IN;
}

/* What the graph sends out, from gain g0 to g1 over the block, and the converter outputs by the volume as well. */
/* TRLC-LINKS: REQ-FW-053, REQ-FW-071, REQ-FW-432 */
static void fade_outputs(float g0, float g1)
{
    const float v0 = volume_now(), v1 = volume_step();
    fade(BUF_HW_OUT, outputs_end(), g0 * v0, g1 * v1);
    fade(BUF_USB_OUT, BUF_LINK_IN, g0, g1);
    fade(BUF_LINK_OUT, BUF_LINK_OUT + LINK_CH, g0, g1);
}

/* The fade-out before GRAPH_BEGIN is over after its silent blocks. */
/* TRLC-LINKS: REQ-FW-053 */
static void step_busy(void)
{
    if (!g_eng.busy || g_eng.master_left > 0u)
        return;
    if (g_eng.tail_left == 0u)
        g_eng.busy = 0;
    else
        g_eng.tail_left--;
}

/* What goes out of a DSP begins every block as silence. Whatever keeps a node from running, its output is then
 * silent, and not the block before over and over. (g_eng.dsp is 0 in the test image: all of them.) */
/* TRLC-LINKS: REQ-FW-422 */
static void clear_outputs(void)
{
    if (g_eng.dsp != 1u)
        mem_zero(g_buf[BUF_HW_OUT], (BUF_USB_IN - BUF_HW_OUT) * DSP_BLOCK);
    if (g_eng.dsp != 2u)
        mem_zero(g_buf[BUF_LINK_OUT], LINK_CH * DSP_BLOCK);
    if (g_eng.dsp == 0u || (g_eng.dsp == 1u && (g_eng.pins & PINS_USB)))
        mem_zero(g_buf[BUF_USB_OUT], (BUF_LINK_IN - BUF_USB_OUT) * DSP_BLOCK);
}

/* Clears the buffers that several nodes add to. A sound can write over the list and its length: no word
 * outside the buffers is written then. */
/* TRLC-LINKS: REQ-FW-004, REQ-FW-055 */
static void zero_buffers(void)
{
    uint32_t i, count = dm_umin(g_eng.n_zero, BUF_COUNT);
    for (i = 0; i < count; i++)
        mem_zero(buf_at(g_eng.zero_list[i]), DSP_BLOCK);
}

/* TRLC-LINKS: REQ-FW-001, REQ-FW-004 */
static void run_graph(void)
{
    uint32_t i, count = graph_count();
    clear_outputs();
    zero_buffers();
    route_begin();
    for (i = 0; i < count; i++)
        node_run(i);
    mem_zero(g_buf[BUF_ZERO], DSP_BLOCK);
    route_meters();
}

/* A graph being built does not run, not even muted: its nodes start from the state they were
 * set up with, at the block the activation was due in (GRAPH_END), and silence goes out. A
 * fade-out for a pending GRAPH_BEGIN plays out. */
/* TRLC-LINKS: REQ-FW-001, REQ-FW-004 */
/* ENGMODEL-LINKS: DO-FW-AUDIO-BLOCK */
void engine_block(void)
{
    int runs = g_eng.building != 1u;
    float g0 = g_eng.master * g_eng.mute_g, g1;
    acc_kick();
    transport_prepare();
    seq_block(runs);
    if (runs)
        run_graph();
    g1 = step_gain();
    fade_outputs(runs ? g0 : 0.0f, runs ? g1 : 0.0f);
    step_busy();
    meters();
    level_age();
    transport_advance();
    g_eng.blocks++;
    g_eng.idle_left = graph_count();
}

/* TRLC-LINKS: REQ-FW-053 */
void engine_skip_block(void)
{
    acc_kick(); /* the runs keep one per block: a channel's outputs stay two blocks behind */
    transport_prepare();
    seq_block(0);
    (void)step_gain();
    (void)volume_now();
    (void)volume_step();
    step_busy();
    transport_advance();
    g_eng.blocks++;
}

/* ---- load ---- */

/* What a report tells of its own period starts anew. */
/* TRLC-LINKS: REQ-FW-121 */
static void begin_period(void)
{
    g_eng.link_gap_max = 0;
    g_eng.idle_max = 0;
    g_eng.span_max = 0;
    g_eng.step_max = 0;
    g_eng.reach_max = 0;
    g_eng.load_count = 0;
    g_eng.load_sum = 0.0f;
    g_eng.load_peak = 0.0f;
}

/* TRLC-LINKS: REQ-FW-121 */
static void report_load(void)
{
    uint32_t m[19];
    m[0] = f2u(g_eng.load_sum / (float)g_eng.load_count);
    m[1] = f2u(g_eng.load_peak);
    m[2] = g_eng.overruns;
    m[3] = g_eng.blocks;
    /* longest time between two host-link services (the TX refill) over the period: OHL's
     * keepalive (20 ms) holds while this stays well under it */
    m[4] = g_eng.link_gap_max / CYCLES_PER_US;
    m[5] = g_eng.dropped; /* since boot */
    m[6] = g_eng.link_missed;
    m[7] = g_eng.link_waited;
    m[8] = g_eng.link_wait_max;
    m[9] = g_eng.graph_late;
    m[10] = g_eng.link_dropped;
    m[11] = g_eng.msg_late;
    m[12] = g_eng.skipped;
    m[13] = g_eng.skipped_build;
    m[14] = g_eng.idle_max / CYCLES_PER_US;
    /* longest time from the start of a period until its outputs were out: a message that was
     * being handled then counts, unlike in the load */
    m[15] = g_eng.span_max;
    m[16] = g_eng.step_max;
    m[17] = g_eng.reach_max;
    m[18] = g_eng.lost;
    (void)engine_report(MSG_LOAD, m, 19);
    begin_period();
}

/* TRLC-LINKS: REQ-FW-121 */
void engine_load_every(uint32_t blocks)
{
    g_eng.load_period = blocks;
    begin_period();
}

/* TRLC-LINKS: REQ-FW-121, REQ-FW-204 */
void engine_load(uint32_t busy_cycles, uint32_t block_cycles)
{
    float l = 100.0f * (float)busy_cycles / (float)block_cycles;
    if (busy_cycles > block_cycles) {
        g_eng.overruns++;
        watch_overrun();
    }
    g_eng.load_sum += l;
    g_eng.load_peak = dm_max(g_eng.load_peak, l);
    if (g_eng.load_period && ++g_eng.load_count >= g_eng.load_period)
        report_load();
}
