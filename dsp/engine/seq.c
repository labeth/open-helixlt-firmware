/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * The step sequencer: 16 patterns of up to 32 steps x 8 lanes with velocities 0..127, and a chain
 * that plays them in order and loops. Each lane plays a MIDI note on the nodes of the drum part, so
 * any drum module can be sequenced. It is clocked by the transport; each step is reported.
 */
#include "engine.h"
#include "proto.h"

#define PATTERNS   16u
#define STEPS      32u
#define LANES      8u
#define PAT_WORDS  (STEPS * LANES / 4u)
#define NO_STEP    0xFFFFFFFFu

typedef struct {
    uint32_t steps, lanes;
    uint32_t vel[PAT_WORDS]; /* four velocities a word, the lanes of a step together */
} pattern;

static struct {
    pattern pat[PATTERNS];
    uint32_t note[LANES];
    uint32_t chain[PATTERNS], chain_n, chain_pos;
    uint32_t cur;       /* the pattern that plays */
    uint32_t origin;    /* the transport step it began at */
    uint32_t next;      /* the transport step expected next */
} sq;

/* TRLC-LINKS: REQ-FW-213 */
void seq_reset(void)
{
    /* bass drum, snare, closed and open hi-hat, low and high tom, clap, percussion */
    static const uint32_t general_midi[LANES] = {36u, 38u, 42u, 46u, 45u, 50u, 39u, 37u};
    uint32_t i;
    mem_zero(&sq, (uint32_t)(sizeof(sq) / sizeof(uint32_t)));
    for (i = 0; i < LANES; i++)
        sq.note[i] = general_midi[i];
    for (i = 0; i < PATTERNS; i++)
        sq.pat[i].steps = STEPS / 2u;
    sq.next = NO_STEP;
}

/* TRLC-LINKS: REQ-FW-213 */
uint32_t seq_notes(const uint32_t *a, uint32_t n)
{
    uint32_t i;
    (void)n; /* (the dispatcher has checked that there are LANES) */
    for (i = 0; i < LANES; i++)
        sq.note[i] = a[i] & 127u;
    return ST_OK;
}

/* The pattern that plays has got `steps` steps: a place behind its new end goes back by whole
 * rounds, as if it had been that long from the start. At the end itself the round is over. */
/* TRLC-LINKS: REQ-FW-448 */
static void keep_grid(uint32_t steps)
{
    if (sq.next != NO_STEP && sq.next > sq.origin)
        sq.origin = sq.next - 1u - (sq.next - 1u - sq.origin) % steps;
}

/* pattern, steps, lanes, then the velocities packed four per word. */
/* TRLC-LINKS: REQ-FW-213, REQ-FW-448 */
uint32_t seq_pattern(const uint32_t *a, uint32_t n)
{
    pattern *p;
    uint32_t words;
    if (n < 3u || a[0] >= PATTERNS || a[1] - 1u >= STEPS || a[2] - 1u >= LANES)
        return ST_BAD_ARG;
    words = (a[1] * a[2] + 3u) / 4u;
    if (n - 3u < words)
        return ST_BAD_ARG;
    p = &sq.pat[a[0]];
    p->steps = a[1];
    p->lanes = a[2];
    mem_copy(p->vel, a + 3, words);
    if (a[0] == sq.cur)
        keep_grid(a[1]);
    return ST_OK;
}

/* n, then the patterns to play in turn. */
/* TRLC-LINKS: REQ-FW-213 */
uint32_t seq_chain(const uint32_t *a, uint32_t n)
{
    uint32_t i;
    if (n < 1u || a[0] > PATTERNS || a[0] > n - 1u)
        return ST_BAD_ARG;
    for (i = 0; i < a[0]; i++)
        if (a[1u + i] >= PATTERNS)
            return ST_BAD_ARG;
    mem_copy(sq.chain, a + 1, a[0]);
    sq.chain_n = a[0];
    sq.next = NO_STEP;
    return ST_OK;
}

/* The step of the pattern for transport step s; the chain moves on at the end of a pattern. */
/* TRLC-LINKS: REQ-FW-213 */
static uint32_t position(uint32_t s)
{
    if (s != sq.next) { /* a start or a jump: the first pattern, on its own grid */
        sq.chain_pos = 0;
        sq.cur = sq.chain[0];
        sq.origin = s - s % sq.pat[sq.cur].steps;
    }
    sq.next = s + 1u;
    if (s - sq.origin >= sq.pat[sq.cur].steps) {
        sq.origin = s;
        sq.chain_pos = sq.chain_pos + 1u < sq.chain_n ? sq.chain_pos + 1u : 0u;
        sq.cur = sq.chain[sq.chain_pos];
    }
    return s - sq.origin;
}

/* TRLC-LINKS: REQ-FW-213 */
static void play_step(uint32_t s, int sound)
{
    uint32_t pos = dm_umin(position(s), STEPS - 1u), lane, at, vel, m[3], ev[2];
    const pattern *p = &sq.pat[dm_umin(sq.cur, PATTERNS - 1u)];
    const uint32_t lanes = dm_umin(p->lanes, LANES);
    for (lane = 0; sound && lane < lanes; lane++) {
        at = pos * lanes + lane;
        vel = (p->vel[at / 4u] >> (8u * (at % 4u))) & 127u;
        if (vel == 0u)
            continue;
        ev[0] = sq.note[lane];
        ev[1] = f2u((float)vel * (1.0f / 127.0f));
        graph_part_event(PART_DRUMS, EV_NOTE_ON, ev, 2);
    }
    m[0] = pos;
    m[1] = sq.cur;
    m[2] = s;
    (void)engine_report(MSG_STEP, m, 3);
}

/* Plays the steps that start in this block. */
/* TRLC-LINKS: REQ-FW-213 */
void seq_block(int sound)
{
    uint32_t k;
    if (!g_clock.playing || sq.chain_n == 0u) {
        sq.next = NO_STEP;
        return;
    }
    for (k = 0; k < g_clock.trig_n; k++)
        play_step(g_clock.trig_step[k], sound);
}
