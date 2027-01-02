/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * The graph: nodes in processing order (the host sends them sorted), their parameters, bypass,
 * events and set-up. docs/dsp-engine.md describes the behaviour; run.c runs a node, engine.c a
 * block.
 */
#include "dmath.h"
#include "engine.h"
#include "module.h"
#include "proto.h"

/* Bypass crossfade: 10 ms (15 blocks at 32 samples). */
#define BYPASS_BLOCKS   15u
/* Operands of OP_NODE_ADD before the buffer ids. */
#define ADD_WORDS       5u
#define RAMP_MAX_MS     60000.0f

/* TRLC-LINKS: REQ-FW-001, REQ-FW-055 */
uint32_t graph_count(void)
{
    return dm_umin(g_eng.n_nodes, ENGINE_MAX_NODES);
}

/* The node of a slot, 0: none. Every message for a node looks for it: along a pointer that takes a third of the
 * cycles that an index into the nodes takes. */
/* TRLC-LINKS: REQ-FW-055 */
static node *find(uint32_t slot)
{
    node *nd = g_eng.nodes, *end = nd + graph_count();
    for (; nd < end; nd++)
        if (nd->slot == slot)
            return nd;
    return 0;
}

/* TRLC-LINKS: REQ-FW-001 */
static int is_input(const node *nd, uint32_t id)
{
    uint32_t j, n_in = node_ins(nd);
    for (j = 0; j < n_in; j++)
        if (nd->in[j] == id)
            return 1;
    return 0;
}

/* Output k is a buffer of its own: one that keeps what is written, no input, not written
 * before. */
/* TRLC-LINKS: REQ-FW-001 */
static int own_output(const node *nd, uint32_t k)
{
    uint32_t j;
    if (nd->out[k] == BUF_ZERO || is_input(nd, nd->out[k]))
        return 0;
    for (j = 0; j < k; j++)
        if (nd->out[j] == nd->out[k])
            return 0;
    return 1;
}

/* A node fully active and not mixing can process straight into its output buffers when each is
 * its own (saves a copy per channel). */
/* TRLC-LINKS: REQ-FW-001 */
static uint32_t direct_ok(const node *nd)
{
    uint32_t k, n_out = node_outs(nd);
    if (nd->flags & NF_ADD)
        return 0;
    for (k = 0; k < n_out; k++)
        if (!own_output(nd, k))
            return 0;
    return 1;
}

/* ---- the buffers cleared before each block ---- */

/* (graph_add checked the number, but a sound can write over the node: each buffer is in the list once, so
 * it has room for all of them.) */
/* TRLC-LINKS: REQ-FW-004, REQ-FW-055 */
static void add_zero(uint32_t id)
{
    uint32_t j;
    if (id == BUF_ZERO || id >= BUF_COUNT)
        return;
    for (j = 0; j < g_eng.n_zero; j++)
        if (g_eng.zero_list[j] == id)
            return;
    g_eng.zero_list[g_eng.n_zero++] = id;
}

/* The outputs of the mixing nodes. */
/* TRLC-LINKS: REQ-FW-004 */
void graph_zero_list(void)
{
    uint32_t i, k, count = graph_count();
    g_eng.n_zero = 0;
    for (i = 0; i < count; i++) {
        const node *nd = &g_eng.nodes[i];
        if (nd->flags & NF_ADD)
            for (k = 0; k < node_outs(nd); k++)
                add_zero(nd->out[k]);
    }
}

/* ---- nodes ---- */

/* TRLC-LINKS: REQ-FW-053, REQ-FW-122, REQ-FW-203 */
void graph_clear(void)
{
    acc_stop(); /* its buffers are in the arena freed here */
    g_eng.mute = 0; /* the node that asked for it is gone */
    g_eng.n_nodes = 0;
    g_eng.n_zero = 0;
    /* a node that the next graph does not get would leave its last block here for the others to read */
    mem_zero(g_buf, (uint32_t)(sizeof(g_buf) / sizeof(uint32_t)));
    mem_reset();
    mod_reset();
    res_forget_classes();
    nam_release();
    route_clear();
    watch_reset();
}

/* TRLC-LINKS: REQ-FW-120 */
static void node_apply(node *nd, uint32_t idx)
{
    call_param(nd, idx, nd->p[idx].cur);
}

/* The class of a node type: the engine's own, or a module's. */
/* TRLC-LINKS: REQ-FW-130, REQ-FW-202 */
static const blk_class *class_of(uint32_t type, uint32_t *status)
{
    const blk_class *c;
    if (type >= T_MODULE)
        return res_class(type - T_MODULE, status);
    c = blk_find(type);
    *status = c ? ST_OK : ST_BAD_TYPE;
    return c;
}

/* The operands of NODE_ADD agree with each other. */
/* TRLC-LINKS: REQ-FW-054 */
static int operands_ok(const uint32_t *a, uint32_t n)
{
    uint32_t i;
    /* (no sum of counts from the host: it could wrap) */
    if (n < ADD_WORDS || a[3] > BLK_MAX_IO || a[4] > BLK_MAX_IO)
        return 0;
    if (a[3] + a[4] > n - ADD_WORDS)
        return 0;
    for (i = 0; i < a[3] + a[4]; i++)
        if (a[ADD_WORDS + i] >= BUF_COUNT)
            return 0;
    return 1;
}

/* The places behind the last input have that one once more: what a bypassed node passes on at an output without an
 * input of its number (run.c). A node without inputs passes on silence. */
/* TRLC-LINKS: REQ-FW-054, REQ-FW-008 */
static void connect(node *nd, const uint32_t *a)
{
    const uint32_t n_in = dm_umin(a[3], BLK_MAX_IO); /* (operands_ok takes no more) */
    const uint32_t *in = a + ADD_WORDS, *out = in + n_in;
    uint32_t i, last = n_in > 0u ? in[n_in - 1u] : BUF_ZERO;
    for (i = 0; i < BLK_MAX_IO; i++) {
        nd->in[i] = i < n_in ? in[i] : last;
        nd->out[i] = i < a[4] ? out[i] : BUF_NULL;
    }
    nd->direct = direct_ok(nd);
}

/* TRLC-LINKS: REQ-FW-120, REQ-FW-208 */
static void set_defaults(node *nd)
{
    const blk_param *p = nd->cls->params;
    uint32_t i, n = node_params(nd);
    nd->items = res_begun();
    for (i = 0; i < n; i++, p++) {
        nd->p[i].cur = (p->flags & PF_TEMPO) ? dm_clamp(g_clock.bpm, p->min, p->max) : p->def;
        nd->p[i].to = nd->p[i].cur;
        node_apply(nd, i);
    }
}

/* Adds a node to the graph that is being built. One that plays takes none: the set-up of a node may last
 * longer than the time between two blocks. */
/* TRLC-LINKS: REQ-FW-054, REQ-FW-001, REQ-FW-202, REQ-FW-367 */
uint32_t graph_add(uint32_t slot, const uint32_t *a, uint32_t n)
{
    static const node blank;
    uint32_t status = ST_OK, at = g_eng.n_nodes;
    node *nd;
    if (g_eng.building != 1u)
        return ST_LIVE;
    if (!operands_ok(a, n))
        return ST_BAD_ARG;
    if (slot >= ENGINE_MAX_SLOTS || find(slot) || at >= ENGINE_MAX_NODES)
        return ST_BAD_SLOT;
    nd = &g_eng.nodes[at];
    *nd = blank;
    nd->type = a[0];
    nd->cls = class_of(nd->type, &status);
    if (!nd->cls)
        return status;
    if (a[3] != nd->cls->n_in || a[4] != nd->cls->n_out)
        return ST_BAD_ARG;
    nd->part = a[1];
    nd->flags = a[2];
    nd->slot = slot;
    nd->bypass = BYP_ACTIVE;
    nd->wet = 1.0f;
    nd->in_g = 1.0f;
    nd->out_g = 1.0f;
    connect(nd, a);
    level_start(nd);
    nd->st = mem_alloc(nd->cls->state_size, MEM_INT);
    if (!nd->st || !call_init(nd))
        return ST_NO_MEMORY;
    set_defaults(nd);
    g_eng.n_nodes = at + 1u;
    g_eng.node_prep[at] = nd->cls->idle != 0;
    graph_zero_list();
    return ST_OK;
}

/* ---- parameters ---- */

/* TRLC-LINKS: REQ-FW-120 */
static void set_now(node *nd, uint32_t idx, float v)
{
    nd->p[idx].cur = nd->p[idx].to = v;
    if (nd->p[idx].left > 0u)
        nd->ramping--;
    nd->p[idx].left = 0;
    node_apply(nd, idx);
}

/* TRLC-LINKS: REQ-FW-120 */
static void set_ramp(node *nd, uint32_t idx, float ramp_ms)
{
    uint32_t blocks =
        (uint32_t)(dm_min(ramp_ms, RAMP_MAX_MS) * (DSP_FS_F / 1000.0f / (float)DSP_BLOCK)) + 1u;
    nd->p[idx].step = (nd->p[idx].to - nd->p[idx].cur) / (float)blocks;
    if (nd->p[idx].left == 0u)
        nd->ramping++;
    nd->p[idx].left = blocks;
}

/* TRLC-LINKS: REQ-FW-120, REQ-FW-430 */
static int has_ramp(uint32_t flags, float ramp_ms)
{
    return (flags & (PF_SMOOTH | PF_INT)) == PF_SMOOTH && ramp_ms > 0.0f && g_eng.building != 1u;
}

/* Whether v is the number of the item that the node has, and still means that item: another one may have
 * come under the same number. */
/* TRLC-LINKS: REQ-FW-228 */
static int has_item(const node *nd, uint32_t idx, float v)
{
    uint32_t id = v >= 1.0f && v <= (float)ENGINE_MAX_RES ? (uint32_t)v : 0u;
    return v == nd->p[idx].cur && res_serial(id) <= nd->items;
}

/* A node that is given an item gets its others again where another one has come under the same number since. */
/* TRLC-LINKS: REQ-FW-228 */
static void renew_items(node *nd, uint32_t given)
{
    const blk_param *p = nd->cls->params;
    uint32_t i, n = node_params(nd);
    for (i = 0; i < n; i++, p++)
        if (i != given && (p->flags & (PF_IR | PF_MODEL)) && !has_item(nd, i, nd->p[i].cur))
            node_apply(nd, i);
    nd->items = res_begun();
}

/* NaN and +-Inf are refused: a NaN would pass the clamp (both compares false) and reach the
 * blocks, which turn some parameters into table indices. A ramp that is not a positive number
 * is none, and in a graph that does not play yet there is nothing to ramp from. */
/* TRLC-LINKS: REQ-FW-120, REQ-FW-228, REQ-FW-430 */
uint32_t graph_param(uint32_t slot, uint32_t idx, float v, float ramp_ms)
{
    node *nd = find(slot);
    const blk_param *p;
    if (!nd)
        return ST_BAD_SLOT;
    if (idx >= node_params(nd))
        return ST_BAD_PARAM;
    if (!dm_finite(v))
        return ST_BAD_ARG;
    p = &nd->cls->params[idx];
    v = dm_clamp(v, p->min, p->max);
    if (p->flags & PF_INT)
        v = dm_floor(v + 0.5f);
    if (p->flags & (PF_IR | PF_MODEL)) {
        /* (the same item again: to give it to the module would load it again) */
        if (g_eng.building != 1u)
            return has_item(nd, idx, v) ? ST_OK : ST_PLAYING;
        renew_items(nd, idx);
    }
    if (!has_ramp(p->flags, ramp_ms)) {
        set_now(nd, idx, v);
        return ST_OK;
    }
    nd->p[idx].to = v;
    set_ramp(nd, idx, ramp_ms);
    return ST_OK;
}

/* TRLC-LINKS: REQ-FW-208 */
static void node_tempo(node *nd)
{
    const blk_param *p = nd->cls->params;
    uint32_t i, n = node_params(nd);
    float v;
    for (i = 0; i < n; i++, p++) {
        v = dm_clamp(g_clock.bpm, p->min, p->max);
        if ((p->flags & PF_TEMPO) && v != nd->p[i].cur)
            set_now(nd, i, v);
    }
}

/* TRLC-LINKS: REQ-FW-208 */
void graph_tempo(void)
{
    uint32_t i, count = graph_count();
    for (i = 0; i < count; i++)
        node_tempo(&g_eng.nodes[i]);
}

/* ---- bypass, reset, events ---- */

/* Where the gains go from what they are now, so that no change of mode makes a step: active to
 * all of the input and the output; bypass to no output; trails to no input and all of the output.
 * A sound without an input has nothing that could ring on: its trails are a bypass. */
/* TRLC-LINKS: REQ-FW-008, REQ-FW-449 */
static void set_bypass(node *nd, uint32_t mode)
{
    int on = mode == BYP_ACTIVE, rings = mode == BYP_TRAILS && nd->cls->n_in > 0u;
    float in_to = on ? 1.0f : rings ? 0.0f : nd->in_g;
    nd->bypass = on || rings ? mode : BYP_BYPASS;
    nd->wet_step = ((on ? 1.0f : 0.0f) - nd->wet) * (1.0f / (float)BYPASS_BLOCKS);
    nd->in_step = (in_to - nd->in_g) * (1.0f / (float)BYPASS_BLOCKS);
    nd->out_step = ((on || rings ? 1.0f : 0.0f) - nd->out_g) * (1.0f / (float)BYPASS_BLOCKS);
    nd->wet_left = BYPASS_BLOCKS;
}

/* TRLC-LINKS: REQ-FW-008 */
uint32_t graph_bypass(uint32_t slot, uint32_t mode)
{
    node *nd = find(slot);
    if (!nd)
        return ST_BAD_SLOT;
    if (mode > BYP_TRAILS)
        return ST_BAD_ARG;
    /* a sound that did not run starts again without stale tails */
    if (mode != BYP_BYPASS && nd->out_g <= 0.0f) {
        call_reset(nd);
        nd->in_g = mode == BYP_ACTIVE ? 1.0f : 0.0f;
    }
    set_bypass(nd, mode);
    return ST_OK;
}

/* TRLC-LINKS: REQ-FW-204, REQ-FW-215 */
void graph_fault(uint32_t i, uint32_t reason, uint32_t value)
{
    node *nd = &g_eng.nodes[dm_umin(i, ENGINE_MAX_NODES - 1u)];
    uint32_t m[4];
    nd->bypass = BYP_BYPASS;
    nd->wet = 0.0f;
    nd->out_g = 0.0f;
    nd->wet_left = 0;
    m[0] = nd->slot;
    m[1] = reason;
    m[2] = value;
    m[3] = g_eng.graph; /* the slot may be another sound's by the time the host reads this */
    (void)engine_report(MSG_NODE_FAULT, m, 4);
}

/* TRLC-LINKS: REQ-FW-055 */
uint32_t graph_reset_node(uint32_t slot)
{
    node *nd = find(slot);
    if (!nd)
        return ST_BAD_SLOT;
    call_reset(nd);
    return ST_OK;
}

/* TRLC-LINKS: REQ-FW-055, REQ-FW-074 */
uint32_t graph_event(uint32_t slot, uint32_t kind, const uint32_t *a, uint32_t n)
{
    node *nd = find(slot);
    if (!nd)
        return ST_BAD_SLOT;
    if (!nd->cls->event)
        return ST_BAD_OP;
    call_event(nd, kind, a, n);
    return ST_OK;
}

/* TRLC-LINKS: REQ-FW-002, REQ-FW-009 */
void graph_part_event(uint32_t part, uint32_t kind, const uint32_t *a, uint32_t n)
{
    uint32_t i, count = graph_count();
    for (i = 0; i < count; i++) {
        node *nd = &g_eng.nodes[i];
        if (nd->part == part || part == PROTO_NONE)
            call_event(nd, kind, a, n);
    }
}

/* ---- slow set-up ---- */

/* TRLC-LINKS: REQ-FW-054 */
static uint32_t idle_step(uint32_t i)
{
    g_eng.node_prep[i] = call_idle(&g_eng.nodes[i]);
    return g_eng.node_prep[i];
}

/* The place i of a round, which begins anew behind the last of the count > 0 nodes. (Not i % count: the DSP has no
 * instruction for a remainder, and these loops took 560 cycles more for each node.) */
/* TRLC-LINKS: REQ-FW-227 */
static uint32_t round_of(uint32_t i, uint32_t count) { return i < count ? i : 0u; }

/* Idle work only for a graph that runs: one that is being built gets none, so the state it starts with does
 * not depend on how many passes its build took. */
/* TRLC-LINKS: REQ-FW-054, REQ-FW-227 */
uint32_t graph_idle(void)
{
    uint32_t i, count = graph_count();
    if (g_eng.building == 1u)
        return 0;
    while (g_eng.idle_left && count) {
        i = round_of(g_eng.idle_next, count);
        g_eng.idle_next = i + 1u;
        g_eng.idle_left--;
        if (!g_eng.nodes[i].cls->idle)
            continue;
        if (!idle_step(i))
            return 1;
        g_eng.idle_left = count;
        return 2;
    }
    return 0;
}

/* TRLC-LINKS: REQ-FW-054 */
void graph_prep_dirty(void)
{
    uint32_t i, count = graph_count();
    for (i = 0; i < count; i++)
        if (g_eng.nodes[i].cls->idle)
            g_eng.node_prep[i] = 1;
}

/* TRLC-LINKS: REQ-FW-054 */
uint32_t graph_prep_step(void)
{
    uint32_t i = g_eng.prep_next, k, left = 0, count = graph_count();
    if (g_eng.building != 1u)
        return 0; /* a node that plays gets its time from graph_idle */
    for (k = 0; k < count; k++, i++) {
        i = round_of(i, count);
        if (g_eng.node_prep[i]) {
            (void)idle_step(i);
            g_eng.prep_next = i + 1u;
            break;
        }
    }
    for (i = 0; i < count; i++)
        if (g_eng.node_prep[i])
            left++;
    return left;
}

/* TRLC-LINKS: REQ-FW-054, REQ-FW-239, REQ-FW-423 */
void graph_prep_stop(void)
{
    uint32_t i, count = graph_count();
    for (i = 0; i < count; i++)
        if (g_eng.node_prep[i]) {
            g_eng.node_prep[i] = 0;
            graph_fault(i, FAULT_SET_UP, 0);
        }
}
