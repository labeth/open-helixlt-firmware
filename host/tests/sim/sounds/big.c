/* A sound with a large image: 64 KB of data that is part of the file, so a preset with it shows how
 * long the largest images take to load. The scenario `load-times` plays it. */
/* declare helix_class "utility";
 * declare name "Big";
 * declare author "open-helixlt";
 * declare license "GPL-3.0-or-later"; */
#include "block.h"

#define TEN(x) x, x, x, x, x, x, x, x, x, x
#define HUNDRED(x) TEN(x), TEN(x), TEN(x), TEN(x), TEN(x), TEN(x), TEN(x), TEN(x), TEN(x), TEN(x)
#define THOUSAND(x)                                                                                        \
    HUNDRED(x), HUNDRED(x), HUNDRED(x), HUNDRED(x), HUNDRED(x), HUNDRED(x), HUNDRED(x), HUNDRED(x),        \
        HUNDRED(x), HUNDRED(x)
#define FOUR_THOUSAND(x) THOUSAND(x), THOUSAND(x), THOUSAND(x), THOUSAND(x)

/* a level for each place, close to 1; none is 0, so that all of them are in the image */
static const float level[16000] = {FOUR_THOUSAND(1.0f), FOUR_THOUSAND(0.99f), FOUR_THOUSAND(0.98f),
                                   FOUR_THOUSAND(0.97f)};

typedef struct {
    float place;
} big_state;

static int big_init(void *s)
{
    (void)s;
    return 1;
}

static void big_param(void *s, uint32_t i, float v)
{
    if (i == 0u)
        ((big_state *)s)->place = v;
}

static void big_process(void *st, float *const *in, float *const *out, uint32_t n)
{
    const float gain = level[(uint32_t)((big_state *)st)->place];
    uint32_t i;
    for (i = 0; i < n; i++)
        out[0][i] = in[0][i] * gain;
}

static const blk_param big_params[] = {{0.0f, 15999.0f, 0.0f, 0u}};
const blk_class module_class = {0u, 1u, 1u, 1u, big_params, sizeof(big_state),
                                big_init, big_param, big_process, 0, 0, 0};
