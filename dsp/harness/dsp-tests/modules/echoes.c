/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Test module: has the FIR accelerator filter its input, and writes over a word of the channel before or
 * after it hands it over, as its first control says. Its outputs are what came back, and the sum of its second
 * input with the words behind the place for what comes back.
 * declare helix_class "utility";
 * declare author "open-helixlt";
 * declare license "GPL-3.0-or-later"; */
#include "block.h"

#define TAPS 32u
#define RING (2u * DSP_BLOCK)

/* The words of acc_ch that the ways change (HWR table 3-19). */
enum { TAPS_AT = 1, COEF_AT = 3, OUT_AT = 7, IN_AT = 8, LENGTH_AT = 9, FIRST_AT = 11, CONTROL_AT = 12 };

typedef struct {
    float coef[TAPS], ring[RING];
    float late[DSP_BLOCK], behind[DSP_BLOCK];
    acc_ch ch;
    uint32_t way, pos;
} echoes_state;

/* TRLC-LINKS: REQ-FW-055 */
static int echoes_init(void *st)
{
    echoes_state *s = (echoes_state *)st;
    s->coef[0] = 0.25f;
    s->coef[TAPS - 1u] = 0.5f;
    return 1;
}

/* TRLC-LINKS: REQ-FW-055 */
static void echoes_param(void *st, uint32_t i, float v)
{
    (void)i;
    ((echoes_state *)st)->way = (uint32_t)v;
}

/* The word that way 1, 2, .. changes, and its new value; `foreign` is memory of the engine. */
/* TRLC-LINKS: REQ-FW-055 */
static void spoil(uint32_t *t, uint32_t way, const float *foreign)
{
    uint32_t to = (uint32_t)(uintptr_t)foreign & 0x7FFFFu;
    switch (way) {
    case 1u: t[OUT_AT] = to; break;
    case 2u: t[OUT_AT] |= 0x80000000u; break;
    case 3u: t[COEF_AT] = to; break;
    case 4u: t[IN_AT] = t[FIRST_AT] = to; break;
    case 5u: t[TAPS_AT] = 0u; break;
    case 6u: t[TAPS_AT] = 0x7FFFFFu; break;
    case 7u: t[LENGTH_AT] = 0x7FFFFFu; break;
    case 8u: t[FIRST_AT] += RING; break;
    case 9u: t[CONTROL_AT] |= 0x00FFC000u; break; /* the largest window: more words out */
    default: break;
    }
}

/* TRLC-LINKS: REQ-FW-055 */
static void echoes_process(void *st, float *const *in, float *const *out, uint32_t n)
{
    echoes_state *s = (echoes_state *)st;
    uint32_t i, before = s->way < 10u ? s->way : 0u, after = s->way < 10u ? 0u : s->way - 10u;
    for (i = 0; i < n; i++) {
        s->ring[s->pos + i] = in[0][i];
        out[0][i] = s->late[i];
        out[1][i] = in[1][i] + s->behind[i];
    }
    acc_ch_set(&s->ch, s->coef, TAPS, s->ring, RING, s->pos, s->late);
    spoil(s->ch.tcb, before, in[1]);
    acc_add(&s->ch);
    spoil(s->ch.tcb, after, in[1]);
    s->pos = (s->pos + n) % RING;
}

static const blk_param params[] = {{0.0f, 19.0f, 0.0f, PF_INT}};
const blk_class module_class = {0u, 2u, 2u, 1u, params, sizeof(echoes_state),
                                echoes_init, echoes_param, echoes_process, 0, 0, 0};
