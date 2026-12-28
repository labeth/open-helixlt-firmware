/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * What the portable engine needs of the machine: the module code arena, seen as data and as
 * instructions, and on the build host C versions of asm/mem_kern.s and an empty import table (a
 * computer checks modules, it cannot run them).
 */
#include "arena.h"
#include "engine.h"
#include "module.h"

#ifdef DSP_HOST
#define IMPORTS_MAX 256u

static uint32_t mod_code[3u * MOD_CODE_WORDS / 2u];
const uint32_t mod_imports[IMPORTS_MAX];
const uint32_t mod_import_count = IMPORTS_MAX;

/* TRLC-LINKS: REQ-FW-200 */
uint32_t *mod_code_data(void) { return mod_code; }
/* TRLC-LINKS: REQ-FW-200 */
uint32_t mod_code_address(void) { return 0u; }
/* TRLC-LINKS: REQ-FW-200 */
void mod_code_changed(void) {}
/* TRLC-LINKS: REQ-FW-200 */
int mod_class_at(const uint32_t *w, blk_class *to)
{
    (void)w;
    (void)to;
    return 0;
}

/* TRLC-LINKS: REQ-FW-205 */
uint32_t hw_cycles(void) { return 0u; }

/* TRLC-LINKS: REQ-FW-122 */
void mem_zero(void *p, uint32_t words)
{
    uint32_t i, *w = p;
    for (i = 0; i < words; i++)
        w[i] = 0;
}

/* TRLC-LINKS: REQ-FW-122 */
void mem_copy(void *dst, const void *src, uint32_t n)
{
    uint32_t i, *to = dst;
    const uint32_t *from = src;
    for (i = 0; i < n; i++)
        to[i] = from[i];
}
#else
/* The start of the arena as an instruction address (the memory maps, region MODCODE). */
extern uint32_t mod_code[];

/* TRLC-LINKS: REQ-FW-200 */
uint32_t mod_code_address(void) { return (uint32_t)mod_code; }

/* The same memory as 32-bit words: in a block that starts at B, instruction B + n lies at word
 * B + 3 n / 2 (ADSP-21469 memory map: the 48-bit and the normal-word view). */
/* TRLC-LINKS: REQ-FW-200 */
uint32_t *mod_code_data(void)
{
    uint32_t a = (uint32_t)mod_code, n = a & 0x1FFFFu;
    return (uint32_t *)(a - n + 3u * n / 2u);
}

/* TRLC-LINKS: REQ-FW-200 */
int mod_class_at(const uint32_t *w, blk_class *to)
{
    *to = *(const blk_class *)w;
    return 1;
}
#endif
