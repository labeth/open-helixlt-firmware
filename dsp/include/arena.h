/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * The memory a graph's modules share on each DSP. The host reads these numbers too, to refuse
 * a preset that does not fit.
 */
#ifndef ARENA_H
#define ARENA_H

/* The code arena, 48-bit instructions (block 0; board/engine21469.mem MODCODE). */
#define MOD_CODE_WORDS  24576u
/* The block arena, 32-bit words: node states and the data of modules (block 3). */
#define MEM_INT_WORDS   28672u

#endif
