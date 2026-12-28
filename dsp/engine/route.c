/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * What nodes send: the events of a MIDI source go to the nodes of the part it is routed to and
 * to the host, meter values go to the host.
 *
 * An event reaches the nodes after its sender in the same block and those before it at the start
 * of the next, in the order it was sent; never the sender itself.
 */
#include "engine.h"
#include "dmath.h"
#include "proto.h"

#define EVENT_MAX     16u /* per block */
#define EVENT_WORDS   4u
#define NOBODY        ENGINE_MAX_NODES
#define METER_BLOCKS  75u /* 50 ms */

typedef struct {
    uint32_t kind, n, from; /* from: the sender's place in the graph */
    uint32_t a[EVENT_WORDS];
} event;

static struct {
    uint32_t part, report;     /* where the events go (PROTO_NONE: to no part), and to the host */
    event q[EVENT_MAX];
    uint32_t n, sent;          /* events of this block, those the later nodes have had */
    uint32_t cur;              /* the node that runs, NOBODY between nodes */
    uint32_t blocks;
} rt;

/* TRLC-LINKS: REQ-FW-210 */
void route_reset(void)
{
    rt.part = PROTO_NONE;
    rt.report = 0;
    route_clear();
}

/* A new graph: nothing is on its way. */
/* TRLC-LINKS: REQ-FW-210 */
void route_clear(void)
{
    rt.n = rt.sent = rt.blocks = 0;
    rt.cur = NOBODY;
}

/* TRLC-LINKS: REQ-FW-210, REQ-FW-214 */
void route_set(uint32_t part, uint32_t report)
{
    uint32_t i, count = graph_count();
    for (i = 0; i < count && part != rt.part; i++)
        route_silence(i);
    rt.part = part;
    rt.report = report;
}

/* Gives event e to the nodes first <= i < end of the part. Each gets a copy of its words: what a sound writes
 * there, or beside them, changes nothing in the list, which also says who sent it. */
/* TRLC-LINKS: REQ-FW-210, REQ-FW-055 */
static void deliver(const event *e, uint32_t first, uint32_t end)
{
    uint32_t i, a[EVENT_WORDS];
    for (i = first; i < end; i++) {
        node *nd = &g_eng.nodes[i];
        if (nd->part != rt.part)
            continue;
        mem_copy(a, e->a, EVENT_WORDS);
        call_event(nd, e->kind, a, e->n);
    }
}

/* The last block's events, for the nodes before their senders. */
/* TRLC-LINKS: REQ-FW-210 */
void route_begin(void)
{
    uint32_t k;
    for (k = 0; k < rt.n && rt.part != PROTO_NONE; k++)
        deliver(&rt.q[k], 0, rt.q[k].from);
    rt.n = rt.sent = 0;
}

/* TRLC-LINKS: REQ-FW-210 */
void route_enter(uint32_t i)
{
    rt.cur = i;
}

/* {slot, kind, number, value}: a note and its velocity, a controller and its value, 0 and the
 * semitones of a bend. */
/* TRLC-LINKS: REQ-FW-211 */
static void report_event(const event *e)
{
    uint32_t m[4];
    m[0] = g_eng.nodes[e->from].slot;
    m[1] = e->kind;
    m[2] = e->kind == EV_BEND ? 0u : e->a[0];
    m[3] = e->kind == EV_BEND ? e->a[0] : e->a[1];
    (void)engine_report(MSG_NODE_EVENT, m, 4);
}

/* TRLC-LINKS: REQ-FW-214 */
void route_silence(uint32_t i)
{
    event off = {EV_ALL_OFF, 0, 0, {0, 0, 0, 0}};
    if (!g_eng.nodes[i].emits)
        return;
    g_eng.nodes[i].emits = 0;
    off.from = i;
    if (rt.part != PROTO_NONE) {
        deliver(&off, 0, i);
        deliver(&off, i + 1u, graph_count());
    }
    if (rt.report)
        report_event(&off);
}

/* The node that ran may have sent events. */
/* TRLC-LINKS: REQ-FW-210, REQ-FW-211 */
void route_leave(void)
{
    uint32_t next = rt.cur + 1u;
    rt.cur = NOBODY; /* the nodes that get the events may send none for it */
    for (; rt.sent < rt.n; rt.sent++) {
        if (rt.part != PROTO_NONE)
            deliver(&rt.q[rt.sent], next, graph_count());
        if (rt.report)
            report_event(&rt.q[rt.sent]);
    }
}

/* TRLC-LINKS: REQ-FW-210 */
int mod_emit_event(uint32_t kind, const uint32_t *a, uint32_t n)
{
    event *e;
    uint32_t k;
    if (rt.cur >= NOBODY || rt.n >= EVENT_MAX || n > EVENT_WORDS)
        return 0;
    g_eng.nodes[rt.cur].emits = 1u;
    e = &rt.q[rt.n++];
    e->kind = kind;
    e->n = n;
    e->from = rt.cur;
    for (k = 0; k < EVENT_WORDS; k++)
        e->a[k] = k < n ? a[k] : 0u;
    return 1;
}

/* ---- meters ---- */

/* TRLC-LINKS: REQ-FW-212 */
void mod_meters(const float *v, uint32_t n)
{
    node *nd;
    uint32_t k;
    if (rt.cur >= NOBODY)
        return;
    nd = &g_eng.nodes[rt.cur];
    if (n > BLK_MAX_METERS)
        n = BLK_MAX_METERS;
    for (k = 0; k < n; k++)
        if (k >= nd->n_peak || dm_fabs(v[k]) > dm_fabs(nd->peak[k]))
            nd->peak[k] = v[k];
    nd->n_peak = n;
}

/* {slot, n, n x f32} of a node, and a new start. (a sound can write over the number) */
/* TRLC-LINKS: REQ-FW-212, REQ-FW-055 */
static void report_meters(node *nd)
{
    uint32_t m[2u + BLK_MAX_METERS], k, n = dm_umin(nd->n_peak, BLK_MAX_METERS);
    m[0] = nd->slot;
    m[1] = n;
    for (k = 0; k < n; k++)
        m[2u + k] = f2u(nd->peak[k]);
    (void)engine_report(MSG_NODE_METERS, m, 2u + n);
    nd->n_peak = 0;
}

/* TRLC-LINKS: REQ-FW-212 */
void route_meters(void)
{
    uint32_t i, count = graph_count();
    if (++rt.blocks < METER_BLOCKS)
        return;
    rt.blocks = 0;
    for (i = 0; i < count; i++)
        if (g_eng.nodes[i].n_peak)
            report_meters(&g_eng.nodes[i]);
}
