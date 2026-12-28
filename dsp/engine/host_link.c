/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * The host link's OHL endpoint (engine/ohl.c), here so that its ~5K words of buffers go in
 * internal block 2 with the rest of the engine state (engine/ .bss -> .bss2). */
#include "ohl.h"

struct ohl g_ohl;
