/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Entry points of one engine instance built for the PC (DSP_HOST, the hardware's sizes: not the
 * test image's DSP_TEST): what hw_main.c's main loop does, without the board. dsp-native loads
 * this library twice (two DSPs) and moves the link buffers between them. */
#include <stdint.h>
#include <stdlib.h>
#include "dsp.h"
#include "engine.h"

/* the loop arena (engine/board_dsp.h LOOP_ARENA_WORDS on a unit with full DDR2) */
#define UX_LOOP_WORDS 0x5E0000u

/* TRLC-LINKS: REQ-FW-001 */
void ux_init(void)
{
    static uint32_t *loop;
    engine_init();
    volume_start(0x3F800000u); /* the player of the preview has its own */
    if (!loop)
        loop = calloc(UX_LOOP_WORDS, sizeof(uint32_t));
    if (loop)
        mem_set_loop(loop, UX_LOOP_WORDS);
}

/* TRLC-LINKS: REQ-FW-054, REQ-FW-227 */
static void one_turn_each(void)
{
    uint32_t k;
    for (k = g_eng.n_nodes; k && graph_idle(); k--)
        ;
}

/* TRLC-LINKS: REQ-FW-054 */
static void idle_pass(void)
{
    if (g_eng.building == 1u)
        (void)graph_prep_step();
    else
        one_turn_each();
}

/* One host message; 1 if taken, 0 if the engine asked for a retry (as shim.c / hw_main.c:
 * a graph goes live only once its nodes' set-up is done). */
/* TRLC-LINKS: REQ-FW-010 */
/* ENGMODEL-LINKS: IF-FW-DSP-LINK, DO-FW-LINK-MESSAGE */
uint32_t ux_msg(const uint32_t *m, uint32_t n)
{
    uint32_t r;
    if (n >= 1u && (m[0] >> 24) == 0x03u && g_eng.building == 1u) /* OP_GRAPH_END */
        while (graph_prep_step())
            ;
    r = (uint32_t)proto_rx(m, n);
    if (g_eng.building == 1u)
        graph_prep_dirty();
    idle_pass();
    return r;
}

/* The next queued report: id, len, payload words; 0 if none. */
/* TRLC-LINKS: REQ-FW-010 */
uint32_t ux_take(uint32_t *dst, uint32_t max) { return proto_take(dst, max); }

/* A block buffer (DSP_BLOCK floats), by buffer id (include/dsp.h BUF_*). */
/* TRLC-LINKS: REQ-FW-004 */
/* ENGMODEL-LINKS: DO-FW-AUDIO-BLOCK */
float *ux_buf(uint32_t id) { return id < BUF_COUNT ? g_buf[id] : 0; }

/* One audio block and the main loop's idle work after it. */
/* TRLC-LINKS: REQ-FW-004 */
void ux_block(void)
{
    engine_block();
    idle_pass();
}
