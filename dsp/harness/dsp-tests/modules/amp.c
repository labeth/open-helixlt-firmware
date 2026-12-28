/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Test module: the engine's neural amp with the model its parameter names. Hasty: it calls the
 * set-up of the model only once, so it plays with one that is not ready.
 * declare helix_class "amp";
 * declare author "open-helixlt";
 * declare license "GPL-3.0-or-later"; */
#include "block.h"

typedef struct {
    void *nam;
    uint32_t id, pending, hasty;
} amp_state;

/* TRLC-LINKS: REQ-FW-207 */
static int amp_init(void *st)
{
    amp_state *s = (amp_state *)st;
    s->nam = mod_nam_new();
    return s->nam != 0;
}

/* TRLC-LINKS: REQ-FW-207 */
static void amp_param(void *st, uint32_t i, float v)
{
    amp_state *s = (amp_state *)st;
    if (i) {
        s->hasty = v > 0.0f;
        return;
    }
    s->id = (uint32_t)v;
    s->pending = 1u;
}

/* TRLC-LINKS: REQ-FW-207 */
static int amp_idle(void *st)
{
    amp_state *s = (amp_state *)st;
    if (s->nam && s->pending)
        s->pending = mod_nam_load(s->nam, s->id) == NAM_MORE && !s->hasty;
    return (int)s->pending;
}

/* TRLC-LINKS: REQ-FW-207 */
static void amp_process(void *st, float *const *in, float *const *out, uint32_t n)
{
    void *nam = ((amp_state *)st)->nam;
    if (nam)
        mod_nam_run(nam, in[0], out[0]);
    else
        mem_zero(out[0], n);
}

static const blk_param params[] = {{0.0f, 255.0f, 0.0f, PF_INT | PF_MODEL}, {0.0f, 1.0f, 0.0f, PF_INT}};
const blk_class module_class = {0u, 1u, 1u, 2u, params, sizeof(amp_state),
                                amp_init, amp_param, amp_process, 0, 0, amp_idle};
