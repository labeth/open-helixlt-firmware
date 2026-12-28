/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Items of the neural amplifier for the fuzzer (docs/formats.md section 4 of open-helixlt-sounds): the
 * smallest architecture, with its weights in up to eight tensors. */
#include "engine.h"
#include "fuzz.h"
#include "module.h"

#define TAG(a, b, c, d) ((uint32_t)(a) | (uint32_t)(b) << 8 | (uint32_t)(c) << 16 | (uint32_t)(d) << 24)

#define CHUNKS       4u
#define FIRST        (8u + 4u * CHUNKS) /* words before the first chunk */
#define HEAD_WORDS   16u
#define ARCH_WORDS   30u
#define TENSOR_WORDS 10u
#define TENSORS_MAX  8u
#define WEIGHTS      621u /* without the scale of the head, which stands in the architecture */

extern const uint32_t nam_n4x7_2x3_arch[ARCH_WORDS];

/* Chunk k starts here; returns its first word. */
/* TRLC-LINKS: REQ-FW-230, REQ-FW-207 */
static uint32_t *add_chunk(image *im, uint32_t k, uint32_t tag, uint32_t words)
{
    uint32_t *entry = im->w + 8u + 4u * k, *w = im->w + im->n;
    entry[0] = tag;
    entry[1] = 4u * im->n;
    entry[2] = 4u * words;
    im->n += words;
    return w;
}

/* The tensors share the weights; the last one has the rest. */
/* TRLC-LINKS: REQ-FW-230, REQ-FW-207 */
static void fill_tensors(uint32_t *w, uint32_t tensors)
{
    uint32_t k, each = WEIGHTS / tensors;
    w[0] = tensors;
    for (k = 0; k < tensors; k++) {
        uint32_t *e = w + 1u + TENSOR_WORDS * k;
        e[7] = 4u * k * each;
        e[8] = 4u * (k + 1u < tensors ? each : WEIGHTS - k * each);
    }
}

/* TRLC-LINKS: REQ-FW-230, REQ-FW-207 */
void model_build(image *im, uint32_t seed)
{
    uint32_t tensors = 1u + seed % TENSORS_MAX, *w, k;
    mem_zero(im->w, FIRST + HEAD_WORDS + ARCH_WORDS + 1u + TENSOR_WORDS * tensors + WEIGHTS);
    im->kind = RES_MODEL;
    im->n = FIRST;
    im->w[0] = TAG('O', 'H', 'S', 'M');
    im->w[1] = 1u;
    im->w[2] = CHUNKS;
    w = add_chunk(im, 0, TAG('M', 'D', 'H', 'D'), HEAD_WORDS);
    w[0] = w[1] = 1u;
    w[6] = WEIGHTS;
    w = add_chunk(im, 1u, TAG('A', 'R', 'C', 'H'), ARCH_WORDS);
    mem_copy(w, nam_n4x7_2x3_arch, ARCH_WORDS);
    w[1] = 0x3F800000u;
    fill_tensors(add_chunk(im, 2u, TAG('T', 'E', 'N', 'S'), 1u + TENSOR_WORDS * tensors), tensors);
    w = add_chunk(im, 3u, TAG('D', 'A', 'T', 'A'), WEIGHTS);
    for (k = 0; k < WEIGHTS; k++)
        w[k] = 0x3F000000u + k;
}

/* The parts of a model for changes: the words before the chunks, then its chunks as they were built. */
/* TRLC-LINKS: REQ-FW-230, REQ-FW-207 */
void model_part(const image *im, uint32_t part, uint32_t *first, uint32_t *size)
{
    static const uint32_t starts[] = {0, FIRST, FIRST + HEAD_WORDS, FIRST + HEAD_WORDS + ARCH_WORDS};
    const uint32_t last = sizeof(starts) / sizeof(starts[0]) - 1u;
    *first = part <= last ? starts[part] : 0u;
    *size = part < last ? starts[part + 1u] - *first : im->n - *first;
}
