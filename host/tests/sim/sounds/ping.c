/* An instrument whose tone begins with a note and ends with it, at once: the scenario `dsp-full-drive`
 * measures with it how long a note waits. */
/* declare helix_class "keys";
 * declare name "Ping";
 * declare author "open-helixlt";
 * declare events "note_on, note_off";
 * declare license "GPL-3.0-or-later"; */
#include "block.h"

/* 1 kHz: half a period is 24 samples */
#define HALF 24u

typedef struct {
    float level;
    float sign;
    uint32_t at;
    uint32_t plays;
} ping_state;

static int ping_init(void *s)
{
    ((ping_state *)s)->sign = 1.0f;
    return 1;
}

static void ping_param(void *s, uint32_t i, float v)
{
    if (i == 0u)
        ((ping_state *)s)->level = v;
}

static void ping_event(void *s, uint32_t kind, const uint32_t *a, uint32_t n)
{
    (void)a;
    (void)n;
    if (kind == EV_NOTE_ON)
        ((ping_state *)s)->plays = 1u;
    if (kind == EV_NOTE_OFF)
        ((ping_state *)s)->plays = 0u;
}

static void ping_process(void *st, float *const *in, float *const *out, uint32_t n)
{
    ping_state *s = (ping_state *)st;
    uint32_t i;
    (void)in;
    for (i = 0; i < n; i++) {
        out[0][i] = (s->plays != 0u) ? s->sign * s->level : 0.0f;
        s->at++;
        if (s->at == HALF) {
            s->at = 0u;
            s->sign = -s->sign;
        }
    }
}

static const blk_param ping_params[] = {{0.0f, 1.0f, 0.2f, 0u}};
const blk_class module_class = {
    .n_out = 1u,
    .n_params = 1u,
    .params = ping_params,
    .state_size = sizeof(ping_state),
    .init = ping_init,
    .param = ping_param,
    .process = ping_process,
    .event = ping_event,
};
