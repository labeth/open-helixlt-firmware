/* SPDX-License-Identifier: GPL-3.0-or-later
 * ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
#include "msgq.h"
#include "dmath.h"
#include "engine.h"
#include "proto.h"

#define HEAD_WORDS 5u /* of a message, before w */

typedef struct msg_lane {
    uint32_t *ring;
    uint32_t head, len;
    int taken;     /* first holds the oldest message */
    message first;
} msg_lane;

static msg_lane lanes[N_LANES];
static uint32_t lane_words, count;

/* TRLC-LINKS: REQ-FW-055 */
void msgq_init(uint32_t *ring, uint32_t words)
{
    uint32_t k;
    lane_words = words / N_LANES;
    for (k = 0; k < N_LANES; k++) {
        lanes[k].ring = ring + k * lane_words;
        lanes[k].head = lanes[k].len = 0;
        lanes[k].taken = 0;
    }
}

/* TRLC-LINKS: REQ-FW-055 */
int msgq_room(void)
{
    uint32_t most = lane_words - HEAD_WORDS - MSG_MAX;
    return lanes[LANE_PLAY].len <= most && lanes[LANE_RESOURCE].len <= most;
}

/* TRLC-LINKS: REQ-FW-055 */
static uint32_t op_of(const message *m) { return m->w[0] >> 24; }

/* TRLC-LINKS: REQ-FW-219 */
static uint32_t lane_of(uint32_t op)
{
    return op >= OP_RES_BEGIN && op <= OP_RES_FREE ? LANE_RESOURCE : LANE_PLAY;
}

/* TRLC-LINKS: REQ-FW-055 */
static uint32_t check_of(const message *m) { return ~(m->n ^ m->due ^ m->at ^ m->order); }

/* TRLC-LINKS: REQ-FW-055, REQ-FW-219 */
void msgq_put(message *m)
{
    msg_lane *l = &lanes[lane_of(op_of(m))];
    const uint32_t *from = &m->n;
    uint32_t n = HEAD_WORDS + m->n, at = (l->head + l->len) & (lane_words - 1u);
    uint32_t first = dm_umin(n, lane_words - at);
    m->order = count++;
    m->check = check_of(m);
    mem_copy(l->ring + at, from, first);
    mem_copy(l->ring, from + first, n - first);
    l->len += n;
}

/* TRLC-LINKS: REQ-FW-055 */
static void take(msg_lane *l, uint32_t *to, uint32_t n)
{
    uint32_t first = dm_umin(n, lane_words - l->head);
    mem_copy(to, l->ring + l->head, first);
    mem_copy(to + first, l->ring, n - first);
    l->head = (l->head + n) & (lane_words - 1u);
    l->len -= n;
}

/* The ring lies behind the memory of sounds. Where a head was written over, nobody knows any more where the
 * next message starts: the lane is emptied, and the DSP goes on with what comes. */
/* TRLC-LINKS: REQ-FW-055 */
const message *msgq_first(uint32_t lane)
{
    msg_lane *l = &lanes[lane];
    if (!l->taken && l->len != 0u) {
        take(l, &l->first.n, HEAD_WORDS);
        if (l->first.check != check_of(&l->first) || l->first.n > dm_umin(l->len, MSG_MAX)) {
            l->head = l->len = 0;
            g_eng.dropped++;
            return 0;
        }
        take(l, l->first.w, l->first.n);
        l->taken = 1;
    }
    return l->taken ? &l->first : 0;
}

/* TRLC-LINKS: REQ-FW-055 */
void msgq_done(uint32_t lane) { lanes[lane].taken = 0; }

/* Whether a message of LANE_PLAY waits for the sounds that were sent before it. */
/* TRLC-LINKS: REQ-FW-219 */
static int needs_sounds(uint32_t op) { return op == OP_GRAPH_BEGIN || op == OP_NODE_ADD; }

/* (The other lane is asked last: its first message may be a piece of a sound, and to fetch that takes some 5000
 * cycles, which no change of a parameter has to spend in a block.) */
/* TRLC-LINKS: REQ-FW-219 */
int msgq_waits(uint32_t lane)
{
    const message *m = msgq_first(lane), *other;
    if (!m || (lane == LANE_PLAY && !needs_sounds(op_of(m))))
        return 0;
    other = msgq_first(1u - lane);
    return other && (int32_t)(other->order - m->order) <= 0;
}
