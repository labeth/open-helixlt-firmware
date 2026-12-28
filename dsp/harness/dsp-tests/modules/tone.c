/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Test module: what an instrument is told, as constant outputs: the sum of the numbers of the notes
 * that are on, the sum of their velocities, the last bend, and the tempo.
 * declare helix_class "synth";
 * declare author "open-helixlt";
 * declare license "GPL-3.0-or-later";
 * declare events "note_on note_off bend all_off"; */
#include "block.h"

typedef struct {
    float velocity[128];
    float bend, bpm;
} tone_state;

/* TRLC-LINKS: REQ-FW-210 */
static int tone_init(void *s)
{
    (void)s;
    return 1;
}

/* TRLC-LINKS: REQ-FW-208 */
static void tone_param(void *s, uint32_t i, float v)
{
    (void)i;
    ((tone_state *)s)->bpm = v;
}

/* TRLC-LINKS: REQ-FW-210, REQ-FW-213 */
static void tone_event(void *st, uint32_t kind, const uint32_t *a, uint32_t n)
{
    tone_state *s = (tone_state *)st;
    if (kind == EV_NOTE_ON && n == 2u)
        s->velocity[a[0] & 127u] = u2f(a[1]);
    else if (kind == EV_NOTE_OFF)
        s->velocity[a[0] & 127u] = 0.0f;
    else if (kind == EV_BEND)
        s->bend = u2f(a[0]);
    else if (kind == EV_ALL_OFF)
        mem_zero(s->velocity, 128u);
}

/* TRLC-LINKS: REQ-FW-210 */
static void tone_process(void *st, float *const *in, float *const *out, uint32_t n)
{
    const tone_state *s = (const tone_state *)st;
    float number = 0.0f, velocity = 0.0f;
    uint32_t i;
    (void)in;
    for (i = 0; i < 128u; i++) {
        number += s->velocity[i] > 0.0f ? (float)i : 0.0f;
        velocity += s->velocity[i];
    }
    for (i = 0; i < n; i++) {
        out[0][i] = number;
        out[1][i] = velocity;
        out[2][i] = s->bend;
        out[3][i] = s->bpm;
    }
}

static const blk_param params[] = {{20.0f, 300.0f, 120.0f, PF_TEMPO}};
const blk_class module_class = {0u, 0u, 4u, 1u, params, sizeof(tone_state),
                                tone_init, tone_param, tone_process, tone_event, 0, 0};
