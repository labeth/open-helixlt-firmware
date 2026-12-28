/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Direct-form FIR over a run-time impulse response (block.h fir_f), one block per call. The
 * history is a linear buffer: FIR_PAD spare words, taps - 1 old samples, then the n new ones; it
 * is shifted once per block. The SHARC runs asm/fir.s, the build host this C.
 */
#include "block.h"

#ifdef DSP_HOST
/* TRLC-LINKS: REQ-FW-206 */
void fir_f_run(fir_f *f, const float *x, float *y)
{
    float *b = f->hist + FIR_PAD, *p, acc;
    uint32_t t, k;
    for (t = 0; t < f->n; t++)
        b[f->taps - 1u + t] = x[t];
    for (t = 0; t < f->n; t++) {
        p = b + t;
        acc = 0.0f;
        for (k = 0; k < f->taps; k++)
            acc += f->h[k] * p[f->taps - 1u - k];
        y[t] = acc;
    }
    for (k = 0; k + 1u < f->taps; k++)
        b[k] = b[k + f->n];
}
#endif
