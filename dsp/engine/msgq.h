/* SPDX-License-Identifier: GPL-3.0-or-later
 * ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* Host messages between the link and proto_rx, in two lanes (docs/dsp-protocol.md section 7):
 * those that bring or free a resource, and those for the sounds. Each lane keeps its order. A
 * resource message waits for every earlier one of the other lane; of the messages for the
 * sounds only those that may need a resource, GRAPH_BEGIN and NODE_ADD, wait for the earlier
 * resource messages. A note thus passes the thousands of words of a module on their way. */
#ifndef MSGQ_H
#define MSGQ_H
#include <stdint.h>
#include "link_rx.h"

enum { LANE_PLAY, LANE_RESOURCE, N_LANES };

typedef struct message {
    uint32_t n;     /* its words */
    uint32_t due;   /* the block it acts at */
    uint32_t at;    /* the word of the host's stream it ended with */
    uint32_t order; /* counts the messages of both lanes (msgq_put sets it) */
    uint32_t check; /* of the four words above (msgq_put sets it) */
    uint32_t w[MSG_MAX];
} message;

/* Empties both lanes. words, a power of two, is the size of ring, half of it for each lane. */
void msgq_init(uint32_t *ring, uint32_t words);
/* Whether the longest message fits, whatever its lane. */
int msgq_room(void);
void msgq_put(message *m);
/* The oldest message of a lane, 0 when there is none. It stays where it is until msgq_done. A lane whose
 * words were written over is emptied and counted (g_eng.dropped). */
const message *msgq_first(uint32_t lane);
void msgq_done(uint32_t lane);
/* Whether the oldest message of a lane has to wait for one of the other lane. */
int msgq_waits(uint32_t lane);
#endif
