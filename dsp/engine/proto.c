/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Protocol dispatcher (docs/dsp-protocol.md): host -> DSP messages applied to the graph,
 * DSP -> host messages queued in a ring the link layer drains.
 */
#include "dmath.h"
#include "engine.h"
#include "hw_line.h"
#include "link_rx.h"
#include "module.h"
#include "proto.h"

uint32_t proto_out[PROTO_OUT_WORDS];
uint32_t proto_out_head, proto_out_count;
/* The module that is complete but not checked to its end yet (0: none), and the tag of the
 * RES_END that is answered then. */
static uint32_t ending_id, ending_tag;

/* TRLC-LINKS: REQ-FW-010 */
void proto_reset(void)
{
    proto_out_head = proto_out_count = 0;
    ending_id = 0;
}

/* TRLC-LINKS: REQ-FW-010, REQ-FW-223 */
int engine_report(uint32_t id, const uint32_t *payload, uint32_t n)
{
    uint32_t i;
    if (n > REPORT_MAX - 2u || proto_out_count + 2u + n > PROTO_OUT_WORDS) {
        g_eng.lost++;
        return 0;
    }
    proto_out[(proto_out_head + proto_out_count++) % PROTO_OUT_WORDS] = id;
    proto_out[(proto_out_head + proto_out_count++) % PROTO_OUT_WORDS] = n;
    for (i = 0; i < n; i++)
        proto_out[(proto_out_head + proto_out_count++) % PROTO_OUT_WORDS] = payload[i];
    return 1;
}

/* The words of the oldest report, 0 when there is none. Where a sound has written over its length or the
 * count, nobody knows any more where the next one starts: the ring is emptied, and the DSP goes on with what
 * it reports then. */
/* TRLC-LINKS: REQ-FW-010, REQ-FW-055 */
uint32_t proto_peek_len(void)
{
    uint32_t n = proto_out[(proto_out_head + 1u) % PROTO_OUT_WORDS];
    if (proto_out_count == 0u)
        return 0;
    if (n > REPORT_MAX - 2u || n + 2u > proto_out_count || proto_out_count > PROTO_OUT_WORDS) {
        proto_out_count = 0;
        g_eng.dropped++;
        return 0;
    }
    return n + 2u;
}

/* TRLC-LINKS: REQ-FW-010 */
uint32_t proto_take(uint32_t *dst, uint32_t max)
{
    uint32_t n = proto_peek_len(), i;
    if (n > max)
        return 0;
    for (i = 0; i < n; i++)
        dst[i] = proto_out[(proto_out_head + i) % PROTO_OUT_WORDS];
    proto_out_head = (proto_out_head + n) % PROTO_OUT_WORDS;
    proto_out_count -= n;
    return n;
}

/* ---- operations ---- */

/* Graph fade for GRAPH_BEGIN/END: 4 ms. */
#define FADE_BLOCKS  6u
/* Parameter ramp when the host names none. */
#define RAMP_MS      20.0f

/* One message: its target and its n operands. */
typedef struct {
    uint32_t target, n;
    const uint32_t *a;
} request;
/* The tag of the one that runs, and its operands once more. */
static uint32_t tag, n_operands;
static const uint32_t *operands;

/* TRLC-LINKS: REQ-FW-010 */
float hf(uint32_t u)
{
    float f = u2f(u);
    return dm_finite(f) ? f : 0.0f;
}

/* TRLC-LINKS: REQ-FW-010 */
float hf01(uint32_t u)
{
    float f = hf(u);
    return f < 0.0f ? 0.0f : (f > 1.0f ? 1.0f : f);
}

/* A report period from the host (ms, float) in blocks: non-finite or negative is 0, at most a
 * minute (a float that large would not convert to an integer) */
/* TRLC-LINKS: REQ-FW-121 */
static uint32_t period_blocks(uint32_t w)
{
    float ms = hf(w);
    if (!(ms > 0.0f))
        return 0u;
    if (ms > 60000.0f)
        ms = 60000.0f;
    return (uint32_t)(ms * (DSP_FS_F / 1000.0f / (float)DSP_BLOCK));
}

/* A DSP takes its part, its pins and its level at its start only: the full level at once, while it plays, would be
 * 42 dB more from one sample to the next. The same HELLO again gives the report again. */
/* TRLC-LINKS: REQ-FW-428, REQ-FW-420 */
static int is_changed(uint32_t number, uint32_t pins, uint32_t output)
{
    return number != g_eng.dsp || pins != g_eng.pins || output != g_eng.output;
}

/* TRLC-LINKS: REQ-FW-010, REQ-FW-343, REQ-FW-428 */
static uint32_t hello(const request *m)
{
    uint32_t h[9];
    const uint32_t number = m->a[0];
    const uint32_t pins = m->n >= 2u ? m->a[1] : 0u;
    const uint32_t output = m->n >= 3u ? m->a[2] : 0u;
    if (number != 1u && number != 2u)
        return ST_BAD_ARG; /* DSP 2 drives pins: nobody becomes it by a wrong number */
    if (g_eng.dsp != 0u && is_changed(number, pins, output))
        return ST_BAD_ARG;
    g_eng.dsp = number;
    g_eng.pins = pins;
    g_eng.output = output;
    h[0] = PROTO_VERSION;
    h[1] = g_eng.dsp;
    h[2] = DSP_BLOCK;
    h[3] = DSP_FS;
    h[4] = MOD_ABI;
    h[5] = g_eng.selftest;
    h[6] = g_eng.ddr2_mib;
    h[7] = g_eng.stopped_in; /* once: a later stop is another one */
    g_eng.stopped_in = 0;
    h[8] = g_eng.output != OUTPUT_FULL;
    (void)engine_report(MSG_HELLO, h, 9);
    return ST_OK;
}

/* A graph that sounds fades out first; the message is taken again when that is done. */
/* TRLC-LINKS: REQ-FW-053 */
static uint32_t graph_begin(const request *m)
{
    (void)m;
    if (ending_id != 0u)
        return RETRY; /* the old graph plays on until the module has passed */
    if (!g_eng.building && g_eng.master > 0.0f && g_eng.n_nodes > 0u) {
        graph_fade(0.0f, FADE_BLOCKS);
        g_eng.busy = 1;
        g_eng.tail_left = g_eng.fade_tail;
        g_eng.building = 2u;
        return RETRY;
    }
    graph_clear();
    g_eng.graph = tag & 0xFFFFu;
    g_eng.building = 1;
    g_eng.master = 0.0f;
    g_eng.master_left = 0;
    return ST_OK;
}

/* TRLC-LINKS: REQ-FW-053 */
static uint32_t graph_end(const request *m)
{
    (void)m;
    mem_promote(); /* every node of the graph has its state now */
    g_eng.building = 0;
    graph_fade(1.0f, FADE_BLOCKS);
    return ST_OK;
}

/* TRLC-LINKS: REQ-FW-054 */
static uint32_t node_add(const request *m)
{
    if (ending_id != 0u && m->n != 0u && m->a[0] == T_MODULE + ending_id)
        return RETRY;
    return graph_add(m->target, m->a, m->n);
}

/* TRLC-LINKS: REQ-FW-120 */
static uint32_t param_set(const request *m)
{
    return graph_param(m->target, m->a[0], u2f(m->a[1]), m->n >= 3u ? u2f(m->a[2]) : RAMP_MS);
}

/* TRLC-LINKS: REQ-FW-120 */
static uint32_t param_set_many(const request *m)
{
    const uint32_t *a = m->a + 1;
    uint32_t k, st, bad = ST_OK;
    if (m->a[0] > (m->n - 1u) / 3u) /* (no 1 + 3 x count: it could wrap) */
        return ST_BAD_ARG;
    for (k = 0; k < m->a[0]; k++, a += 3) {
        st = graph_param(a[0], a[1], u2f(a[2]), RAMP_MS);
        bad = st == ST_OK ? bad : st;
    }
    return bad;
}

/* TRLC-LINKS: REQ-FW-008 */
static uint32_t bypass(const request *m)
{
    return graph_bypass(m->target, m->a[0]);
}

/* TRLC-LINKS: REQ-FW-055 */
static uint32_t node_reset(const request *m)
{
    return graph_reset_node(m->target);
}

/* TRLC-LINKS: REQ-FW-432 */
static uint32_t set_volume(const request *m)
{
    uint32_t w[2] = {0, f2u(RAMP_MS)};
    (void)m;
    mem_copy(w, operands, n_operands >= 2u ? 2u : 1u);
    return volume_set(w[0], u2f(w[1]));
}

/* TRLC-LINKS: REQ-FW-002 */
static uint32_t note_on(const request *m)
{
    if (hf(m->a[2]) > 0.0f)
        graph_part_event(m->a[0], EV_NOTE_ON, m->a + 1, 2);
    else
        graph_part_event(m->a[0], EV_NOTE_OFF, m->a + 1, 1);
    return ST_OK;
}

/* TRLC-LINKS: REQ-FW-002 */
static uint32_t note_off(const request *m)
{
    graph_part_event(m->a[0], EV_NOTE_OFF, m->a + 1, 1);
    return ST_OK;
}

/* TRLC-LINKS: REQ-FW-002 */
static uint32_t pitchbend(const request *m)
{
    graph_part_event(m->a[0], EV_BEND, m->a + 1, 1);
    return ST_OK;
}

/* TRLC-LINKS: REQ-FW-002 */
static uint32_t control(const request *m)
{
    graph_part_event(m->a[0], EV_CONTROL, m->a + 1, 2);
    return ST_OK;
}

/* TRLC-LINKS: REQ-FW-009 */
static uint32_t all_notes_off(const request *m)
{
    graph_part_event(m->n ? m->a[0] : PROTO_NONE, EV_ALL_OFF, 0, 0);
    return ST_OK;
}

/* TRLC-LINKS: REQ-FW-210 */
static uint32_t midi_route(const request *m)
{
    route_set(m->a[0], m->a[1]);
    return ST_OK;
}

/* TRLC-LINKS: REQ-FW-003 */
static uint32_t set_transport(const request *m)
{
    transport_set(m->a[0], hf(m->a[1]), hf(m->a[2]), hf(m->a[3]));
    return ST_OK;
}

/* TRLC-LINKS: REQ-FW-213 */
static uint32_t set_pattern(const request *m)
{
    return seq_pattern(m->a, m->n);
}

/* TRLC-LINKS: REQ-FW-213 */
static uint32_t set_chain(const request *m)
{
    return seq_chain(m->a, m->n);
}

/* TRLC-LINKS: REQ-FW-213 */
static uint32_t set_notes(const request *m)
{
    return seq_notes(m->a, m->n);
}

/* TRLC-LINKS: REQ-FW-055 */
static uint32_t command(const request *m)
{
    return graph_event(m->target, EV_COMMAND, m->a, m->n);
}

/* TRLC-LINKS: REQ-FW-209 */
static uint32_t resource_begin(const request *m)
{
    if (ending_id != 0u)
        return RETRY;
    return res_begin(m->a[0], m->a[1], m->a[2]);
}

/* TRLC-LINKS: REQ-FW-209 */
static uint32_t resource_data(const request *m)
{
    return res_data(m->a[0], m->a[1], m->a + 2, m->n - 2u);
}

/* TRLC-LINKS: REQ-FW-209 */
static uint32_t resource_end(const request *m)
{
    uint32_t status;
    if (ending_id != 0u)
        return RETRY; /* one answer is owed already */
    status = res_end(m->a[0]);
    if (status == LATER)
        ending_id = m->a[0];
    return status;
}

/* TRLC-LINKS: REQ-FW-209 */
static uint32_t resource_free(const request *m)
{
    if (ending_id != 0u)
        return RETRY;
    return res_free(m->n ? m->a[0] : PROTO_NONE);
}

/* TRLC-LINKS: REQ-FW-121 */
static uint32_t meter_sub(const request *m)
{
    uint32_t i, cnt = m->a[1];
    if (cnt > ENGINE_MAX_METERS || m->n - 2u < cnt)
        return ST_BAD_ARG;
    for (i = 0; i < cnt; i++) {
        g_eng.meter_ids[i] = m->a[2u + i] < BUF_COUNT ? m->a[2u + i] : BUF_ZERO;
        g_eng.meter_peak[i] = 0.0f;
        g_eng.meter_sq[i] = 0.0f;
    }
    g_eng.n_meters = cnt;
    g_eng.meter_count = 0;
    g_eng.meter_period = period_blocks(m->a[0]);
    if (g_eng.meter_period == 0u)
        g_eng.meter_period = 1; /* every block */
    return ST_OK;
}

/* TRLC-LINKS: REQ-FW-121 */
static uint32_t load_sub(const request *m)
{
    engine_load_every(m->n ? period_blocks(m->a[0]) : 0u);
    return ST_OK;
}

/* TRLC-LINKS: REQ-FW-237 */
static uint32_t levels(const request *m)
{
    (void)m;
    level_report();
    return ST_OK;
}

/* TRLC-LINKS: REQ-FW-010 */
static uint32_t echo(const request *m)
{
    if (m->n > REPORT_MAX - 2u)
        return ST_BAD_ARG;
    (void)engine_report(MSG_ECHO, m->a, m->n);
    return ST_OK;
}

/* ---- dispatch ---- */

typedef struct {
    uint32_t op, least; /* the operands it needs */
    uint32_t (*run)(const request *m);
} operation;

static const operation operations[] = {
    {OP_HELLO, 1u, hello},
    {OP_GRAPH_BEGIN, 0u, graph_begin},
    {OP_GRAPH_END, 0u, graph_end},
    {OP_NODE_ADD, 0u, node_add},
    {OP_PARAM_SET, 2u, param_set},
    {OP_PARAM_SET_MANY, 1u, param_set_many},
    {OP_BYPASS, 1u, bypass},
    {OP_NODE_RESET, 0u, node_reset},
    {OP_VOLUME, 1u, set_volume},
    {OP_NOTE_ON, 3u, note_on},
    {OP_NOTE_OFF, 2u, note_off},
    {OP_PITCHBEND, 2u, pitchbend},
    {OP_CONTROL, 3u, control},
    {OP_ALL_NOTES_OFF, 0u, all_notes_off},
    {OP_MIDI_ROUTE, 2u, midi_route},
    {OP_TRANSPORT, 4u, set_transport},
    {OP_PATTERN_SET, 3u, set_pattern},
    {OP_CHAIN_SET, 1u, set_chain},
    {OP_COMMAND, 1u, command},
    {OP_SEQ_NOTES, 8u, set_notes},
    {OP_RES_BEGIN, 3u, resource_begin},
    {OP_RES_DATA, 2u, resource_data},
    {OP_RES_END, 1u, resource_end},
    {OP_RES_FREE, 0u, resource_free},
    {OP_METER_SUB, 2u, meter_sub},
    {OP_LOAD_SUB, 0u, load_sub},
    {OP_LEVELS, 0u, levels},
    {OP_ECHO, 0u, echo},
};
#define N_OPERATIONS (sizeof(operations) / sizeof(operations[0]))

/* TRLC-LINKS: REQ-FW-010 */
static void ack(uint32_t op, uint32_t st)
{
    uint32_t m[3];
    if (!(tag & PROTO_TAG_ACK) && st == ST_OK)
        return;
    m[0] = tag & 0xFFFFu;
    m[1] = op;
    m[2] = st;
    engine_report(MSG_ACK, m, 3);
}

/* TRLC-LINKS: REQ-FW-010 */
static uint32_t run_operation(uint32_t op, const request *m)
{
    uint32_t k;
    for (k = 0; k < N_OPERATIONS; k++)
        if (operations[k].op == op)
            return m->n < operations[k].least ? ST_BAD_ARG : operations[k].run(m);
    return ST_BAD_OP;
}

/* TRLC-LINKS: REQ-FW-010, REQ-FW-055 */
/* ENGMODEL-LINKS: IF-FW-DSP-LINK, DO-FW-LINK-MESSAGE */
int proto_rx(const uint32_t *m, uint32_t n)
{
    request r;
    uint32_t op, status;
    if (!m || n < 3u || n > MSG_MAX)
        return 1;
    op = m[0] >> 24;
    if ((m[0] & 0xFFFFFFu) != n - 2u) {
        tag = 0;
        ack(op, ST_BAD_ARG);
        return 1;
    }
    if (g_eng.busy)
        return 0; /* fading out for a new graph: keep the message for later */
    r.target = m[1];
    tag = m[2];
    r.a = operands = m + 3;
    r.n = n_operands = n - 3u;
    status = run_operation(op, &r);
    if (status == RETRY)
        return 0;
    if (status == LATER)
        ending_tag = tag;
    else
        ack(op, status);
    return 1;
}

/* TRLC-LINKS: REQ-FW-201, REQ-FW-219 */
int proto_check_step(void)
{
    uint32_t status;
    if (mod_check_step())
        return 1;
    if (ending_id == 0u)
        return 0;
    status = res_end(ending_id);
    ending_id = 0;
    tag = ending_tag;
    ack(OP_RES_END, status);
    return 0;
}
