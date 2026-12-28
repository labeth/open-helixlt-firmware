/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Test module: takes about as many cycles as its parameter says, in thousands, and gives out 1.
 * declare helix_class "utility";
 * declare author "open-helixlt";
 * declare license "GPL-3.0-or-later"; */
#include "block.h"

typedef struct {
    uint32_t turns;
    volatile uint32_t count;
} slow_state;

/* Cycles of one turn of the loop below, at least. */
#define TURN_CYCLES 4u

/* TRLC-LINKS: REQ-FW-204 */
static int slow_init(void *s)
{
    (void)s;
    return 1;
}

/* TRLC-LINKS: REQ-FW-204 */
static void slow_param(void *s, uint32_t i, float v)
{
    (void)i;
    ((slow_state *)s)->turns = (uint32_t)v * (1000u / TURN_CYCLES);
}

/* TRLC-LINKS: REQ-FW-204 */
static void slow_process(void *st, float *const *in, float *const *out, uint32_t n)
{
    slow_state *s = (slow_state *)st;
    uint32_t i;
    for (i = 0; i < s->turns; i++)
        s->count += i;
    for (i = 0; i < n; i++)
        out[0][i] = in[0][i] + 1.0f;
}

static const blk_param params[] = {{0.0f, 1000.0f, 0.0f, PF_INT}};
const blk_class module_class = {0u, 1u, 1u, 1u, params, sizeof(slow_state),
                                slow_init, slow_param, slow_process, 0, 0, 0};
