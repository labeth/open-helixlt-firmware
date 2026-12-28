/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Metronome (0 in -> 2 out): a click on every beat (4 transport steps) while the transport
 * plays, sample-accurate from the steps of the transport; the first beat of each bar is accented (higher
 * pitch, louder). The click is a decaying sine from a two-pole recursive oscillator
 * (y[n] = 2 cos(w) y[n-1] - y[n-2]).
 */
#include "engine.h"
#include "blocks.h"
#include "dsp.h"
#include "dmath.h"

typedef struct metro_st {
    uint32_t on, bpb;
    float level, accent;
    float y1, y2, c2, amp, dec;
    uint32_t active;
} metro_st;

static const blk_param metro_p[] = {
    {0.0f, 1.0f, 1.0f, PF_INT},          /* 0 on */
    {-60.0f, 6.0f, -6.0f, PF_SMOOTH},    /* 1 level dB */
    {1.0f, 16.0f, 4.0f, PF_INT},         /* 2 beats per bar */
    {0.0f, 12.0f, 6.0f, 0},              /* 3 accent dB */
};

/* TRLC-LINKS: REQ-FW-073 */
static void metro_param(void *st, uint32_t i, float v)
{
    metro_st *m = (metro_st *)st;
    switch (i) {
    case 0: m->on = v > 0.5f; break;
    case 1: m->level = dm_db2lin(v); break;
    case 2: m->bpb = (uint32_t)v; break;
    default: m->accent = dm_db2lin(v); break;
    }
}

/* TRLC-LINKS: REQ-FW-073 */
static void click(metro_st *m, uint32_t accent)
{
    float hz = accent ? 1500.0f : 1000.0f, w = DM_2PI * hz / DSP_FS_F;
    m->c2 = 2.0f * dm_cos(w);
    /* the first output sample is sin(w): the click is audible from the trigger sample on */
    m->y1 = 0.0f;
    m->y2 = -dm_sin(w);
    m->amp = accent ? m->accent : 1.0f;
    m->dec = dm_exp(-1.0f / (0.012f * DSP_FS_F));
    m->active = 1;
}

/* TRLC-LINKS: REQ-FW-073 */
static void metro_proc(void *st, float *const *in, float *const *out, uint32_t n)
{
    metro_st *m = (metro_st *)st;
    uint32_t i, k = 0, bpb = m->bpb ? m->bpb : 4u;
    float g = m->level, y;
    (void)in;
    for (i = 0; i < n; i++) {
        LOOP_MAX(4)
        while (k < g_clock.trig_n && g_clock.trig_off[k] == i) {
            uint32_t s = g_clock.trig_step[k];
            if (m->on && (s & 3u) == 0u)
                click(m, ((s >> 2) % bpb) == 0u);
            k++;
        }
        if (m->active) {
            y = m->c2 * m->y1 - m->y2;
            m->y2 = m->y1;
            m->y1 = y;
            y *= m->amp * g;
            m->amp *= m->dec;
            if (m->amp < 1e-4f)
                m->active = 0;
        } else {
            y = 0.0f;
        }
        out[0][i] = y;
        out[1][i] = y;
    }
}

/* TRLC-LINKS: REQ-FW-073 */
static void metro_reset(void *st) { ((metro_st *)st)->active = 0; }

const blk_class blk_metronome = {T_METRONOME, 0, 2, 4, metro_p, sizeof(metro_st), 0,
                                 metro_param, metro_proc, 0, metro_reset};
