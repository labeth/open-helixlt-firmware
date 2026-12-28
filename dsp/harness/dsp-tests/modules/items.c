/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Test module: the numbers of its impulse response and its model as constant outputs, and how often it was
 * given one.
 * declare helix_class "utility";
 * declare author "open-helixlt";
 * declare license "GPL-3.0-or-later"; */
#include "block.h"

typedef struct {
    float told[3];
} items_state;

/* TRLC-LINKS: REQ-FW-228 */
static int items_init(void *s)
{
    (void)s;
    return 1;
}

/* TRLC-LINKS: REQ-FW-228 */
static void items_param(void *st, uint32_t i, float v)
{
    items_state *s = (items_state *)st;
    s->told[i] = v;
    s->told[2] += 1.0f;
}

/* TRLC-LINKS: REQ-FW-228 */
static void items_process(void *st, float *const *in, float *const *out, uint32_t n)
{
    const items_state *s = (const items_state *)st;
    uint32_t c, i;
    (void)in;
    for (c = 0; c < 3u; c++)
        for (i = 0; i < n; i++)
            out[c][i] = s->told[c];
}

static const blk_param params[] = {{0.0f, 255.0f, 0.0f, PF_INT | PF_IR},
                                   {0.0f, 255.0f, 6.0f, PF_INT | PF_MODEL}};
const blk_class module_class = {0u, 0u, 3u, 2u, params, sizeof(items_state),
                                items_init, items_param, items_process, 0, 0, 0};
