/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Every block class of the image. A class listed here must match its row in proto/blocks.toml
 * (checked by harness/dsp-tests/tests/table.rs).
 */
#include "blocks.h"
#include "engine.h"

static const blk_class *const classes[] = {
    &blk_gain,  &blk_gain2,  &blk_pan,       &blk_strip,
    &blk_mono,  &blk_tuner,  &blk_looper,    &blk_metronome,
    &blk_guard,
};

#define N_CLASSES (sizeof(classes) / sizeof(classes[0]))

/* TRLC-LINKS: REQ-FW-001 */
/* ENGMODEL-LINKS: IF-FW-BLOCK-API */
const blk_class *blk_find(uint32_t type)
{
    uint32_t i;
    for (i = 0; i < N_CLASSES; i++)
        if (classes[i]->type == type)
            return classes[i];
    return 0;
}

/* TRLC-LINKS: REQ-FW-001 */
/* ENGMODEL-LINKS: IF-FW-BLOCK-API */
const blk_class *blk_index(uint32_t i)
{
    return i < N_CLASSES ? classes[i] : 0;
}
