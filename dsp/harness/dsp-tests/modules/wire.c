/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Test module: gives out what comes in, times its parameter.
 * declare helix_class "utility";
 * declare author "open-helixlt";
 * declare license "GPL-3.0-or-later"; */
#include "block.h"

/* TRLC-LINKS: REQ-FW-238 */
static int wire_init(void *s)
{
    (void)s;
    return 1;
}

/* TRLC-LINKS: REQ-FW-238 */
static void wire_param(void *s, uint32_t i, float v)
{
    ((float *)s)[i] = v;
}

/* TRLC-LINKS: REQ-FW-238 */
static void wire_process(void *s, float *const *in, float *const *out, uint32_t n)
{
    float gain = *(const float *)s;
    uint32_t i;
    for (i = 0; i < n; i++)
        out[0][i] = in[0][i] * gain;
}

static const blk_param params[] = {{0.0f, 1.0f, 1.0f, 0}};
const blk_class module_class = {0u, 1u, 1u, 1u, params, sizeof(float),
                                wire_init, wire_param, wire_process, 0, 0, 0};
