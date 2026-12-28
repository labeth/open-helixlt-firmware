/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Test module: an echo that writes over its own memory, in the way that its first control names: a word of
 * its class, the address of its buffer, or the address of its output; or over the tempo that the engine shows it. With SHOW it gives out 1 when what it
 * wrote is there, else 0.
 * declare helix_class "utility";
 * declare author "open-helixlt";
 * declare license "GPL-3.0-or-later"; */
#include "block.h"

#define LINE  256u
#define HOT   32u
#define SHOW  50u
#define AWAY  0x80000000u /* no memory lies there */
#define WAYS  16u
#define SLOT  16u /* the ways that are no word of the class */
#define OUT   17u
#define TEMPO 18u

typedef struct {
    float line[LINE];
    float *hot; /* full of 0.5 */
    float gain, bpm;
    uint32_t at, show, lost, tempo;
} spoils_state;

extern const blk_class module_class;

/* The words of blk_class and what is written there, by the number of the way; 0 writes nothing. */
static const uint32_t ways[WAYS][2] = {{0u, 0u},    {1u, 0u},   {1u, 99u},  {2u, 0u},        {2u, 99u},  {3u, 0u},
                                       {3u, 40u},   {4u, AWAY}, {5u, 1u},   {5u, 0x100000u}, {6u, AWAY}, {7u, AWAY},
                                       {8u, AWAY},  {9u, AWAY}, {10u, AWAY}, {11u, AWAY}};
static uint32_t done; /* the way */

/* TRLC-LINKS: REQ-FW-055 */
static void spoil(spoils_state *s, uint32_t way)
{
    volatile uint32_t *class_words = (volatile uint32_t *)(uintptr_t)&module_class;
    done = way;
    if (way == SLOT)
        s->hot = s->line; /* silent so far */
    else if (way == OUT)
        s->lost = 1u;
    else if (way == TEMPO)
        s->tempo = 1u;
    else if (way < WAYS)
        class_words[ways[way][0]] = ways[way][1];
}

/* TRLC-LINKS: REQ-FW-055 */
static float shown(void)
{
    volatile const uint32_t *class_words = (volatile const uint32_t *)(uintptr_t)&module_class;
    uint32_t way = done;
    return way > 0u && way < WAYS && class_words[ways[way][0]] == ways[way][1] ? 1.0f : 0.0f;
}

/* TRLC-LINKS: REQ-FW-055, REQ-FW-122 */
static int spoils_init(void *st)
{
    spoils_state *s = (spoils_state *)st;
    float *hot = mem_alloc_hot((uint32_t)(HOT * sizeof(float)), &s->hot);
    uint32_t i;
    for (i = 0; hot && i < HOT; i++)
        hot[i] = 0.5f;
    return hot != 0;
}

/* TRLC-LINKS: REQ-FW-055 */
static void spoils_param(void *st, uint32_t i, float v)
{
    spoils_state *s = (spoils_state *)st;
    if (i == 1u)
        s->gain = v;
    else if (i == 2u)
        s->bpm = v;
    else if ((uint32_t)v == SHOW)
        s->show = 1u;
    else if (v > 0.0f)
        spoil(s, (uint32_t)v);
}

/* TRLC-LINKS: REQ-FW-055 */
static void spoil_tempo(void)
{
    volatile uint32_t *w = (volatile uint32_t *)&g_tp;
    uint32_t i;
    for (i = 0; i < sizeof(g_tp) / sizeof(uint32_t); i++)
        w[i] = 0x7FC00001u; /* not a number, and a large count */
}

/* TRLC-LINKS: REQ-FW-055 */
static void spoils_process(void *st, float *const *in, float *const *out, uint32_t n)
{
    spoils_state *s = (spoils_state *)st;
    float told = shown(), wet = s->gain;
    const float *hot = s->hot;
    uint32_t i, at;
    for (i = 0; i < n; i++) {
        at = (s->at + i) % LINE;
        out[0][i] = s->show ? told : wet * (hot ? hot[i % HOT] : 0.0f) * in[0][i] + 0.001f * s->bpm * s->line[at];
        s->line[at] = in[0][i];
    }
    s->at += n;
    if (s->tempo)
        spoil_tempo();
    if (s->lost)
        *(volatile uint32_t *)(uintptr_t)&out[0] = AWAY;
}

static const blk_param params[] = {{0.0f, 50.0f, 0.0f, PF_INT},
                                   {0.0f, 10.0f, 1.0f, PF_SMOOTH},
                                   {20.0f, 300.0f, 120.0f, PF_TEMPO}};
const blk_class module_class = {0u, 1u, 1u, 3u, params, sizeof(spoils_state),
                                spoils_init, spoils_param, spoils_process, 0, 0, 0};
