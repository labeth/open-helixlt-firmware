/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Every call into a node. Two things stand around it, both for modules that stop the DSP
 * (the nodes of the engine itself, and there are more of them, do without):
 * - the call itself, in two words that a reset leaves alone (nothing of the image lies there, so the
 *   boot does not write them): a DSP that starts again after a stop tells the host which sound it was in;
 * - marks in the lowest part of the stack, which no sound within its limit reaches (stack_words of
 *   limits.toml): one that has written there may have written into the state of the sounds below as well,
 *   so the DSP stops at once. The marks lie STACK_STEP words apart: a sound that skips all of them, or
 *   writes just this value, is not seen.
 */
#include "engine.h"
#include "module.h"

#define CALL_MARK    0x5CA10000u
#define STACK_MARK   0xA5C3F10Eu
#define STACK_STEP   64u
#define STACK_MARKS  4u

#ifdef DSP_HOST
static volatile uint32_t call_keep[2], stack_low[STACK_MARKS * STACK_STEP];
#else
/* (board/engine21469.mem) */
extern volatile uint32_t call_keep[2], stack_low[];
#endif

/* TRLC-LINKS: REQ-FW-320 */
void call_start(void)
{
    uint32_t i, w = call_keep[0];
    if (call_keep[1] == ~w && (w & 0xFFFF0000u) == CALL_MARK)
        g_eng.stopped_in = w & 0xFFFFu;
    call_keep[0] = 0;
    for (i = 0; i < STACK_MARKS; i++)
        stack_low[i * STACK_STEP] = STACK_MARK;
}

/* TRLC-LINKS: REQ-FW-320 */
static void enter(const node *nd, uint32_t function)
{
    uint32_t w = CALL_MARK | function << 8 | nd->slot;
    if (nd->type < T_MODULE)
        return;
    call_keep[0] = w;
    call_keep[1] = ~w;
}

/* TRLC-LINKS: REQ-FW-001, REQ-FW-320 */
uint32_t call_slot(void) { return call_keep[0] & 0xFFu; }

/* Interrupts go on, so that the outputs fall silent; the host starts a DSP again that reports no more. */
/* TRLC-LINKS: REQ-FW-320 */
static void stop(void)
{
    static volatile uint32_t stopped;
    stopped = 1u;
    while (stopped) {
    }
}

/* TRLC-LINKS: REQ-FW-320 */
static void leave(void)
{
    uint32_t i, damage = 0;
    if (call_keep[0] == 0u)
        return;
    for (i = 0; i < STACK_MARKS; i++)
        damage |= stack_low[i * STACK_STEP] ^ STACK_MARK;
    if (damage)
        stop();
    call_keep[0] = 0;
}

/* TRLC-LINKS: REQ-FW-054, REQ-FW-320 */
int call_init(node *nd)
{
    int good = 1;
    if (nd->cls->init) {
        enter(nd, CALL_INIT);
        good = nd->cls->init(nd->st);
        leave();
    }
    return good;
}

/* TRLC-LINKS: REQ-FW-120, REQ-FW-320 */
void call_param(node *nd, uint32_t idx, float v)
{
    enter(nd, CALL_PARAM);
    nd->cls->param(nd->st, idx, v);
    leave();
}

/* (what asm/eng_kern.s knows of the table) */
typedef char ramps_as_in_assembly[BLK_MAX_PARAMS == 40u && sizeof(moving) == 4u * sizeof(uint32_t) ? 1 : -1];

/* A step of all ramps of the node. After a change of snapshot there are many: one record and one check for
 * them together. */
/* TRLC-LINKS: REQ-FW-120, REQ-FW-320 */
void call_ramps(node *nd)
{
    ramp_call to;
    if (nd->ramping == 0u)
        return;
    to.param = nd->cls->param;
    to.st = nd->st;
    enter(nd, CALL_PARAM);
    nd->ramping -= eng_ramps(nd->p, &to, nd->ramping);
    leave();
}

/* TRLC-LINKS: REQ-FW-001, REQ-FW-320 */
void call_process(node *nd, float *const *in, float *const *out)
{
    enter(nd, CALL_PROCESS);
    nd->cls->process(nd->st, in, out, DSP_BLOCK);
    leave();
}

/* TRLC-LINKS: REQ-FW-210, REQ-FW-320 */
void call_event(node *nd, uint32_t kind, const uint32_t *a, uint32_t n)
{
    if (!nd->cls->event)
        return;
    enter(nd, CALL_EVENT);
    nd->cls->event(nd->st, kind, a, n);
    leave();
}

/* TRLC-LINKS: REQ-FW-055, REQ-FW-320 */
void call_reset(node *nd)
{
    if (!nd->cls->reset)
        return;
    enter(nd, CALL_RESET);
    nd->cls->reset(nd->st);
    leave();
}

/* TRLC-LINKS: REQ-FW-054, REQ-FW-320 */
uint32_t call_idle(node *nd)
{
    int more;
    enter(nd, CALL_IDLE);
    more = nd->cls->idle(nd->st);
    leave();
    return more != 0;
}
