/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Test entry points, compiled for the SHARC (simulator) and for the build host (reference).
 * Float arguments and results travel as their bit patterns. */
#include <stdint.h>
#include "dmath.h"
#include "module.h"

typedef union { float f; uint32_t u; } shim_fu;
/* TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003 */
static float uf(uint32_t u) { shim_fu x; x.u = u; return x.f; }
/* TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003 */
static uint32_t fu(float f) { shim_fu x; x.f = f; return x.u; }

/* A sound's `param` that writes down each call: st is {calls, i, v, i, v...}. */
/* TRLC-LINKS: REQ-FW-120 */
void shim_note_param(void *st, uint32_t i, float v)
{
    uint32_t *note = st;
    note[1u + 2u * note[0]] = i;
    note[2u + 2u * note[0]] = fu(v);
    note[0]++;
}

/* op: 0 exp2, 1 log2, 2 sin, 3 sqrt, 4 db2lin */
/* TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003 */
uint32_t shim_math(uint32_t op, uint32_t x)
{
    float v = uf(x);
    switch (op) {
    case 0: return fu(dm_exp2(v));
    case 1: return fu(dm_log2(v));
    case 2: return fu(dm_sin(v));
    case 3: return fu(dm_sqrt(v));
    default: return fu(dm_db2lin(v));
    }
}

/* ---- engine ---- */
#include "engine.h"

/* The board's arenas in DDR2 (engine/board_dsp.h, which needs the register headers that the test
 * image does not use; tools/ddr2_check.py compares them), as hw_main.c sets them up. */
/* TRLC-LINKS: REQ-FW-001, REQ-FW-122 */
void shim_init(void)
{
    engine_init();
    volume_start(0x3F800000u); /* full: what a test says of a level is then the graph's own */
#ifndef DSP_HOST
    mem_set_ext((uint32_t *)0x00200000u, 0x00100000u);
    mem_set_res((uint32_t *)0x00320000u, 0x00100000u);
    mem_set_loop((uint32_t *)0x00420000u, 0x005E0000u);
#endif
}

/* What a module can do: the words behind the list of nodes, the count among them, now look like one more
 * node, of slot `slot` and with a bypass ramp of `left` blocks. */
/* TRLC-LINKS: REQ-FW-001, REQ-FW-055 */
void shim_extra_node(uint32_t slot, uint32_t left)
{
    node extra = g_eng.nodes[ENGINE_MAX_NODES - 1];
    uint32_t n_zero = g_eng.n_zero; /* (a node reaches as far as that; what a wrong one does is not asked here) */
    extra.slot = slot;
    extra.wet_left = left;
    mem_copy(&g_eng.n_nodes, &extra, sizeof(node) / sizeof(uint32_t));
    g_eng.n_nodes = ENGINE_MAX_NODES + 1u;
    g_eng.n_zero = n_zero;
}

/* The blocks that its ramp has left. */
/* TRLC-LINKS: REQ-FW-001, REQ-FW-055 */
uint32_t shim_extra_left(void)
{
    node extra;
    mem_copy(&extra, &g_eng.n_nodes, sizeof(node) / sizeof(uint32_t));
    return extra.wet_left;
}

/* What a wild pointer of a sound can do: a word of the state of the outputs' guard. */
/* TRLC-LINKS: REQ-FW-361 */
uint32_t shim_spoil_guard(uint32_t word, uint32_t value)
{
    extern struct guard_st guard_own;
    ((uint32_t *)&guard_own)[word] = value;
    return 0;
}

/* A class of the first sound with one buffer more than a sound can have, each far too loud: how many the
 * check of the levels silences. */
/* TRLC-LINKS: REQ-FW-238, REQ-FW-055 */
uint32_t shim_silenced(void)
{
    node *nd = &g_eng.nodes[0];
    blk_class spoilt = *nd->cls;
    uint32_t i, k, silent = 0;
    for (i = 0; i < BUF_COUNT; i++)
        for (k = 0; k < DSP_BLOCK; k++)
            g_buf[i][k] = 1.0e15f;
    for (i = 0; i < BLK_MAX_IO; i++)
        nd->out[i] = BUF_GENERAL + i;
    nd->direct = 1u;
    spoilt.n_out = BLK_MAX_IO + 1u;
    nd->cls = &spoilt;
    level_check(nd, 1);
    for (i = 0; i < BUF_COUNT; i++)
        silent += g_buf[i][0] == 0.0f;
    graph_clear(); /* its class ends here; and it silences every buffer */
    return silent;
}

/* What a sound can do that writes over its neighbour in the resource store: word k of resource id. Gives the
 * old word. */
/* TRLC-LINKS: REQ-FW-201, REQ-FW-055 */
uint32_t shim_poke(uint32_t id, uint32_t k, uint32_t v)
{
    uint32_t words = 0, old, *w = (uint32_t *)(uintptr_t)res_get(id, &words);
    if (k >= words)
        return 0;
    old = w[k];
    w[k] = v;
    return old;
}

/* What a module can do: write over the count of nodes. */
/* TRLC-LINKS: REQ-FW-001, REQ-FW-055 */
void shim_count(uint32_t nodes)
{
    g_eng.n_nodes = nodes;
}

/* What a module can do: write over the list of the buffers that a block clears, and over its length. */
/* TRLC-LINKS: REQ-FW-004, REQ-FW-055 */
void shim_zero_list(uint32_t length, uint32_t id)
{
    uint32_t i;
    for (i = 0; i < BUF_COUNT; i++)
        g_eng.zero_list[i] = id;
    g_eng.n_zero = length;
}

/* What a module can do: write over the buffers that the first node reads and writes. */
/* TRLC-LINKS: REQ-FW-004, REQ-FW-055 */
void shim_wire(uint32_t in, uint32_t out)
{
    uint32_t i;
    for (i = 0; i < BLK_MAX_IO; i++) {
        g_eng.nodes[0].in[i] = in;
        g_eng.nodes[0].out[i] = out;
    }
}

/* What a module can do: write over the numbers of meters, of the engine and of the first node, and over the
 * buffers that they are for. */
/* TRLC-LINKS: REQ-FW-121, REQ-FW-212, REQ-FW-055 */
void shim_meters(uint32_t count, uint32_t id)
{
    uint32_t i;
    for (i = 0; i < ENGINE_MAX_METERS; i++)
        g_eng.meter_ids[i] = id;
    g_eng.n_meters = count;
    g_eng.meter_period = 1u;
    g_eng.nodes[0].n_peak = count;
}

/* Loads model resource id into the neural amp of an empty graph: 1 taken, 0 refused. */
/* TRLC-LINKS: REQ-FW-207 */
uint32_t shim_nam(uint32_t id)
{
    graph_clear();
    return mod_nam_load(mod_nam_new(), id);
}

/* The same with an address that is not the neural amp's, or with that of the graph before (`old`). */
/* TRLC-LINKS: REQ-FW-207, REQ-FW-055 */
uint32_t shim_nam_elsewhere(uint32_t id, uint32_t old)
{
    static uint32_t foreign[64];
    void *amp;
    graph_clear();
    amp = mod_nam_new();
    if (old)
        graph_clear();
    return mod_nam_load(old ? amp : foreign, id);
}

/* A neural amp of its own that has settled and played its first block; its address. */
/* TRLC-LINKS: REQ-FW-207, REQ-FW-055 */
void *shim_nam_new(uint32_t id)
{
    static float x[DSP_BLOCK], y[DSP_BLOCK];
    void *amp;
    graph_clear();
    amp = mod_nam_new();
    while (mod_nam_load(amp, id) == NAM_MORE)
        ;
    mod_nam_run(amp, x, y);
    return amp;
}

/* What an old neural amp of a sound does after its graph is gone: 1 its model played, 2 it now passes on
 * what comes in. */
/* TRLC-LINKS: REQ-FW-207, REQ-FW-055 */
uint32_t shim_nam_gone(uint32_t id)
{
    static float x[DSP_BLOCK], y[DSP_BLOCK];
    uint32_t k, r;
    void *amp;
    for (k = 0; k < DSP_BLOCK; k++)
        x[k] = 0.25f;
    graph_clear();
    amp = mod_nam_new();
    while (mod_nam_load(amp, id) == NAM_MORE)
        ;
    mod_nam_run(amp, x, y);
    r = y[DSP_BLOCK - 1u] != x[DSP_BLOCK - 1u];
    graph_clear();
    mod_nam_run(amp, x, y);
    for (k = 0; k < DSP_BLOCK && y[k] == x[k]; k++)
        ;
    return r | (k == DSP_BLOCK ? 2u : 0u);
}

#ifndef DSP_HOST
extern uint32_t acc_test_wait;

/* A channel of 1024 equal taps over a ring of ones: its output is one everywhere. */
/* TRLC-LINKS: REQ-FW-001, REQ-FW-055 */
static void ones(acc_ch *ch, float *y)
{
    enum { TAPS = 1024, RING = TAPS + 2 * DSP_BLOCK };
    static float *coef, *ring;
    uint32_t k;
    if (y == 0) {
        coef = (float *)mem_alloc(TAPS * sizeof(float), MEM_INT);
        ring = (float *)mem_alloc(RING * sizeof(float), MEM_INT);
        for (k = 0; k < TAPS; k++)
            coef[k] = 1.0f / (float)TAPS;
        for (k = 0; k < RING; k++)
            ring[k] = 1.0f;
        return;
    }
    acc_ch_set(ch, coef, TAPS, ring, RING, 0, y);
}

/* Bit k: output k of n is there whole. */
/* TRLC-LINKS: REQ-FW-001, REQ-FW-055 */
static uint32_t whole_ones(const float *y, uint32_t n)
{
    uint32_t k, i, whole = 0;
    for (k = 0; k < n; k++) {
        for (i = 0; i < DSP_BLOCK && y[k * DSP_BLOCK + i] == 1.0f; i++)
            ;
        whole |= (i == DSP_BLOCK ? 1u : 0u) << k;
    }
    return whole;
}

/* `kicks` blocks (at most 8), then acc_stop. Bit k of `late`: block k follows the one before it faster than a run
 * of the accelerator takes. Bit k of the result: the result of block k is there whole; bit 8 + k: acc_ready in
 * block k; from bit 16: the late runs. */
/* TRLC-LINKS: REQ-FW-001, REQ-FW-055 */
uint32_t shim_acc_late(uint32_t kicks, uint32_t late)
{
    static acc_ch ch;
    uint32_t k, ready = 0, before = g_eng.acc_late, wait = acc_test_wait;
    float *y;
    graph_clear();
    ones(&ch, 0);
    y = (float *)mem_alloc(8u * DSP_BLOCK * sizeof(float), MEM_INT);
    for (k = 0; k < kicks; k++) {
        ones(&ch, y + k * DSP_BLOCK);
        (void)acc_add(&ch);
        acc_test_wait = (late >> k & 1u) ? 0u : wait;
        acc_kick();
        ready |= acc_ready() << (8u + k);
    }
    acc_stop();
    acc_test_wait = wait;
    return (g_eng.acc_late - before) << 16 | ready | whole_ones(y, kicks);
}

/* n channels (at most 16) in one block. Bit k: the result of channel k is there whole; bit 16 + k: it was
 * taken. The refused ones are in g_eng. */
/* TRLC-LINKS: REQ-FW-001, REQ-FW-055 */
uint32_t shim_acc_full(uint32_t n)
{
    static acc_ch ch[16];
    uint32_t k, taken = 0;
    float *y;
    graph_clear();
    ones(&ch[0], 0);
    y = (float *)mem_alloc(16u * DSP_BLOCK * sizeof(float), MEM_INT);
    for (k = 0; k < n; k++) {
        ones(&ch[k], y + k * DSP_BLOCK);
        taken |= acc_add(&ch[k]) << (16u + k);
    }
    acc_kick();
    acc_stop();
    return taken | whole_ones(y, n);
}

/* The refused channels << 8 | the slot of the sound that added the last of them. */
/* TRLC-LINKS: REQ-FW-001 */
uint32_t shim_acc_refused(void) { return g_eng.acc_refused << 8 | (g_eng.acc_refused_slot & 0xFFu); }
#endif

/* One pass of the main loop's idle work (set-up split over passes): a graph being built
 * gets its nodes' set-up (graph_prep_step), a running one its idle hooks. */
/* TRLC-LINKS: REQ-FW-054, REQ-FW-227 */
static void one_turn_each(void)
{
    uint32_t k;
    for (k = g_eng.n_nodes; k && graph_idle(); k--)
        ;
}

/* TRLC-LINKS: REQ-FW-054 */
static void idle_pass(void)
{
    while (proto_check_step())
        ;
    if (g_eng.building == 1u)
        (void)graph_prep_step();
    else
        one_turn_each();
}

/* Returns 1 if taken, 0 if the engine asked for a retry. As on the board (hw_main.c), a
 * graph goes live only once its nodes' set-up is done. */
/* TRLC-LINKS: REQ-FW-010 */
/* ENGMODEL-LINKS: IF-FW-DSP-LINK, DO-FW-LINK-MESSAGE */
uint32_t shim_msg(const uint32_t *m, uint32_t n)
{
    uint32_t r;
    if (n >= 1u && (m[0] >> 24) == 0x03u && g_eng.building == 1u) /* OP_GRAPH_END */
        while (graph_prep_step())
            ;
    r = (uint32_t)proto_rx(m, n);
    if (g_eng.building == 1u)
        graph_prep_dirty(); /* (the message may have given a node set-up work) */
    idle_pass(); /* as the main loop does after its messages */
    return r;
}

/* One more pass of the main loop's idle work (set-up split over passes). */
/* TRLC-LINKS: REQ-FW-054 */
void shim_idle(void) { idle_pass(); }

/* The idle passes a main loop makes in the time the tests leave between messages: long
 * enough for every split set-up to finish. */
/* TRLC-LINKS: REQ-FW-054 */
void shim_settle(void)
{
    uint32_t i;
    for (i = 0; i < 64u; i++)
        idle_pass();
}

/* TRLC-LINKS: REQ-FW-010 */
uint32_t shim_take(uint32_t *dst, uint32_t max) { return proto_take(dst, max); }

/* The cycles of a node in the last block. */
/* TRLC-LINKS: REQ-FW-234 */
uint32_t shim_node_cycles(uint32_t slot)
{
    uint32_t i;
    for (i = 0; i < g_eng.n_nodes; i++)
        if (g_eng.nodes[i].slot == slot)
            return g_eng.nodes[i].cycles;
    return 0;
}

/* What only the board counts (hw_main.c), and the counts since the start: word i of the next LOAD report
 * is `first` + i. */
/* TRLC-LINKS: REQ-FW-121 */
void shim_load_words(uint32_t first)
{
    const uint32_t us = 450u; /* cycles */
    g_eng.overruns = first + 2u;
    g_eng.blocks = first + 3u;
    g_eng.link_gap_max = (first + 4u) * us;
    g_eng.dropped = first + 5u;
    g_eng.link_missed = first + 6u;
    g_eng.link_waited = first + 7u;
    g_eng.link_wait_max = first + 8u;
    g_eng.graph_late = first + 9u;
    g_eng.link_dropped = first + 10u;
    g_eng.msg_late = first + 11u;
    g_eng.skipped = first + 12u;
    g_eng.skipped_build = first + 13u;
    g_eng.idle_max = (first + 14u) * us;
    g_eng.span_max = first + 15u;
    g_eng.step_max = first + 16u;
    g_eng.reach_max = first + 17u;
    g_eng.lost = first + 18u;
}

/* A sound writes over a word of the volume (0 to 3) or of its second copy (4 to 7). */
/* TRLC-LINKS: REQ-FW-433 */
void shim_volume_over(uint32_t word, uint32_t bits)
{
    volume_ramp *r = word < 4u ? &g_volume : &g_volume_inverted;
    switch (word & 3u) {
    case 0: r->now = bits; break;
    case 1: r->to = bits; break;
    case 2: r->step = bits; break;
    default: r->left = bits; break;
    }
}

/* The engine loses its nodes from place n on, as when they no longer run. */
/* TRLC-LINKS: REQ-FW-422 */
void shim_lose_nodes(uint32_t n) { g_eng.n_nodes = n; }

/* The set-up of these places (a bit each) has not ended when the engine gives it up. */
/* TRLC-LINKS: REQ-FW-423 */
void shim_give_up(uint32_t places)
{
    uint32_t i;
    LOOP_MAX(32)
    for (i = 0; i < 32u; i++)
        g_eng.node_prep[i] = places >> i & 1u;
    graph_prep_stop();
}

/* One block as the main loop runs it: its load, then the idle work. */
#define BLOCK_CYCLES 300000u
/* TRLC-LINKS: REQ-FW-001, REQ-FW-121 */
static void shim_block(void)
{
    uint32_t t = hw_cycles();
    engine_block();
    engine_load(hw_cycles() - t, BLOCK_CYCLES);
    one_turn_each();
}

/* Runs nblk blocks. ids = in0 | in1 << 8 | out0 << 16 | out1 << 24 (0 = unused: BUF_ZERO is
 * never a useful input or output here). Inputs and outputs are nblk * DSP_BLOCK samples. */
/* TRLC-LINKS: REQ-FW-001, REQ-FW-004 */
void shim_run(uint32_t nblk, uint32_t ids, const float *in0, const float *in1, float *out0,
              float *out1)
{
    uint32_t b, k, i0 = ids & 0xFFu, i1 = (ids >> 8) & 0xFFu, o0 = (ids >> 16) & 0xFFu,
                   o1 = ids >> 24;
    for (b = 0; b < nblk; b++) {
        for (k = 0; k < DSP_BLOCK; k++) {
            if (i0) g_buf[i0][k] = in0[b * DSP_BLOCK + k];
            if (i1) g_buf[i1][k] = in1[b * DSP_BLOCK + k];
        }
        shim_block();
        for (k = 0; k < DSP_BLOCK; k++) {
            if (o0) out0[b * DSP_BLOCK + k] = g_buf[o0][k];
            if (o1) out1[b * DSP_BLOCK + k] = g_buf[o1][k];
        }
    }
}

/* Most channels a shim_runv side carries: every link channel (eng.rs RUNV_MAX). */
#define SHIM_CH_MAX LINK_CH

/* Copies samples [at, at + DSP_BLOCK) between a test signal and an engine buffer. */
/* TRLC-LINKS: REQ-FW-001, REQ-FW-004 */
static void shim_put(uint32_t id, const float *src, uint32_t at)
{
    uint32_t k;
    for (k = 0; k < DSP_BLOCK; k++)
        g_buf[id][k] = src[at + k];
}

/* TRLC-LINKS: REQ-FW-001, REQ-FW-004 */
static void shim_get(uint32_t id, float *dst, uint32_t at)
{
    uint32_t k;
    for (k = 0; k < DSP_BLOCK; k++)
        dst[at + k] = g_buf[id][k];
}

/* shim_run with any number of channels: n_in buffer ids ids[0..n_in) fed from in[], then n_out
 * ids ids[n_in..n_in + n_out) recorded into out[], each nblk * DSP_BLOCK samples (two DSPs'
 * link of up to LINK_CH channels, docs/dsp-engine.md). Returns 0 if a side has more than
 * SHIM_CH_MAX channels or an id is not a buffer, else 1. */
/* TRLC-LINKS: REQ-FW-001, REQ-FW-004 */
uint32_t shim_runv(uint32_t nblk, uint32_t n_in, uint32_t n_out, const uint32_t *ids,
                   const float *const *in, float *const *out)
{
    uint32_t b, c;
    if (n_in > SHIM_CH_MAX || n_out > SHIM_CH_MAX)
        return 0;
    for (c = 0; c < n_in + n_out; c++)
        if (ids[c] >= BUF_COUNT)
            return 0;
    for (b = 0; b < nblk; b++) {
        for (c = 0; c < n_in; c++)
            shim_put(ids[c], in[c], b * DSP_BLOCK);
        shim_block();
        for (c = 0; c < n_out; c++)
            shim_get(ids[n_in + c], out[c], b * DSP_BLOCK);
    }
    return 1;
}

/* Parameter table of the i-th class: writes type, n_in, n_out, n_params, then
 * n_params x {min, max, def, flags}; returns the words written (0 past the end). */
/* TRLC-LINKS: REQ-FW-001 */
/* ENGMODEL-LINKS: IF-FW-BLOCK-API */
uint32_t shim_class(uint32_t i, uint32_t *dst)
{
    const blk_class *c = blk_index(i);
    uint32_t k;
    if (!c)
        return 0;
    dst[0] = c->type;
    dst[1] = c->n_in;
    dst[2] = c->n_out;
    dst[3] = c->n_params;
    for (k = 0; k < c->n_params; k++) {
        dst[4 + 4 * k] = fu(c->params[k].min);
        dst[5 + 4 * k] = fu(c->params[k].max);
        dst[6 + 4 * k] = fu(c->params[k].def);
        dst[7 + 4 * k] = c->params[k].flags;
    }
    return 4 + 4 * c->n_params;
}

#ifndef DSP_HOST
/* shim_run with its arguments in memory: a[0] nblk, a[1] ids, a[2..5] buffer addresses.
 * Simulator only: the arguments come as one block of 32-bit words, addresses included. */
/* TRLC-LINKS: REQ-FW-001, REQ-FW-004 */
void shim_runp(const uint32_t *a)
{
    shim_run(a[0], a[1], (const float *)a[2], (const float *)a[3], (float *)a[4], (float *)a[5]);
}

/* shim_runv with its arguments in memory: a[0] nblk, a[1] n_in, a[2] n_out, then the
 * n_in + n_out buffer ids, then as many sample addresses (inputs first). */
/* TRLC-LINKS: REQ-FW-001, REQ-FW-004 */
uint32_t shim_runvp(const uint32_t *a)
{
    const float *in[SHIM_CH_MAX];
    float *out[SHIM_CH_MAX];
    uint32_t c, n_in = a[1], n_out = a[2];
    const uint32_t *ids = a + 3, *addr = a + 3 + n_in + n_out;
    if (n_in > SHIM_CH_MAX || n_out > SHIM_CH_MAX)
        return 0;
    for (c = 0; c < n_in; c++)
        in[c] = (const float *)addr[c];
    for (c = 0; c < n_out; c++)
        out[c] = (float *)addr[n_in + c];
    return shim_runv(a[0], n_in, n_out, ids, in, out);
}
#endif

/* The queue of host messages (engine/msgq.c) with lanes of 2048 words. */
/* TRLC-LINKS: REQ-FW-055 */
uint32_t shim_dropped(void) { return g_eng.dropped; }

#ifdef DSP_HOST
#include "msgq.h"
static uint32_t shim_ring[4096];

/* TRLC-LINKS: REQ-FW-055 */
void shim_queue_init(void) { msgq_init(shim_ring, 4096u); }

/* What a sound can do that writes past the end of its memory: word `at` of the ring. 0: it was that already. */
/* TRLC-LINKS: REQ-FW-055 */
uint32_t shim_queue_poke(uint32_t at, uint32_t v)
{
    uint32_t old = shim_ring[at % 4096u];
    shim_ring[at % 4096u] = v;
    return old != v;
}

/* Writes over the length of the oldest report that waits. */
/* TRLC-LINKS: REQ-FW-010, REQ-FW-055 */
uint32_t shim_report_length(uint32_t v) { return proto_out[(proto_out_head + 1u) % PROTO_OUT_WORDS] = v; }

/* Writes over the count of the words that wait. */
/* TRLC-LINKS: REQ-FW-010, REQ-FW-055 */
uint32_t shim_report_count(uint32_t v) { return proto_out_count = v; }

/* Puts a message of an operation with n words, all but the first of them `mark`; 0: no room. */
/* TRLC-LINKS: REQ-FW-055 */
uint32_t shim_queue_put(uint32_t op, uint32_t n, uint32_t mark)
{
    static message m;
    uint32_t k;
    if (!msgq_room())
        return 0;
    m.n = n;
    m.due = m.at = mark;
    m.w[0] = op << 24;
    for (k = 1; k < n; k++)
        m.w[k] = mark;
    msgq_put(&m);
    return 1;
}

/* The mark of the message that may go next, those of the lane `first` first: 0 none, 1 a damaged one. */
/* TRLC-LINKS: REQ-FW-055, REQ-FW-219 */
uint32_t shim_queue_next(uint32_t first)
{
    uint32_t turn, lane, k, mark;
    for (turn = 0; turn < N_LANES; turn++) {
        const message *m;
        lane = (first + turn) % N_LANES;
        m = msgq_first(lane);
        if (!m || msgq_waits(lane))
            continue;
        mark = m->at;
        for (k = 1; k < m->n; k++)
            if (m->w[k] != mark || m->due != mark)
                mark = 1u;
        msgq_done(lane);
        return mark;
    }
    return 0;
}
#endif

/* The engine's link receive (engine/link_rx.c, as hw_main's host_service) over an OHL inbound
 * ring holding ring[0..words): each message link_recv hands on goes to proto_rx, from a heap
 * buffer of exactly MSG_MAX words (so the sanitized build sees any read past it). Returns the
 * messages handed on; *dropped gets g_eng.dropped. Host build only (the SHARC test image
 * has no heap; DSP_HOST is the host build). */
#ifdef DSP_HOST
#include <stdlib.h>
#include "link_rx.h"
static struct ohl shim_ohl;
/* TRLC-LINKS: REQ-FW-010 */
uint32_t shim_link(const uint32_t *ring, uint32_t words, uint32_t *dropped)
{
    uint32_t *pend = malloc(MSG_MAX * sizeof(uint32_t)), n, i, got = 0;
    ohl_init(&shim_ohl);
    for (i = 0; i < words && i < OHL_IN_WORDS; i++)
        shim_ohl.in[i] = ring[i];
    shim_ohl.in_head = 0;
    shim_ohl.in_len = i;
    while (link_recv(&shim_ohl, pend, &n)) {
        proto_rx(pend, n);
        got++;
    }
    free(pend);
    *dropped = g_eng.dropped;
    return got;
}
#endif

/* ---- the FIR accelerator beside the core ---- */
#ifndef DSP_HOST
#define WAIT_TAPS 992u /* a channel of irverb: about 24 000 cycles */
typedef struct {
    acc_ch ch;
    float coef[WAIT_TAPS], in[WAIT_TAPS + DSP_BLOCK], out[DSP_BLOCK];
} acc_job;

/* A channel of ones in the memory of the sounds, 0 without memory. */
/* TRLC-LINKS: REQ-FW-221 */
uint32_t shim_acc_new(void)
{
    acc_job *j = mem_alloc(sizeof(acc_job), MEM_INT);
    if (!j)
        return 0;
    LOOP_MAX(992)
    for (uint32_t i = 0; i < WAIT_TAPS; i++)
        j->coef[i] = 1.0f;
    LOOP_MAX(1024)
    for (uint32_t i = 0; i < WAIT_TAPS + DSP_BLOCK; i++)
        j->in[i] = 1.0f;
    acc_ch_set(&j->ch, j->coef, WAIT_TAPS, j->in, WAIT_TAPS + DSP_BLOCK, 0, j->out);
    return (uint32_t)j;
}

/* TRLC-LINKS: REQ-FW-221 */
void shim_acc_start(acc_job *j)
{
    (void)acc_add(&j->ch);
    acc_kick();
}

/* Reads all coefficients `n` times, with an access in nearly every cycle whatever the compiler makes of a loop.
 * The last output of the channel: 0 until it has run. */
/* TRLC-LINKS: REQ-FW-221 */
uint32_t shim_acc_read(const acc_job *j, uint32_t n)
{
    LOOP_MAX(16)
    for (uint32_t i = 0; i < n; i++)
        (void)mem_sum((const uint32_t *)j->coef, WAIT_TAPS);
    return fu(*(const volatile float *)&j->out[DSP_BLOCK - 1u]);
}
#endif
