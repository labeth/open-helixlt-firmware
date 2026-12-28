/* An instrument that gets louder by 1 dB in each block, stays just below the level at which a DSP bypasses
 * a sound, and ends after 0.4 s. One of them is only limited. Two at once, with their parts turned up, shut
 * the guard: they give the same signal, so their sum is 6 dB louder. The scenario `dsp-shut` plays this one
 * and `thump`. */
/* declare helix_class "keys";
 * declare name "Swell";
 * declare author "open-helixlt";
 * declare license "GPL-3.0-or-later"; */
#include "block.h"

#define RISE 1.1220185f
/* 205.5 dB */
#define MOST 1.884e10f
#define BLOCKS 600u

typedef struct {
    float level;
    float gain;
    uint32_t left;
} swell_state;

static int swell_init(void *s)
{
    ((swell_state *)s)->gain = 1.0f;
    ((swell_state *)s)->left = BLOCKS;
    return 1;
}

static void swell_param(void *s, uint32_t i, float v)
{
    if (i == 0u)
        ((swell_state *)s)->level = v;
}

/* a square wave: the sign changes with each block */
static void swell_process(void *st, float *const *in, float *const *out, uint32_t n)
{
    swell_state *s = (swell_state *)st;
    float x = s->gain * s->level;
    uint32_t i;
    (void)in;
    if (s->left == 0u)
        x = 0.0f;
    else
        s->left--;
    if ((s->left & 1u) != 0u)
        x = -x;
    for (i = 0; i < n; i++)
        out[0][i] = x;
    s->gain *= RISE;
    if (s->gain > MOST)
        s->gain = MOST;
}

static const blk_param swell_params[] = {{0.0f, 1.0f, 1.0f, 0u}};
const blk_class module_class = {0u, 0u, 1u, 1u, swell_params, sizeof(swell_state),
                                swell_init, swell_param, swell_process, 0, 0, 0};
