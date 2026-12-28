/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * The volume of the converter outputs, behind the graph and its guard: a value of the engine, so no graph, no
 * preset and no load that fails can touch it. It is 0 from the start until the host sets it, and never above 1.
 */
#include "dmath.h"
#include "engine.h"
#include "proto.h"

#define UNITY           0x3F800000u /* 1.0f: every pattern above it is more than 1, negative or no number */
#define BLOCKS_A_MS     (DSP_FS_F / 1000.0f / (float)DSP_BLOCK)
#define LONGEST_MS      60000.0f
#define AGAIN_BLOCKS    30u /* 20 ms */

/* The second copy is inverted: a sound
 * that writes past its own memory leaves two that do not agree. */
volume_ramp g_volume, g_volume_inverted;

/* TRLC-LINKS: REQ-FW-432 */
static int is_factor(uint32_t bits) { return bits <= UNITY; }

/* TRLC-LINKS: REQ-FW-433 */
static void keep(void)
{
    g_volume_inverted.now = ~g_volume.now;
    g_volume_inverted.to = ~g_volume.to;
    g_volume_inverted.step = ~g_volume.step;
    g_volume_inverted.left = ~g_volume.left;
}

/* TRLC-LINKS: REQ-FW-433 */
static int is_kept(void)
{
    return g_volume_inverted.now == ~g_volume.now && g_volume_inverted.to == ~g_volume.to && g_volume_inverted.step == ~g_volume.step &&
           g_volume_inverted.left == ~g_volume.left;
}

/* TRLC-LINKS: REQ-FW-432 */
void volume_start(uint32_t now)
{
    g_volume.now = g_volume.to = now;
    g_volume.step = g_volume.left = 0;
    keep();
}

/* TRLC-LINKS: REQ-FW-433 */
static void check(void)
{
    uint32_t m[4];
    if (is_kept())
        return;
    m[0] = PROTO_NONE;
    m[1] = FAULT_VOLUME;
    m[2] = g_volume.now;
    m[3] = g_eng.graph;
    volume_start(0);
    (void)engine_report(MSG_NODE_FAULT, m, 4);
}

/* TRLC-LINKS: REQ-FW-432 */
uint32_t volume_set(uint32_t to, float ramp_ms)
{
    uint32_t blocks = 1;
    if (!is_factor(to) || !dm_finite(ramp_ms))
        return ST_BAD_ARG;
    check();
    if (ramp_ms > 0.0f)
        blocks += (uint32_t)(dm_min(ramp_ms, LONGEST_MS) * BLOCKS_A_MS);
    g_volume.to = to;
    g_volume.step = f2u((u2f(to) - u2f(g_volume.now)) / (float)blocks);
    g_volume.left = blocks;
    keep();
    return ST_OK;
}

/* TRLC-LINKS: REQ-FW-432, REQ-FW-433 */
float volume_now(void)
{
    check();
    return is_factor(g_volume.now) ? u2f(g_volume.now) : 0.0f;
}

/* TRLC-LINKS: REQ-FW-432 */
float volume_step(void)
{
    if (g_volume.left > 0u) {
        g_volume.left--;
        g_volume.now = g_volume.left > 0u ? f2u(dm_clamp(u2f(g_volume.now) + u2f(g_volume.step), 0.0f, 1.0f)) : g_volume.to;
        keep();
    }
    return is_factor(g_volume.now) ? u2f(g_volume.now) : 0.0f;
}

/* TRLC-LINKS: REQ-FW-435 */
void volume_again(void)
{
    uint32_t to, blocks;
    check();
    to = g_volume.to;
    blocks = dm_umax(g_volume.left, AGAIN_BLOCKS);
    volume_start(0);
    (void)volume_set(to, (float)blocks / BLOCKS_A_MS);
}
