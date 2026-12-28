/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Block type ids (protocol values, proto/blocks.toml is the table with every parameter).
 */
#ifndef BLOCKS_H
#define BLOCKS_H

#include "block.h"

#define T_GAIN        1u
#define T_GAIN2       2u
#define T_PAN         3u
#define T_STRIP       4u
#define T_MONO        5u
#define T_TUNER       7u
#define T_LOOPER      8u
#define T_METRONOME   9u
#define T_GUARD       10u

extern const blk_class blk_gain, blk_gain2, blk_pan, blk_strip, blk_mono;
extern const blk_class blk_tuner, blk_looper, blk_metronome, blk_guard;

#endif
