/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Test module: a shaper with two curves. It needs every kind of relocation: calls to an import and
 * to its own functions, a table of functions (its class), constants and zeroed data.
 * declare helix_class "drive";
 * declare author "open-helixlt";
 * declare license "GPL-3.0-or-later"; */
#include <math.h>
#include "block.h"

typedef struct {
    float drive;
    uint32_t curve;
} shape_state;

/* TRLC-LINKS: REQ-FW-200 */
static float soft(float x) { return tanhf(x); }

/* TRLC-LINKS: REQ-FW-200 */
static float hard(float x) { return x > 0.5f ? 0.5f : (x < -0.5f ? -0.5f : x); }

static const float level[] = {1.0f, 2.0f};
static float last[DSP_BLOCK];

/* TRLC-LINKS: REQ-FW-200 */
static int shape_init(void *s)
{
    (void)s;
    return last[0] == 0.0f && last[DSP_BLOCK - 1] == 0.0f;
}

/* TRLC-LINKS: REQ-FW-200 */
static void shape_param(void *st, uint32_t i, float v)
{
    shape_state *s = (shape_state *)st;
    if (i == 0u)
        s->drive = v;
    else
        s->curve = (uint32_t)v;
}

/* TRLC-LINKS: REQ-FW-200, REQ-FW-212 */
static void shape_process(void *st, float *const *in, float *const *out, uint32_t n)
{
    const shape_state *s = (const shape_state *)st;
    float meters[2] = {0.0f, 0.0f};
    uint32_t i, k = s->curve & 1u;
    for (i = 0; i < n; i++) {
        float x = in[0][i] * s->drive;
        last[i] = level[k] * (k ? hard(x) : soft(x));
        out[0][i] = last[i];
        meters[0] = fabsf(last[i]) > meters[0] ? fabsf(last[i]) : meters[0];
    }
    meters[1] = -s->drive;
    mod_meters(meters, 2u);
}

static const blk_param params[] = {{0.0f, 10.0f, 1.0f, PF_SMOOTH}, {0.0f, 1.0f, 0.0f, PF_INT}};
const blk_class module_class = {0u, 1u, 1u, 2u, params, sizeof(shape_state),
                                shape_init, shape_param, shape_process, 0, 0, 0};
