/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
#include "link_rx.h"
#include "engine.h"

/* TRLC-LINKS: REQ-FW-010 */
int link_recv(struct ohl *o, uint32_t *buf, uint32_t *n)
{
    uint32_t type, len;
    while (ohl_recv(o, &type, buf, MSG_MAX, &len)) {
        if (type != MSG_TYPE_IN || len == 0u)
            continue;
        if (len > MSG_MAX) {
            g_eng.dropped++;
            continue;
        }
        *n = len;
        return 1;
    }
    return 0;
}
