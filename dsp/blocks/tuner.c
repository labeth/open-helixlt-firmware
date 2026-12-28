/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Tuner (1 in, 0 out): pitch detection reported to the host (MSG_TUNER), 30 Hz (5-string
 * bass low B, 30.9 Hz) to 1.4 kHz, and optionally the DSP's outputs muted while it runs.
 *
 * The input is low-passed (two biquads at 2 kHz, 4th-order Butterworth) and decimated by 8
 * to 6 kHz. Every analysis takes a snapshot of the last 512 decimated samples and computes the
 * YIN cumulative mean normalised difference (de Cheveigne & Kawahara, "YIN, a fundamental
 * frequency estimator for speech and music", JASA 2002) for lags 1..210 (down to 28.6 Hz), a
 * few lags per block so the cost is spread evenly; the first dip below the threshold gives the
 * period, and the octave check below guards against period doubling. The period is then
 * refined where the lag grid is finest relative to it: for periods under 512 samples at 48 kHz
 * (above 94 Hz), on the difference function of the full-rate (low-passed) signal at the
 * largest multiple of the period under 510 samples, otherwise on the largest multiple inside
 * the decimated lag range; a parabola through the three lags around the dip gives the
 * fractional lag. Reports: Hz, cents from the nearest note (reference A4 parameter), note
 * number, confidence = 1 - d'(tau), and the smoothed Hz and cents (median of the last 5
 * readings of the same note).
 */
#include "block.h"
#include "blocks.h"
#include "dmath.h"
#include "engine.h"
#include "filt.h"
#include "proto.h"

#define TU_DEC     8u
#define TU_FS      (DSP_FS_F / (float)TU_DEC)
#define TU_N       512u
#define TU_W       256u
#define TU_TMIN    3u      /* 2 kHz at 6 kHz */
#define TU_TMAX    210u    /* 28.6 Hz */
#define TU_PER_BLK 4u
#define TU_THRESH  0.15f
#define FR_N       1024u   /* full-rate ring */
#define FR_W       512u    /* full-rate difference window */
#define FR_LMAX    (FR_N - FR_W - 3u)
#define FR_LMIN    23.5f   /* a shorter period is out of the range: no pitch */
#define SILENT     1e-4f   /* level under which nothing is played */
#define STROKE     3.0f    /* a stroke is so many times the mean level before it, */
#define OVER_HUM   2.0f    /* and is over when it is less than so many times that, */
#define FADED      0.003f  /* or this part of its peak */
#define CLEAR_HUM  10.0f   /* under so many times the hum only the note goes on that the string had above it: */
#define SAME_NOTE  0.012f  /* from one report to the next, within this part of its frequency: 20 cents */
#define NEAR_HUM   0.0087f /* 15 cents. An open string of a guitar or a bass is 21 or more from any hum, */
#define HUM_TONES  5.0f    /* which has its pitch at the mains or at one of the overtones up to this one */
#define LOUDEST    1e6f    /* above it, or if it is no number, a level is started anew */
#define OPENING    150u    /* blocks until the mean level is known: 0.1 s */
#define TONE_N     448u    /* samples of the snapshot that a tone is looked for in, */
#define TONE_SHIFT (TU_N - TONE_N) /* and those from the first such window to the second */
#define TONES      7u      /* the frequency found and its overtones, each in two windows */
#define IN_A_ROW   3u      /* so many of them that sound one after the other are of one string */
#define TONE_MAX   400.0f  /* Hz. A higher frequency is not checked: two open strings have none in common there */
#define TONE_SHARE 0.003f  /* of the power: a tone this strong is there, */
#define LOW        40.0f   /* Hz. Under it the overtones lie so near that each disturbs the next: */
#define FAINT      0.001f  /* there a trace of the first tone counts together with the second */
#define TONE_HZ    2.0f    /* if it lies so near where it should, */
#define TONE_PART  0.015f  /* or within this part of its frequency */
#define PARTS      4u      /* steps of the search for a shorter period: power, a third, a half */
#define PART_DEPTH 0.02f   /* of the power: a dip this deep at a part of the period is the period */

/* The level of the input, and what of it is a string. */
typedef struct {
    float now, mean;   /* over 20 ms, and over a third of a second */
    float hum;         /* the mean before the stroke */
    float peak;        /* of the stroke */
    float named;       /* its last frequency, 0: none */
    uint32_t blocks;   /* since the tuner was opened, up to OPENING */
    uint32_t struck;   /* there was a stroke since then */
    uint32_t over;     /* it has faded: what is left is hum and noise */
} stroke;

typedef struct {
    float ref, enabled, period_ms, mute;
    biquad lp[2];
    uint32_t dec;
    float ring[TU_N];
    uint32_t wpos;
    float fr[FR_N];
    uint32_t fpos;
    float snap[TU_N];
    float dn[TU_TMAX + 2]; /* the normalised difference of each lag */
    float sum;             /* of the differences so far */
    uint32_t tau;          /* next lag to compute, TU_TMAX + 2 when all are; 0 = idle */
    uint32_t part;         /* full-rate refinement running: of PARTS, still to do, 1 = done; else 0 */
    uint32_t refine;       /* its multiple done so far */
    uint32_t rtop;         /* largest multiple of the period under FR_LMAX; 0 = the period is longer */
    float power;           /* sum of the squares in the full-rate ring */
    float per, conf;       /* period (full-rate samples) being refined, its confidence */
    uint32_t tone;         /* step of the check whether the frequency found is one that sounds, 0 = none */
    uint32_t row;          /* tones that sound one after the other, up to the last one */
    float hz;              /* that frequency */
    float sums[2][2];      /* of the two windows against the tone: real and imaginary part */
    float share;           /* of the tone in the power */
    float hist[5];         /* the last reports' Hz for the smoothed value (same note) */
    uint32_t nhist, hpos;
    int32_t hnote;
    uint32_t since;        /* blocks since the last analysis started */
    stroke level;
} tuner_st;

static const blk_param tuner_p[] = {
    {400.0f, 480.0f, 440.0f, 0},     /* 0 reference A4 Hz */
    {0.0f, 1.0f, 0.0f, PF_INT},       /* 1 enabled */
    {20.0f, 1000.0f, 50.0f, 0},       /* 2 report period ms */
    {0.0f, 1.0f, 0.0f, PF_INT},       /* 3 mute the DSP's outputs while enabled */
};

/* TRLC-LINKS: REQ-FW-071 */
static void tuner_apply_mute(tuner_st *t)
{
    engine_mute(t->enabled >= 0.5f && t->mute >= 0.5f);
}

/* TRLC-LINKS: REQ-FW-070 */
static int tuner_init(void *s)
{
    tuner_st *t = (tuner_st *)s;
    bq_lowpass(&t->lp[0], 2000.0f, 0.5412f);
    bq_lowpass(&t->lp[1], 2000.0f, 1.3066f);
    t->hnote = -1;
    return 1;
}

/* (what sounded before says nothing about the strokes to come) */
/* TRLC-LINKS: REQ-FW-070 */
static void tuner_enable(tuner_st *t, float on)
{
    static const stroke none;
    if (t->enabled < 0.5f)
        t->level = none;
    t->enabled = on;
}

/* TRLC-LINKS: REQ-FW-070 */
static void tuner_param(void *s, uint32_t i, float v)
{
    tuner_st *t = (tuner_st *)s;
    if (i == 0) t->ref = v;
    else if (i == 1) tuner_enable(t, v);
    else if (i == 2) t->period_ms = v;
    else t->mute = v;
    if (i == 1 || i == 3)
        tuner_apply_mute(t);
}

/* COMMAND 1 enable(0/1) [period_ms [mute(0/1)]] */
/* TRLC-LINKS: REQ-FW-070, REQ-FW-071 */
static void tuner_event(void *s, uint32_t kind, const uint32_t *a, uint32_t n)
{
    tuner_st *t = (tuner_st *)s;
    if (kind == EV_COMMAND && n >= 1 && a[0] == TUNER_ENABLE) {
        tuner_enable(t, n >= 2 && a[1] ? 1.0f : 0.0f);
        if (n >= 3 && a[2] >= 20u)
            t->period_ms = (float)a[2];
        if (n >= 4)
            t->mute = a[3] ? 1.0f : 0.0f;
        tuner_apply_mute(t);
    }
}

/* Sum of (a[i] - b[i])^2: the difference function's inner loop. C on the SHARC too: sharc-cc
 * -O2 pipelines it at about 3 cycles per sample, where a one-operation-per-instruction kernel
 * needs about 7. Not inlined: its loop bound is a timing fact of its own (board/wcet.annot). */
/* TRLC-LINKS: REQ-FW-070 */
static DSP_NOINLINE float tu_sqdiff(const float *a, const float *b, uint32_t n)
{
    float acc = 0.0f, x;
    uint32_t j;
    for (j = 0; j < n; j++) {
        x = a[j] - b[j];
        acc += x * x;
    }
    return acc;
}

/* Sum of the squares. */
/* TRLC-LINKS: REQ-FW-070 */
static DSP_NOINLINE float tu_power(const float *x, uint32_t n)
{
    float acc = 0.0f;
    uint32_t i;
    for (i = 0; i < n; i++)
        acc += x[i] * x[i];
    return acc;
}

/* Where the parabola through three neighbours has its vertex, from the middle one. That is within one step
 * at a dip; anywhere else the vertex can lie far away, and a period made with it would be negative. */
/* TRLC-LINKS: REQ-FW-070 */
static DSP_NOINLINE float parab(float a, float b, float c)
{
    float den = a - 2.0f * b + c;
    return den > 1e-12f ? dm_clamp(0.5f * (a - c) / den, -1.0f, 1.0f) : 0.0f;
}

/* Squared difference of the full-rate ring at lag L over FR_W samples ending now, in
 * pieces where neither index wraps. */
/* TRLC-LINKS: REQ-FW-070 */
static DSP_NOINLINE float fr_diff(const tuner_st *t, uint32_t L)
{
    uint32_t p = (t->fpos + FR_N - FR_W - L) & (FR_N - 1u), q, left = FR_W, run;
    float acc = 0.0f;
    q = (p + L) & (FR_N - 1u);
    LOOP_MAX(3)
    while (left) {
        run = FR_N - p;
        if (FR_N - q < run)
            run = FR_N - q;
        if (left < run)
            run = left;
        acc += tu_sqdiff(&t->fr[q], &t->fr[p], run);
        p = (p + run) & (FR_N - 1u);
        q = (q + run) & (FR_N - 1u);
        left -= run;
    }
    return acc;
}

/* Value at the vertex of the parabola through the dip at k (the dip between lags); if there is none, the
 * parabola would go far below what is there. */
/* TRLC-LINKS: REQ-FW-070 */
static DSP_NOINLINE float dip_depth(const float *dn, uint32_t k)
{
    float a = dn[k - 1u], b = dn[k], c = dn[k + 1u], den = a - 2.0f * b + c;
    return den > 1e-12f && b <= a && b <= c ? b - (a - c) * (a - c) / (8.0f * den) : b;
}

/* One refinement step: the dip near lag per * mult (searched +-2 lags), as a period; its depth. */
/* TRLC-LINKS: REQ-FW-070 */
static DSP_NOINLINE float refine_at(const tuner_st *t, float *per, uint32_t mult)
{
    uint32_t k0 = (uint32_t)(*per * (float)mult + 0.5f), kb, k;
    float d[5];
    if (k0 < 4u || k0 + 3u > FR_N - FR_W)
        return t->power;
    for (k = 0; k < 5u; k++)
        d[k] = fr_diff(t, k0 - 2u + k);
    kb = 1u;
    for (k = 2u; k < 4u; k++)
        if (d[k] < d[kb])
            kb = k;
    *per = ((float)(k0 - 2u + kb) + parab(d[kb - 1u], d[kb], d[kb + 1u])) / (float)mult;
    return dip_depth(d, kb);
}

/* Median of the last (up to 5) readings of the same note. */
/* TRLC-LINKS: REQ-FW-070 */
static float smooth(tuner_st *t, float hz, int32_t note)
{
    float v[5], x;
    uint32_t i, j, n;
    if (note != t->hnote || t->nhist > 5u || t->hpos > 4u) {
        t->hnote = note;
        t->nhist = 0;
        t->hpos = 0;
    }
    t->hist[t->hpos] = hz;
    t->hpos = t->hpos + 1u == 5u ? 0u : t->hpos + 1u;
    if (t->nhist < 5u)
        t->nhist++;
    n = t->nhist;
    LOOP_MAX(5)
    for (i = 0; i < n; i++) {
        x = t->hist[i];
        LOOP_MAX(4)
        for (j = i; j > 0 && v[j - 1u] > x; j--)
            v[j] = v[j - 1u];
        v[j] = x;
    }
    return (n & 1u) ? v[n / 2u] : 0.5f * (v[n / 2u - 1u] + v[n / 2u]);
}

/* TRLC-LINKS: REQ-FW-070 */
static int near_tone(float times)
{
    float k = dm_floor(times + 0.5f);
    return k >= 1.0f && k <= HUM_TONES && dm_fabs(times - k) < NEAR_HUM * k;
}

/* Before the first stroke nothing says what is hum: a string that rang before the tuner was opened is named, but
 * not at a frequency that hum has. */
/* TRLC-LINKS: REQ-FW-070 */
static int like_hum(const stroke *s, float hz)
{
    return !s->struck && (near_tone(hz * (1.0f / 50.0f)) || near_tone(hz * (1.0f / 60.0f)));
}

/* The frequency found, 0 when it may be that of the hum of the mains or of a note that hum and string have in
 * common: the tuner is as sure of these as of the string. A string that is clear of the hum is believed; from there
 * until it is over, only what agrees with the last report. (Not with the last clear one: a peg may be turning.) */
/* TRLC-LINKS: REQ-FW-070 */
static float believed(stroke *s, float hz)
{
    uint32_t clear = s->now >= CLEAR_HUM * s->hum;
    if (like_hum(s, hz))
        return 0.0f;
    if (!clear && !(dm_fabs(hz - s->named) < SAME_NOTE * s->named))
        return 0.0f;
    s->named = hz;
    return hz;
}

/* TUNER report: Hz, cents, note, confidence, then the smoothed Hz and cents (median of the
 * last 5 readings of the same note: steadier on strings whose partials beat). */
/* TRLC-LINKS: REQ-FW-070 */
static void report(tuner_st *t, float hz, float conf)
{
    uint32_t m[6];
    hz = believed(&t->level, hz);
    if (hz > 0.0f) {
        float note = 69.0f + 12.0f * dm_log2(hz / t->ref), sh, sn;
        int32_t ni = dm_ifloor(note + 0.5f);
        sh = smooth(t, hz, ni);
        sn = 69.0f + 12.0f * dm_log2(sh / t->ref);
        m[0] = f2u(hz);
        m[1] = f2u(100.0f * (note - (float)ni));
        m[2] = (uint32_t)ni;
        m[3] = f2u(dm_clamp(conf, 0.0f, 1.0f));
        m[4] = f2u(sh);
        m[5] = f2u(100.0f * (sn - (float)ni));
    } else {
        t->hnote = -1;
        m[0] = m[1] = m[4] = m[5] = f2u(0.0f);
        m[2] = 0;
        m[3] = f2u(0.0f);
    }
    engine_report(MSG_TUNER, m, 6);
}

/* One window of the snapshot against tone k of the frequency found: the sum, whose phase counts from the start of
 * the snapshot, and the tone's share of the power, half of it from each window. Weighted with a Hann window. */
/* TRLC-LINKS: REQ-FW-473 */
static DSP_NOINLINE void tone_sum(tuner_st *t, uint32_t window, float k)
{
    const float *x = &t->snap[window * TONE_SHIFT];
    float w = DM_2PI / TU_FS * k * t->hz, start = w * (float)(window * TONE_SHIFT);
    float c = dm_cos(start), s = dm_sin(start), cw = dm_cos(w), sw = dm_sin(w), c1;
    float h = 1.0f, hs = 0.0f, ch = dm_cos(DM_2PI / (float)TONE_N), sh = dm_sin(DM_2PI / (float)TONE_N), h1;
    float re = 0.0f, im = 0.0f, power = 0.0f, v;
    uint32_t i;
    for (i = 0; i < TONE_N; i++) {
        v = x[i] * (0.5f - 0.5f * h);
        re += v * c;
        im += v * s;
        power += v * v;
        c1 = c * cw - s * sw;
        s = s * cw + c * sw;
        c = c1;
        h1 = h * ch - hs * sh;
        hs = hs * ch + h * sh;
        h = h1;
    }
    t->sums[window][0] = re;
    t->sums[window][1] = im;
    t->share += power > 0.0f ? 1.5f / (float)TONE_N * (re * re + im * im) / power : 0.0f;
}

/* Whether tone k sounds, and where it should: from one window to the next its phase turns by no more than the
 * tolerance allows. (A window also hears tones 20 Hz away; their phase turns faster.) */
/* TRLC-LINKS: REQ-FW-473 */
static int tone_sounds(const tuner_st *t, float k)
{
    const float *a = t->sums[0], *b = t->sums[1];
    float along = b[0] * a[0] + b[1] * a[1], across = b[1] * a[0] - b[0] * a[1];
    float off = dm_max(TONE_HZ, TONE_PART * k * t->hz) * (DM_2PI / TU_FS * (float)TONE_SHIFT);
    return t->share >= TONE_SHARE && dm_fabs(across) < off * along;
}

/* Two strings together repeat with a period that they have in common: a tone below both, which nobody plays and
 * which does not sound. So the frequency found is named only if it sounds itself, its second and third tone do, or
 * three others in a row: some strings hardly have a fundamental. Of two strings no three in a row sound, unless
 * one of them is the second tone: each has at most every third. (Two do up to the second if the first is faint.) */
/* TRLC-LINKS: REQ-FW-473 */
static uint32_t in_a_row(uint32_t k)
{
    if (k == 1u)
        return 1u;
    return k <= 3u ? 2u : IN_A_ROW;
}

/* The row of tones after tone k, which is there or not. A trace of the first is no tone, but the row can begin. */
/* TRLC-LINKS: REQ-FW-473 */
static uint32_t row_with(const tuner_st *t, uint32_t k, int here)
{
    if (here)
        return t->row + 1u;
    return k == 1u && t->hz < LOW && t->share >= FAINT;
}

/* One window a block. */
/* TRLC-LINKS: REQ-FW-473 */
static void tone_step(tuner_st *t)
{
    uint32_t step = t->tone - 1u, window = step & 1u, k = step / 2u + 1u;
    int here, sounds;
    if (window == 0u)
        t->share = 0.0f;
    tone_sum(t, window, (float)k);
    t->tone++;
    if (window == 0u)
        return;
    here = tone_sounds(t, (float)k);
    t->row = row_with(t, k, here);
    sounds = here && t->row >= in_a_row(k);
    if (!sounds && t->row + TONES - k >= IN_A_ROW)
        return;
    t->tone = 0;
    report(t, sounds ? t->hz : 0.0f, t->conf);
}

/* The analysis has found a frequency. */
/* TRLC-LINKS: REQ-FW-473 */
static void found(tuner_st *t, float hz)
{
    t->hz = hz;
    t->row = 0;
    if (hz > TONE_MAX)
        report(t, hz, t->conf);
    else
        t->tone = 1u;
}

/* The next few lags of the difference function, each divided by the mean of those up to it (so
 * the sum needs no pass of its own). */
/* TRLC-LINKS: REQ-FW-070 */
static void analyse_step(tuner_st *t)
{
    const float *a = &t->snap[TU_N - TU_W - TU_TMAX - 2u];
    uint32_t k, end = dm_umin(t->tau + TU_PER_BLK, TU_TMAX + 2u);
    float d;
    LOOP_MAX(4)
    for (k = t->tau; k < end; k++) {
        d = tu_sqdiff(a, a + k, TU_W);
        t->sum += d;
        t->dn[k] = t->sum > 0.0f ? d * (float)k * (1.0f / t->sum) : 1.0f;
    }
    t->tau = end;
}

/* The lowest of the lags from lo to hi. */
/* TRLC-LINKS: REQ-FW-070 */
static uint32_t lowest(const float *dn, uint32_t lo, uint32_t hi)
{
    uint32_t k, best = lo;
    LOOP_MAX(208)
    for (k = lo + 1u; k <= hi; k++)
        if (dn[k] < dn[best])
            best = k;
    return best;
}

/* The bottom of the first dip under the threshold, or the lowest lag of all. */
/* TRLC-LINKS: REQ-FW-070 */
static uint32_t first_dip(const float *dn)
{
    uint32_t k = TU_TMIN;
    LOOP_MAX(208)
    while (k <= TU_TMAX && dn[k] >= TU_THRESH)
        k++;
    if (k > TU_TMAX)
        return lowest(dn, TU_TMIN, TU_TMAX);
    LOOP_MAX(207)
    while (k < TU_TMAX && dn[k + 1u] < dn[k])
        k++;
    return k;
}

/* Octave (and twelfth) check: with a weak fundamental and a strong 2nd or 3rd harmonic the first
 * dip under the threshold is at a fraction of the period; the true period has a clearly deeper
 * dip at a multiple of it. Only below 750 Hz, lag 8 at 6 kHz: shorter dips are too coarsely
 * sampled to compare, and there the fundamental of a string is strong. */
/* TRLC-LINKS: REQ-FW-070 */
static uint32_t whole_period(const float *dn, uint32_t dip)
{
    uint32_t m, k;
    float depth;
    if (dip < 8u || dip >= TU_TMAX)
        return dip;
    depth = dip_depth(dn, dip);
    if (depth <= 0.02f)
        return dip;
    LOOP_MAX(2)
    for (m = 2u; m <= 3u && dip * m + 2u <= TU_TMAX; m++) {
        k = lowest(dn, dip * m - 2u, dip * m + 2u);
        if (dip_depth(dn, k) < 0.5f * depth)
            return k;
    }
    return dip;
}

/* The dip at a lag with its fraction, from the parabola through its neighbours. */
/* TRLC-LINKS: REQ-FW-070 */
static float exact_lag(const float *dn, uint32_t k)
{
    return (float)k + parab(dn[k - 1u], dn[k], dn[k + 1u]);
}

/* The dips repeat at multiples of the period with the same absolute error: the period from the
 * largest multiple inside the lag range. */
/* TRLC-LINKS: REQ-FW-070 */
static float from_multiple(const float *dn, float per)
{
    uint32_t k, mult = (uint32_t)((float)(TU_TMAX - 2u) / per);
    if (mult <= 1u)
        return per;
    k = (uint32_t)(per * (float)mult + 0.5f);
    return exact_lag(dn, lowest(dn, k - 2u, k + 2u)) / (float)mult;
}

/* TRLC-LINKS: REQ-FW-070 */
static int in_hum(const stroke *s)
{
    return s->struck && s->now < OVER_HUM * s->hum;
}

/* TRLC-LINKS: REQ-FW-070 */
static int string_sounds(const stroke *s)
{
    return s->now >= SILENT && !s->over && !in_hum(s);
}

/* TRLC-LINKS: REQ-FW-070 */
static void set_period(tuner_st *t, float per)
{
    t->per = per;
    t->rtop = (uint32_t)((float)FR_LMAX / per);
}

/* All lags are there: the period, refined from the next block on. */
/* TRLC-LINKS: REQ-FW-070 */
static void find_period(tuner_st *t)
{
    const float *dn = t->dn;
    uint32_t dip = whole_period(dn, first_dip(dn));
    t->tau = 0;
    if (dip >= TU_TMAX || !string_sounds(&t->level)) {
        report(t, 0.0f, 0.0f);
        return;
    }
    t->conf = 1.0f - dn[dip];
    set_period(t, exact_lag(dn, dip) * (float)TU_DEC);
    t->part = PARTS;
    t->refine = 0;
}

/* A short period that falls between two lags of the coarse search looks worse there than its double or
 * triple. At the full rate it does not: is the period really a third or a half? */
/* TRLC-LINKS: REQ-FW-070 */
static void part_step(tuner_st *t)
{
    float per;
    if (t->part == PARTS) {
        t->power = tu_power(t->fr, FR_N);
    } else {
        per = t->per / (float)t->part;
        if (refine_at(t, &per, 1u) < PART_DEPTH * t->power)
            set_period(t, per);
    }
    t->part--;
}

/* A period that fits into the full-rate ring: at growing multiples, each step's error times the next factor
 * staying well inside the +-2 lag search. The block after the largest one reports: a step takes most of what a
 * block may, and a report some hundred cycles. */
/* TRLC-LINKS: REQ-FW-070 */
static void multiple_step(tuner_st *t)
{
    if (t->refine >= t->rtop) {
        t->part = 0;
        if (t->per < FR_LMIN)
            report(t, 0.0f, 0.0f);
        else
            found(t, DSP_FS_F / t->per);
        return;
    }
    t->refine = dm_umin(t->refine * 4u, t->rtop);
    (void)refine_at(t, &t->per, t->refine);
}

/* A longer one, from the lags of the coarse search. */
/* TRLC-LINKS: REQ-FW-070 */
static void long_period(tuner_st *t)
{
    t->part = 0;
    found(t, TU_FS / from_multiple(t->dn, t->per / (float)TU_DEC));
}

/* One block's share of the refinement: first at the period itself (the coarse error is under a lag), then at
 * parts of it, which are short enough for the full rate even if the period is not, then at multiples. */
/* TRLC-LINKS: REQ-FW-070 */
static void refine_step(tuner_st *t)
{
    if (t->refine == 0u) {
        (void)refine_at(t, &t->per, 1u);
        t->refine = 1u;
    } else if (t->part > 1u) {
        part_step(t);
    } else if (t->rtop) {
        multiple_step(t);
    } else {
        long_period(t);
    }
}

/* A new analysis: the last samples, once the report period is over. */
/* TRLC-LINKS: REQ-FW-070 */
static void start_analysis(tuner_st *t)
{
    uint32_t first = TU_N - t->wpos;
    if ((float)t->since * ((float)DSP_BLOCK * 1000.0f / DSP_FS_F) < t->period_ms)
        return;
    t->since = 0;
    mem_copy(t->snap, &t->ring[t->wpos], first);
    mem_copy(&t->snap[first], t->ring, t->wpos);
    t->sum = 0.0f;
    t->tau = 1;
}

/* A block's share of the analysis: one step of one of its stages. */
/* TRLC-LINKS: REQ-FW-070 */
static void analysis(tuner_st *t)
{
    if (t->tone)
        tone_step(t);
    else if (t->part)
        refine_step(t);
    else if (t->tau == 0u)
        start_analysis(t);
    else if (t->tau <= TU_TMAX + 1u)
        analyse_step(t);
    else
        find_period(t);
}

/* TRLC-LINKS: REQ-FW-070 */
static void stroke_begins(stroke *s)
{
    if (s->over || !s->struck || s->mean < s->hum) /* (else an older note may still sound) */
        s->hum = s->mean;
    s->struck = 1u;
    s->peak = 0.0f;
    s->over = 0;
}

/* When a string has faded, what is left is hum and noise. */
/* TRLC-LINKS: REQ-FW-070 */
static void follow_stroke(stroke *s)
{
    uint32_t rises = s->now > STROKE * s->mean;
    if (s->blocks < OPENING) {
        s->blocks++;
        s->mean = s->now;
        return;
    }
    if (rises)
        stroke_begins(s);
    s->peak = s->now > s->peak ? s->now : s->peak;
    /* (a string that was stopped may be struck again at once) */
    s->mean += (s->over && s->now < s->mean ? 0.01f : 0.002f) * (s->now - s->mean);
    if (!s->over && !rises && (s->now < FADED * s->peak || in_hum(s))) {
        s->over = 1u;
        s->mean = s->now;
    }
}

/* Its memory lies beside that of sounds: whatever an overrun left in the places, they are inside. */
/* TRLC-LINKS: REQ-FW-070, REQ-FW-055 */
static void keep_inside(tuner_st *t)
{
    static const stroke none;
    t->fpos &= FR_N - 1u;
    t->wpos &= TU_N - 1u;
    t->part = dm_umin(t->part, PARTS);
    if (t->tone > 2u * TONES || !(t->hz > 0.0f && t->hz <= TONE_MAX))
        t->tone = 0;
    if (!(dm_fabs(t->level.now) < LOUDEST && dm_fabs(t->level.mean) < LOUDEST))
        t->level = none;
    if (t->rtop > FR_LMAX || !(t->per >= 1.0f && t->per <= (float)(TU_TMAX * TU_DEC)))
        t->part = 0;
}

/* TRLC-LINKS: REQ-FW-070 */
static void tuner_proc(void *s, float *const *in, float *const *out, uint32_t n)
{
    tuner_st *t = (tuner_st *)s;
    float tmp[DSP_BLOCK];
    uint32_t i;
    (void)out;
    if (t->enabled < 0.5f)
        return;
    keep_inside(t);
    bq_block(&t->lp[0], in[0], tmp, n);
    bq_block(&t->lp[1], tmp, tmp, n);
    for (i = 0; i < n; i++) {
        float a = dm_fabs(tmp[i]);
        t->level.now += 0.001f * (a - t->level.now);
        t->fr[t->fpos] = tmp[i];
        t->fpos = (t->fpos + 1u) & (FR_N - 1u);
        if (++t->dec >= TU_DEC) {
            t->dec = 0;
            t->ring[t->wpos] = tmp[i];
            t->wpos = (t->wpos + 1u) & (TU_N - 1u);
        }
    }
    t->since++;
    follow_stroke(&t->level);
    analysis(t);
}

/* TRLC-LINKS: REQ-FW-070 */
static void tuner_reset(void *s)
{
    tuner_st *t = (tuner_st *)s;
    t->tau = 0;
    t->part = 0;
    t->refine = 0;
    bq_reset(&t->lp[0]);
    bq_reset(&t->lp[1]);
}

const blk_class blk_tuner = {T_TUNER, 1, 0, 4, tuner_p, sizeof(tuner_st), tuner_init,
                             tuner_param, tuner_proc, tuner_event, tuner_reset};
