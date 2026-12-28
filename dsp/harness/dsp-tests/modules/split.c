/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Test module: gives out what comes in, and twice that on a second output.
 * declare helix_class "utility";
 * declare author "open-helixlt";
 * declare license "GPL-3.0-or-later"; */
#include "block.h"

/* TRLC-LINKS: REQ-FW-238 */
static int split_init(void *s)
{
    (void)s;
    return 1;
}

/* TRLC-LINKS: REQ-FW-238 */
static void split_param(void *s, uint32_t i, float v)
{
    (void)s;
    (void)i;
    (void)v;
}

/* TRLC-LINKS: REQ-FW-238 */
static void split_process(void *s, float *const *in, float *const *out, uint32_t n)
{
    uint32_t i;
    (void)s;
    for (i = 0; i < n; i++) {
        out[0][i] = in[0][i];
        out[1][i] = in[0][i] * 2.0f;
    }
}

const blk_class module_class = {0u, 1u, 2u, 0u, 0, sizeof(float),
                                split_init, split_param, split_process, 0, 0, 0};
