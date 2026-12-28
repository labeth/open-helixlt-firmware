/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Test module: init fails for every second node of the module. The outputs: how often init failed, and how
 * often another function was called with a state whose init had failed.
 * declare helix_class "synth";
 * declare author "open-helixlt";
 * declare license "GPL-3.0-or-later";
 * declare events "note_on note_off bend all_off"; */
#include "block.h"

typedef struct {
    uint32_t failed;
} fails_state;

static uint32_t inits, failures, calls;

/* TRLC-LINKS: REQ-FW-202 */
static void seen(const void *s)
{
    calls += ((const fails_state *)s)->failed;
}

/* TRLC-LINKS: REQ-FW-202 */
static int fails_init(void *st)
{
    fails_state *s = (fails_state *)st;
    seen(s); /* (a second init would be as wrong) */
    s->failed = inits & 1u;
    failures += s->failed;
    inits++;
    return s->failed == 0u;
}

/* TRLC-LINKS: REQ-FW-202 */
static void fails_param(void *s, uint32_t i, float v)
{
    (void)i;
    (void)v;
    seen(s);
}

/* TRLC-LINKS: REQ-FW-202 */
static void fails_process(void *s, float *const *in, float *const *out, uint32_t n)
{
    uint32_t i;
    (void)in;
    seen(s);
    for (i = 0; i < n; i++) {
        out[0][i] = (float)failures;
        out[1][i] = (float)calls;
    }
}

/* TRLC-LINKS: REQ-FW-202 */
static void fails_event(void *s, uint32_t kind, const uint32_t *a, uint32_t n)
{
    (void)kind;
    (void)a;
    (void)n;
    seen(s);
}

/* TRLC-LINKS: REQ-FW-202 */
static void fails_reset(void *s)
{
    seen(s);
}

/* TRLC-LINKS: REQ-FW-202 */
static int fails_idle(void *s)
{
    seen(s);
    return 0;
}

static const blk_param params[] = {{20.0f, 300.0f, 120.0f, PF_TEMPO}};
const blk_class module_class = {0u, 0u, 2u, 1u, params, sizeof(fails_state),
                                fails_init, fails_param, fails_process, fails_event, fails_reset, fails_idle};
