/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Engines that misbehave as MISBEHAVIOUR says, for tests of the host; build.sh adds this file.
 * - LONG_MESSAGE, NO_REPORTS: a module has damaged the memory of the link to the host. Some seconds after
 *   its start the engine sends wrongly or no more, and plays on. The sender of the engine's ohl.c has
 *   the name send_well then.
 * - LOST_LINK: DSP 2 does not find the head of the blocks of DSP 1 after its first starts.
 * - NEVER_LIVE: DSP 1 never plays a graph that comes some seconds after its first start, and says nothing.
 * - REFUSE_ONCE, REFUSE_ALWAYS: DSP 1 finds a wrong length in the end of such a graph, once or always.
 *   Its later starts are good ones.
 * - REFUSE_SOUNDS, REFUSE_ALL: in every start DSP 1 refuses the graphs that hold a sound of the library,
 *   or all of them. */
#include "engine.h"
#include "module.h"
#include "ohl.h"
#include "proto.h"

#define LONG_MESSAGE 1 /* a message is announced that can never arrive */
#define NO_REPORTS   2 /* the link lives, and no report comes */
#define LOST_LINK    3 /* both DSPs run, and the guitar does not arrive */
#define NEVER_LIVE    4
#define REFUSE_ONCE   5
#define REFUSE_ALWAYS 6
#define REFUSE_SOUNDS 7
#define REFUSE_ALL    8
#ifndef MISBEHAVIOUR
#define MISBEHAVIOUR LONG_MESSAGE
#endif
#define GOOD_BLOCKS 3000u

#if MISBEHAVIOUR >= LOST_LINK

/* (two words of the region that the boot leaves alone, behind those of engine/call.c) */
extern volatile uint32_t call_keep[];
#define STARTS     call_keep[6]
#define STARTS_NOT call_keep[7]

/* The number of this start since the power came, from 1 on. */
/* TRLC-LINKS: REQ-FW-309, REQ-FW-336, REQ-FW-337 */
static uint32_t start_number(void)
{
    static uint32_t is_counted;
    if (!is_counted) {
        STARTS = STARTS_NOT == ~STARTS ? STARTS + 1u : 1u;
        STARTS_NOT = ~STARTS;
        is_counted = 1u;
    }
    return STARTS;
}

#endif
#if MISBEHAVIOUR == LOST_LINK

#define BAD_STARTS 2u
#define TOO_FEW    5u /* words that the first buffer lacks: the next one begins with them */

/* How many words the receiver takes first, of a block of `all`. */
/* TRLC-LINKS: REQ-FW-309 */
uint32_t first_words(uint32_t all)
{
    return start_number() <= BAD_STARTS ? all - TOO_FEW : all;
}

#elif MISBEHAVIOUR > LOST_LINK

/* Whether the graph that is being built holds a sound of the library. */
/* TRLC-LINKS: REQ-FW-338 */
static int has_sound(void)
{
    uint32_t i;
    for (i = 0; i < g_eng.n_nodes; i++)
        if (g_eng.nodes[i].type >= T_MODULE)
            return 1;
    return 0;
}

/* Whether DSP 1 misbehaves now. */
/* TRLC-LINKS: REQ-FW-336, REQ-FW-337, REQ-FW-338, REQ-FW-339 */
static int is_bad(void)
{
    if (MISBEHAVIOUR >= REFUSE_SOUNDS)
        return g_eng.dsp == 1u && (MISBEHAVIOUR == REFUSE_ALL || has_sound());
    return g_eng.dsp == 1u && start_number() == 1u && g_eng.blk >= GOOD_BLOCKS;
}

/* Whether message `op` is the end of a graph that shall never play: it waits for ever. */
/* TRLC-LINKS: REQ-FW-336 */
int is_never_live(uint32_t op)
{
    return op == OP_GRAPH_END && is_bad();
}

/* By how many words the length of a message is wrong. `building` is the dispatcher's word that a graph
 * is being built: without it no message tells the host that the graph plays. */
/* TRLC-LINKS: REQ-FW-337 */
uint32_t words_too_many(uint32_t op, uint32_t *building)
{
    static uint32_t refused;
    if (op != OP_GRAPH_END || !is_bad() || (MISBEHAVIOUR == REFUSE_ONCE && refused))
        return 0u;
    refused = 1u;
    *building = 0u;
    return 1u;
}

#else

int send_well(struct ohl *o, uint32_t type, const uint32_t *payload, uint32_t n);

/* TRLC-LINKS: REQ-FW-052, REQ-FW-295 */
int ohl_send(struct ohl *o, uint32_t type, const uint32_t *payload, uint32_t n)
{
    static uint32_t announced;
    if (g_eng.blk < GOOD_BLOCKS)
        return send_well(o, type, payload, n);
    if (MISBEHAVIOUR == NO_REPORTS)
        return 1;
    if (!announced && o->out_len < OHL_OUT_WORDS) {
        announced = 1;
        o->out[(o->out_head + o->out_len++) % OHL_OUT_WORDS] = (type << 16) | 0xFFFFu;
    }
    return send_well(o, type, payload, n);
}

#endif
