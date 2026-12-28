/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Test module: calls a service of the engine some times in a block, and gives out how many calls the
 * engine took. Its item is a response with the id 2.
 * declare helix_class "utility";
 * declare author "open-helixlt";
 * declare license "GPL-3.0-or-later"; */
#include "block.h"

enum { ITEM, NO_ITEM, EVENT, METERS, REPORT, LONG_REPORT, PHASE, SERVICES };
#define LONGEST 64u

typedef struct {
    uint32_t service, times;
    uint32_t payload[LONGEST];
    float meters[4];
} services_state;

/* TRLC-LINKS: REQ-FW-234 */
static int services_init(void *st)
{
    (void)st;
    return 1;
}

/* TRLC-LINKS: REQ-FW-234 */
static void services_param(void *st, uint32_t i, float v)
{
    services_state *s = (services_state *)st;
    if (i == 0u)
        s->service = (uint32_t)v;
    else
        s->times = (uint32_t)v;
}

/* Whether the engine took the call. */
/* TRLC-LINKS: REQ-FW-234 */
static uint32_t ask(const services_state *s)
{
    uint32_t words = 0;
    switch (s->service) {
    case ITEM: return mod_resource(2u, RES_IR, &words) != 0 && words != 0u;
    case NO_ITEM: return mod_resource(0u, RES_IR, &words) == 0;
    case EVENT: return (uint32_t)mod_emit_event(EV_NOTE_ON, s->payload, 4u);
    case METERS: mod_meters(s->meters, 4u); return 1u;
    case REPORT: return (uint32_t)engine_report(100u, s->payload, 1u);
    case LONG_REPORT: return (uint32_t)engine_report(100u, s->payload, LONGEST);
    default: return transport_phase(4.0f) < 1.0f;
    }
}

/* TRLC-LINKS: REQ-FW-234 */
static void services_process(void *st, float *const *in, float *const *out, uint32_t n)
{
    const services_state *s = (const services_state *)st;
    uint32_t i, taken = 0;
    (void)in;
    for (i = 0; i < s->times; i++)
        taken += ask(s);
    for (i = 0; i < n; i++)
        out[0][i] = (float)(int32_t)taken;
}

static const blk_param params[] = {{0.0f, (float)(SERVICES - 1), 0.0f, PF_INT},
                                   {0.0f, 8.0f, 0.0f, PF_INT}};
const blk_class module_class = {0u, 0u, 1u, 2u, params, sizeof(services_state),
                                services_init, services_param, services_process, 0, 0, 0};
