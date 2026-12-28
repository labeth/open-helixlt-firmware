/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later */
#include "filt.h"
#include "dmath.h"
#include "dsp.h"

/* TRLC-LINKS: REQ-FW-001 */
void bq_reset(biquad *f)
{
    f->z1 = f->z2 = 0.0f;
}

/* TRLC-LINKS: REQ-FW-001 */
void bq_lowpass(biquad *f, float hz, float q)
{
    float w = DM_2PI * hz / DSP_FS_F, cw = dm_cos(w), alpha = dm_sin(w) / (2.0f * q);
    float a0 = 1.0f / (1.0f + alpha);
    f->b1 = (1.0f - cw) * a0;
    f->b0 = f->b2 = f->b1 * 0.5f;
    f->a1 = -2.0f * cw * a0;
    f->a2 = (1.0f - alpha) * a0;
}

/* Flushes a tiny state (the SHARC flushes denormals; the build host would slow down). */
/* TRLC-LINKS: REQ-FW-001 */
static float settled(float z)
{
    return dm_fabs(z) < 1e-20f ? 0.0f : z;
}

/* TRLC-LINKS: REQ-FW-001 */
void bq_block(biquad *f, const float *x, float *y, uint32_t n)
{
    float z1 = f->z1, z2 = f->z2, in, out;
    uint32_t i;
    for (i = 0; i < n; i++) {
        in = x[i];
        out = f->b0 * in + z1;
        z1 = f->b1 * in - f->a1 * out + z2;
        z2 = f->b2 * in - f->a2 * out;
        y[i] = out;
    }
    f->z1 = settled(z1);
    f->z2 = settled(z2);
}
