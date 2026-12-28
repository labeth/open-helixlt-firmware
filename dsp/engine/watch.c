/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Sounds that take too long: when blocks overrun again and again, the module that took most of
 * the time of the last one is bypassed and the host is told (MSG_NODE_FAULT).
 */
#include "engine.h"
#include "module.h"
#include "proto.h"

#define WATCH_OVERRUNS  8u    /* this many ... */
#define WATCH_BLOCKS    1500u /* ... within this many blocks (1 s) */

/* the late blocks since the start or the last bypass, and the numbers of the latest ones */
static uint32_t count, late[WATCH_OVERRUNS];

/* TRLC-LINKS: REQ-FW-204 */
void watch_reset(void)
{
    count = 0;
}

/* The module that runs and took the most cycles; ENGINE_MAX_NODES: none does. */
/* TRLC-LINKS: REQ-FW-204 */
static uint32_t slowest(void)
{
    uint32_t i, at = ENGINE_MAX_NODES, most = 0, n = graph_count();
    for (i = 0; i < n; i++) {
        const node *nd = &g_eng.nodes[i];
        if (nd->type < T_MODULE || nd->bypass == BYP_BYPASS || nd->cycles <= most)
            continue;
        most = nd->cycles;
        at = i;
    }
    return at;
}

/* The second is any one: the oldest of the latest late blocks says whether they all lie within it. */
/* TRLC-LINKS: REQ-FW-204, REQ-FW-132 */
void watch_overrun(void)
{
    uint32_t i;
    late[count++ % WATCH_OVERRUNS] = g_eng.blocks;
    if (count < WATCH_OVERRUNS || g_eng.blocks - late[count % WATCH_OVERRUNS] > WATCH_BLOCKS)
        return;
    count = 0;
    i = slowest();
    if (i < ENGINE_MAX_NODES)
        graph_fault(i, FAULT_OVERRUN, g_eng.nodes[i].cycles);
}
