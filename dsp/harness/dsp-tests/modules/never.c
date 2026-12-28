/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Test module: its set-up goes on until it gets the model that its parameter names, so it never ends when
 * that model was not sent. It would give out silence.
 * declare helix_class "amp";
 * declare author "open-helixlt";
 * declare license "GPL-3.0-or-later"; */
#include "block.h"

typedef struct {
    uint32_t id;
} never_state;

/* TRLC-LINKS: REQ-FW-239 */
static int never_init(void *s)
{
    (void)s;
    return 1;
}

/* TRLC-LINKS: REQ-FW-239 */
static void never_param(void *s, uint32_t i, float v)
{
    (void)i;
    ((never_state *)s)->id = (uint32_t)v;
}

/* TRLC-LINKS: REQ-FW-239 */
static int never_idle(void *st)
{
    const never_state *s = (const never_state *)st;
    uint32_t words;
    return s->id != 0u && !mod_resource(s->id, RES_MODEL, &words);
}

/* TRLC-LINKS: REQ-FW-239 */
static void never_process(void *s, float *const *in, float *const *out, uint32_t n)
{
    uint32_t i;
    (void)s;
    (void)in;
    for (i = 0; i < n; i++)
        out[0][i] = 0.0f;
}

static const blk_param params[] = {{0.0f, 255.0f, 0.0f, PF_INT | PF_MODEL}};
const blk_class module_class = {0u, 1u, 1u, 1u, params, sizeof(never_state),
                                never_init, never_param, never_process, 0, 0, never_idle};
