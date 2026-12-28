/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* Host messages off the OHL link, for proto_rx. */
#ifndef LINK_RX_H
#define LINK_RX_H
#include <stdint.h>
#include "ohl.h"

#define MSG_TYPE_IN  0x0100u
#define MSG_TYPE_OUT 0x8100u
#define MSG_MAX      512u /* longest message the engine takes (RES_DATA: 243 words) */

/* Next host message from the link into buf (MSG_MAX words): 1 with *n its length, 0 when none
 * is complete. ohl_recv copies at most cap words but reports the message's whole length (a
 * message can span frames, up to OHL_MAX_MESSAGE words): a longer one was cut, and is dropped
 * here, never handed to proto_rx (fv-bounds), and counted in g_eng.dropped. Empty messages
 * and other types (the SDK's own) are skipped. */
int link_recv(struct ohl *o, uint32_t *buf, uint32_t *n);
#endif
