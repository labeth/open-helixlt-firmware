/* A sound that stops its DSP: after some seconds it never returns, while the interrupts of the
 * link go on. The scenarios `dsp-stop` and `dsp-stop-stored` play it. */
/* declare helix_class "utility";
 * declare name "Hang";
 * declare author "open-helixlt";
 * declare license "GPL-3.0-or-later"; */
#include "block.h"

typedef struct {
    float after;
    uint32_t blocks;
} hang_state;

static int hang_init(void *s)
{
    (void)s;
    return 1;
}

static void hang_param(void *s, uint32_t i, float v)
{
    if (i == 0u)
        ((hang_state *)s)->after = v;
}

static void hang_process(void *st, float *const *in, float *const *out, uint32_t n)
{
    hang_state *s = (hang_state *)st;
    volatile uint32_t *blocks = &s->blocks;
    uint32_t i;
    for (i = 0; i < n; i++)
        out[0][i] = in[0][i];
    *blocks += 1u;
    /* 1500 blocks of 32 frames are a second */
    while (*blocks >= (uint32_t)(s->after * 1500.0f)) {
    }
}

static const blk_param hang_params[] = {{2.0f, 60.0f, 2.0f, 0u}};
const blk_class module_class = {0u, 1u, 1u, 1u, hang_params, sizeof(hang_state),
                                hang_init, hang_param, hang_process, 0, 0, 0};
