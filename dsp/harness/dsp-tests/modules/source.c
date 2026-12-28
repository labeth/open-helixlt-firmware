/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Test module: a MIDI source. A block whose first sample is above 0 starts as many notes as that
 * sample says, from 60 up, with velocity 0.5; one below 0 sends a pitch bend of that many
 * semitones. Its output counts the events the engine has taken.
 * declare helix_class "midi";
 * declare author "open-helixlt";
 * declare license "GPL-3.0-or-later";
 * declare emits "note_on bend"; */
#include "block.h"

typedef struct {
    uint32_t taken;
} source_state;

/* TRLC-LINKS: REQ-FW-210 */
static int source_init(void *s)
{
    (void)s;
    return 1;
}

/* TRLC-LINKS: REQ-FW-210 */
static void source_param(void *s, uint32_t i, float v)
{
    (void)s;
    (void)i;
    (void)v;
}

/* TRLC-LINKS: REQ-FW-210 */
static void source_process(void *st, float *const *in, float *const *out, uint32_t n)
{
    source_state *s = (source_state *)st;
    float x = in[0][0];
    uint32_t i, notes = x > 0.0f ? (uint32_t)x : 0u, a[2];
    a[1] = f2u(0.5f);
    for (i = 0; i < notes; i++) {
        a[0] = 60u + i;
        s->taken += (uint32_t)mod_emit_event(EV_NOTE_ON, a, 2u);
    }
    a[0] = f2u(x);
    if (x < 0.0f)
        s->taken += (uint32_t)mod_emit_event(EV_BEND, a, 1u);
    for (i = 0; i < n; i++)
        out[0][i] = (float)s->taken;
}

const blk_class module_class = {0u, 1u, 1u, 0u, 0, sizeof(source_state),
                                source_init, source_param, source_process, 0, 0, 0};
