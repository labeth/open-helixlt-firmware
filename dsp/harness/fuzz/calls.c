/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Which node a function of a module runs for (fuzz.h). A module gets only the address of its state, and in
 * the arenas of engine/mem.c a state without words has the address of the next one. build.sh compiles
 * engine/call.c with the names below, and here is what the engine calls. */
#include "engine.h"
#include "fuzz.h"

int real_call_init(node *nd);
void real_call_param(node *nd, uint32_t idx, float v);
void real_call_ramps(node *nd);
void real_call_process(node *nd, float *const *in, float *const *out);
void real_call_event(node *nd, uint32_t kind, const uint32_t *a, uint32_t n);
void real_call_reset(node *nd);
uint32_t real_call_idle(node *nd);

static const node *called;

/* TRLC-LINKS: REQ-FW-201 */
const blk_class *class_called(const void *st)
{
    if (!called || called->st != st)
        fault("a module runs without its node");
    return called->cls;
}

/* The node from now on; gives the one until now, for a call can lie within another. */
/* TRLC-LINKS: REQ-FW-201 */
static const node *enter(const node *nd)
{
    const node *before = called;
    called = nd;
    return before;
}

/* The state is the block that the node has just got. */
/* TRLC-LINKS: REQ-FW-201, REQ-FW-202 */
int call_init(node *nd)
{
    const node *before = enter(nd);
    int good;
    if (arena_last() != nd->st || arena_last_words() < nd->cls->state_size / (uint32_t)sizeof(uint32_t))
        fault("a state smaller than its class asks for");
    good = real_call_init(nd);
    called = before;
    return good;
}

/* TRLC-LINKS: REQ-FW-201 */
void call_param(node *nd, uint32_t idx, float v)
{
    const node *before = enter(nd);
    real_call_param(nd, idx, v);
    called = before;
}

/* TRLC-LINKS: REQ-FW-201 */
void call_ramps(node *nd)
{
    const node *before = enter(nd);
    real_call_ramps(nd);
    called = before;
}

/* TRLC-LINKS: REQ-FW-201 */
void call_process(node *nd, float *const *in, float *const *out)
{
    const node *before = enter(nd);
    real_call_process(nd, in, out);
    called = before;
}

/* TRLC-LINKS: REQ-FW-201 */
void call_event(node *nd, uint32_t kind, const uint32_t *a, uint32_t n)
{
    const node *before = enter(nd);
    real_call_event(nd, kind, a, n);
    called = before;
}

/* TRLC-LINKS: REQ-FW-201 */
void call_reset(node *nd)
{
    const node *before = enter(nd);
    real_call_reset(nd);
    called = before;
}

/* TRLC-LINKS: REQ-FW-201 */
uint32_t call_idle(node *nd)
{
    const node *before = enter(nd);
    uint32_t more = real_call_idle(nd);
    called = before;
    return more;
}
