/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Test module that breaks its limit: from the function that the first control names (CALL_* of engine.h)
 * it writes as many words down the stack as the second one says, from the next call of that function on, of
 * any node of the module. No array says so, or soundc would refuse it.
 * declare helix_class "synth";
 * declare author "open-helixlt";
 * declare license "GPL-3.0-or-later";
 * declare events "note_on"; */
#include "block.h"

static uint32_t function, words;

/* TRLC-LINKS: REQ-FW-320 */
static void dig(uint32_t from)
{
    volatile uint32_t top = 0u;
    volatile uint32_t *p = &top;
    uint32_t i;
    if (from != function)
        return;
    for (i = 0; i < words; i++)
        p[-(int32_t)i] = i;
}

/* TRLC-LINKS: REQ-FW-320 */
static int deep_init(void *s)
{
    (void)s;
    dig(1u);
    return 1;
}

/* TRLC-LINKS: REQ-FW-320 */
static void deep_param(void *s, uint32_t i, float v)
{
    (void)s;
    dig(2u);
    if (i == 0u)
        function = (uint32_t)v;
    else
        words = (uint32_t)v;
}

/* TRLC-LINKS: REQ-FW-320 */
static void deep_process(void *s, float *const *in, float *const *out, uint32_t n)
{
    (void)s;
    (void)in;
    dig(3u);
    mem_zero(out[0], n);
}

/* TRLC-LINKS: REQ-FW-320 */
static void deep_event(void *s, uint32_t kind, const uint32_t *a, uint32_t n)
{
    (void)s;
    (void)kind;
    (void)a;
    (void)n;
    dig(4u);
}

/* TRLC-LINKS: REQ-FW-320 */
static void deep_reset(void *s)
{
    (void)s;
    dig(5u);
}

/* TRLC-LINKS: REQ-FW-320 */
static int deep_idle(void *s)
{
    (void)s;
    dig(6u);
    return 0;
}

static const blk_param params[] = {{0.0f, 6.0f, 0.0f, PF_INT}, {0.0f, 2000.0f, 0.0f, PF_INT}};
const blk_class module_class = {0u, 0u, 1u, 2u, params, sizeof(uint32_t),
                                deep_init, deep_param, deep_process, deep_event, deep_reset, deep_idle};
