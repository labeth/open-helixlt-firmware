/* A sound that becomes louder, like a delay whose repeats grow, only faster: 100 dB in a second. It ends
 * above the level at which a DSP bypasses a sound and below the one at which the guard shuts. The
 * scenarios `dsp-loud` and `dsp-loud-second` play it. */
/* declare helix_class "utility";
 * declare name "Loud";
 * declare author "open-helixlt";
 * declare license "GPL-3.0-or-later"; */
#include "block.h"

#ifndef RISE
/* the gain of a block: 100 dB in the 1500 blocks of a second */
#define RISE 1.0077048f
#define START 1.0f
/* 237 dB: with the tone of the scenarios it gives about 210 dB over full scale */
#define MOST 7e11f
#endif

typedef struct {
    float level;
    float gain;
} loud_state;

static int loud_init(void *s)
{
    ((loud_state *)s)->gain = START;
    return 1;
}

static void loud_param(void *s, uint32_t i, float v)
{
    if (i == 0u)
        ((loud_state *)s)->level = v;
}

static void loud_process(void *st, float *const *in, float *const *out, uint32_t n)
{
    loud_state *s = (loud_state *)st;
    float gain = s->gain * s->level;
    uint32_t i;
    for (i = 0; i < n; i++)
        out[0][i] = in[0][i] * gain;
    if (s->gain < MOST)
        s->gain *= RISE;
}

static const blk_param loud_params[] = {{0.0f, 1.0f, 1.0f, 0u}};
const blk_class module_class = {0u, 1u, 1u, 1u, loud_params, sizeof(loud_state),
                                loud_init, loud_param, loud_process, 0, 0, 0};
