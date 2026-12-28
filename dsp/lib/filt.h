/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Low-pass biquad (transposed direct form II), coefficients from R. Bristow-Johnson, "Cookbook
 * formulae for audio EQ biquad filter coefficients" (public note).
 */
#ifndef FILT_H
#define FILT_H

#include <stdint.h>

typedef struct biquad {
    float b0, b1, b2, a1, a2;
    float z1, z2;
} biquad;

void bq_lowpass(biquad *f, float hz, float q);
void bq_reset(biquad *f);
/* n samples from x to y, which may be the same buffer. */
void bq_block(biquad *f, const float *x, float *y, uint32_t n);

#endif
