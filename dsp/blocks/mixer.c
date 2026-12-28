/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * The mixer's nodes: gain, stereo gain, pan, channel strip (with NF_ADD onto a bus),
 * stereo-to-mono. Parameter tables: proto/blocks.toml.
 */
#include "block.h"
#include "blocks.h"
#include "dmath.h"

/* Gain ramp over one block from g->cur to g->tgt (per-sample smoothing of levels). A new one has no level yet and
 * begins at its target: from 1 on, a volume of -60 dB would let the first block of a graph through. */
#define NEW (-1.0f)
typedef struct gramp { float cur, tgt; } gramp;

/* TRLC-LINKS: REQ-FW-001, REQ-FW-004 */
static void gr_apply(gramp *g, const float *x, float *y, uint32_t n)
{
    /* n is always DSP_BLOCK: a multiply instead of the (software) float division */
    float c = g->cur < 0.0f ? g->tgt : g->cur, d = (g->tgt - c) * (1.0f / (float)DSP_BLOCK);
    (void)n;
    uint32_t i;
    for (i = 0; i < n; i++) {
        y[i] = x[i] * c;
        c += d;
    }
    g->cur = g->tgt;
}

/* ---- gain (1 -> 1), gain2 (2 -> 2) ---- */

typedef struct { gramp g; } gain_st;

static const blk_param gain_p[] = {
    {-60.0f, 24.0f, 0.0f, PF_SMOOTH},  /* 0 gain dB */
};

/* TRLC-LINKS: REQ-FW-001 */
static int gain_init(void *s) { ((gain_st *)s)->g.cur = NEW; return 1; }
/* TRLC-LINKS: REQ-FW-001 */
static void gain_param(void *s, uint32_t i, float v) { (void)i; ((gain_st *)s)->g.tgt = dm_db2lin(v); }

/* TRLC-LINKS: REQ-FW-001 */
static void gain_proc(void *s, float *const *in, float *const *out, uint32_t n)
{
    gr_apply(&((gain_st *)s)->g, in[0], out[0], n);
}

/* TRLC-LINKS: REQ-FW-001 */
static void gain2_proc(void *s, float *const *in, float *const *out, uint32_t n)
{
    gain_st *g = (gain_st *)s;
    float c0 = g->g.cur;
    gr_apply(&g->g, in[0], out[0], n);
    g->g.cur = c0;
    gr_apply(&g->g, in[1], out[1], n);
}

const blk_class blk_gain = {T_GAIN, 1, 1, 1, gain_p, sizeof(gain_st), gain_init, gain_param, gain_proc, 0, 0};
const blk_class blk_gain2 = {T_GAIN2, 2, 2, 1, gain_p, sizeof(gain_st), gain_init, gain_param, gain2_proc, 0, 0};

/* ---- pan (1 -> 2) and strip (2 -> 2): constant-power pan law ---- */

typedef struct { gramp l, r; float level, pan, mute; uint32_t stereo; } pan_st;

static const blk_param pan_p[] = {
    {-60.0f, 12.0f, 0.0f, PF_SMOOTH},  /* 0 level dB */
    {-1.0f, 1.0f, 0.0f, PF_SMOOTH},    /* 1 pan */
    {0.0f, 1.0f, 0.0f, PF_INT},        /* 2 mute */
};

/* TRLC-LINKS: REQ-FW-004 */
static int pan_init(void *s) { ((pan_st *)s)->l.cur = ((pan_st *)s)->r.cur = NEW; return 1; }

/* TRLC-LINKS: REQ-FW-004 */
static void pan_param(void *s, uint32_t i, float v)
{
    pan_st *p = (pan_st *)s;
    float g, a;
    if (i == 0) p->level = v;
    else if (i == 1) p->pan = v;
    else p->mute = v;
    g = p->mute > 0.5f ? 0.0f : dm_db2lin(p->level);
    if (p->stereo) {
        /* balance: the far side is attenuated, centre keeps both at unity */
        p->l.tgt = g * (p->pan > 0.0f ? 1.0f - p->pan : 1.0f);
        p->r.tgt = g * (p->pan < 0.0f ? 1.0f + p->pan : 1.0f);
    } else {
        a = (p->pan + 1.0f) * 0.25f * DM_PI;
        p->l.tgt = g * dm_cos(a);
        p->r.tgt = g * dm_sin(a);
    }
}

/* TRLC-LINKS: REQ-FW-004 */
static int strip_init(void *s) { pan_st *p = (pan_st *)s; p->stereo = 1; p->l.cur = p->r.cur = NEW; return 1; }

/* TRLC-LINKS: REQ-FW-004 */
static void pan_proc(void *s, float *const *in, float *const *out, uint32_t n)
{
    pan_st *p = (pan_st *)s;
    gr_apply(&p->l, in[0], out[0], n);
    gr_apply(&p->r, in[0], out[1], n);
}

/* TRLC-LINKS: REQ-FW-004 */
static void strip_proc(void *s, float *const *in, float *const *out, uint32_t n)
{
    pan_st *p = (pan_st *)s;
    gr_apply(&p->l, in[0], out[0], n);
    gr_apply(&p->r, in[1], out[1], n);
}

const blk_class blk_pan = {T_PAN, 1, 2, 3, pan_p, sizeof(pan_st), pan_init, pan_param, pan_proc, 0, 0};
const blk_class blk_strip = {T_STRIP, 2, 2, 3, pan_p, sizeof(pan_st), strip_init, pan_param, strip_proc, 0, 0};

/* ---- mono (2 -> 1) ---- */

/* TRLC-LINKS: REQ-FW-004 */
static void mono_param(void *s, uint32_t i, float v) { (void)s; (void)i; (void)v; }
/* TRLC-LINKS: REQ-FW-004 */
static void mono_proc(void *s, float *const *in, float *const *out, uint32_t n)
{
    uint32_t i;
    (void)s;
    for (i = 0; i < n; i++)
        out[0][i] = 0.5f * (in[0][i] + in[1][i]);
}
const blk_class blk_mono = {T_MONO, 2, 1, 0, 0, 2, 0, mono_param, mono_proc, 0, 0};
