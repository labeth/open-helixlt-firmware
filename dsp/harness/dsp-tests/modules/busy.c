/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Test module: gives out how often its idle work was called; a call takes some thousand cycles.
 * declare helix_class "utility";
 * declare author "open-helixlt";
 * declare license "GPL-3.0-or-later"; */
#include "block.h"

typedef struct {
    uint32_t calls;
} busy_state;

/* TRLC-LINKS: REQ-FW-227 */
static int busy_init(void *s)
{
    (void)s;
    return 1;
}

/* TRLC-LINKS: REQ-FW-227 */
static void busy_param(void *s, uint32_t i, float v)
{
    (void)s;
    (void)i;
    (void)v;
}

/* TRLC-LINKS: REQ-FW-227 */
static int busy_idle(void *s)
{
    volatile uint32_t k;
    for (k = 0; k < 1000u; k++) {
    }
    ((busy_state *)s)->calls++;
    return 0;
}

/* TRLC-LINKS: REQ-FW-227 */
static void busy_process(void *s, float *const *in, float *const *out, uint32_t n)
{
    uint32_t i;
    (void)in;
    for (i = 0; i < n; i++)
        out[0][i] = (float)((const busy_state *)s)->calls;
}

const blk_class module_class = {0u, 0u, 1u, 0u, 0, sizeof(busy_state),
                                busy_init, busy_param, busy_process, 0, 0, busy_idle};
