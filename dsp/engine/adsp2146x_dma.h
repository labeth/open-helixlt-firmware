/* Vendored from open-helixlt-sdk crates/adsp2146x-defs/include/adsp2146x_dma.h
 * (docs/third-party.md). Do not edit here; update from the SDK. */
/* ENGMODEL-OWNER-UNIT: FU-SDK-ADSP-DEFS
 * DMA index registers vs. buffer addresses on the ADSP-2146x (hand-written, not generated).
 *
 * HWR rev 1.1 p. 3-4 ("Index registers", Table 3-2): internal index registers have an 18-bit
 * address field on an internal-memory offset of 0x80000 ("19 bits" in total); a value read
 * back does not carry the upper address bits of a buffer at e.g. 0xC1005 (the simulator
 * returns the low 19 bits, 0x41005). So never compare an II register with a full address:
 * use these helpers, which work on the low 18 bits. That is exact for buffers that do not
 * span 256K words and whichever upper bits the register keeps. (SPORT index registers are 28
 * bits wide, HWR p. 3-4; the helpers are correct for them too.)
 * SPDX-License-Identifier: GPL-3.0-or-later */
#ifndef ADSP2146X_DMA_H
#define ADSP2146X_DMA_H

/* Address bits an index register is guaranteed to reflect. */
#define DMA_INDEX_MASK 0x3FFFFu

/* Word offset of the address in index register value `ii` from buffer `base`. */
static unsigned int dma_index_of(unsigned int ii, const volatile void *base)
{
    return (ii - (unsigned int)(unsigned long)base) & DMA_INDEX_MASK;
}

/* Does index register value `ii` point at `addr`? */
static int dma_index_eq(unsigned int ii, const volatile void *addr)
{
    return ((ii ^ (unsigned int)(unsigned long)addr) & DMA_INDEX_MASK) == 0u;
}

/* Keeps a volatile read before the next one. sharc-cc loses `volatile` in its back end: it may put a load
 * of a volatile object into the same instruction as, or after, one that follows it in C (seen: a count read
 * twice before the address that it guards). __builtin_nop holds the order. dsp/tools/read_order_check.py
 * looks at the code that comes out. To be removed only when the compiler carries `volatile` to the end. */
#define KEEP_READ_ORDER() __builtin_nop()

#endif
