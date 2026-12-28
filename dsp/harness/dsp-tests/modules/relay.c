/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Test module that breaks a rule of block.h: it sends an event, a note, and a meter value from its
 * event function, where only process() may. Its output counts the events it gets. It writes over the
 * words of the note 61, which it may only read.
 * declare helix_class "midi";
 * declare author "open-helixlt";
 * declare license "GPL-3.0-or-later";
 * declare events "note_on";
 * declare emits "note_on"; */
#include "block.h"

#define AWAY 0x7FC00000u /* no number of a note, and no velocity */

typedef struct {
    uint32_t got;
} relay_state;

/* TRLC-LINKS: REQ-FW-210 */
static int relay_init(void *s)
{
    (void)s;
    return 1;
}

/* TRLC-LINKS: REQ-FW-210 */
static void relay_param(void *s, uint32_t i, float v)
{
    (void)s;
    (void)i;
    (void)v;
}

/* TRLC-LINKS: REQ-FW-210 */
static void relay_process(void *st, float *const *in, float *const *out, uint32_t n)
{
    const relay_state *s = (const relay_state *)st;
    uint32_t i;
    (void)in;
    for (i = 0; i < n; i++)
        out[0][i] = (float)s->got;
}

/* TRLC-LINKS: REQ-FW-210, REQ-FW-055 */
static void relay_event(void *st, uint32_t kind, const uint32_t *a, uint32_t n)
{
    static const float level = 1.0f;
    relay_state *s = (relay_state *)st;
    uint32_t note[2] = {60u, 0u};
    (void)kind;
    if (n > 1u && a[0] == 61u)
        ((volatile uint32_t *)(uintptr_t)a)[0] = ((volatile uint32_t *)(uintptr_t)a)[1] = AWAY;
    s->got++;
    note[1] = f2u(0.5f);
    (void)mod_emit_event(EV_NOTE_ON, note, 2u);
    mod_meters(&level, 1u);
}

const blk_class module_class = {0u, 1u, 1u, 0u, 0, sizeof(relay_state),
                                relay_init, relay_param, relay_process, relay_event, 0, 0};
