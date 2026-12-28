/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Images of sound modules for the fuzzer (docs/sound-modules.md section 5 of open-helixlt-sounds). The
 * layout is worked out here from the contract, not taken from engine/module.c. */
#include "engine.h"
#include "fuzz.h"
#include "module.h"

#define HEAD         16u
#define CLASS_WORDS  12u
#define FUNCTIONS    6u /* the first function of the class */

/* The relocations of the code and the data go up, each field once. */
typedef struct {
    uint32_t code, data, bss, relocs, imports, at_class, table, params;
} shape;

/* TRLC-LINKS: REQ-FW-230 */
static uint32_t pick(uint32_t *seed, uint32_t least, uint32_t most)
{
    return least + next_random(seed) % (most - least + 1u);
}

/* Most images are small; one of 16, or the one that has to be, has parts of any size the format allows. */
/* TRLC-LINKS: REQ-FW-230 */
static shape shape_of(uint32_t *seed, int must)
{
    shape s;
    int large = pick(seed, 0, 15u) == 0u || must;
    s.params = pick(seed, 0, pick(seed, 0, 7u) ? 4u : BLK_MAX_PARAMS);
    s.code = pick(seed, 1u, large ? 16384u : 24u);
    s.at_class = pick(seed, 0, 8u);
    s.table = s.at_class + CLASS_WORDS + pick(seed, 0, 4u);
    s.data = s.table + 4u * s.params + pick(seed, 0, large ? 12000u : 8u);
    s.bss = pick(seed, 0, large ? 16384u - s.data : 16u);
    s.imports = pick(seed, 1u, large ? 256u : 8u);
    s.relocs = 0;
    return s;
}

/* TRLC-LINKS: REQ-FW-230 */
static void add_reloc(image *im, shape *s, uint32_t what, uint32_t offset)
{
    im->w[im->n++] = what;
    im->w[im->n++] = offset;
    s->relocs++;
}

/* A field of 24 or 32 bits in some of the instructions. */
/* TRLC-LINKS: REQ-FW-230 */
static void relocate_code(image *im, shape *s, uint32_t *seed)
{
    uint32_t k, base, what;
    for (k = pick(seed, 0, 3u); k < s->code; k += pick(seed, 1u, 1u + s->code / 8u)) {
        base = pick(seed, 0, 2u);
        what = (pick(seed, 0, 1u) ? 4u : 6u) << 24 | base << 20;
        add_reloc(im, s, base == 2u ? what | pick(seed, 0, s->imports - 1u) : what, k);
    }
}

/* The table and the functions of the class; `optional`: which of the last three it has. */
/* TRLC-LINKS: REQ-FW-230 */
static void relocate_class(image *im, shape *s, uint32_t optional)
{
    uint32_t k;
    if (s->params)
        add_reloc(im, s, 1u << 24 | 1u << 20 | 1u << 16, s->at_class + 4u);
    for (k = 0; k < FUNCTIONS; k++)
        if (k < 3u || (optional >> (k - 3u) & 1u))
            add_reloc(im, s, 1u << 24 | 1u << 16, s->at_class + FUNCTIONS + k);
}

/* TRLC-LINKS: REQ-FW-230 */
static void fill_class(uint32_t *data, const shape *s, uint32_t *seed, uint32_t optional)
{
    uint32_t *c = data + s->at_class, k;
    uint32_t *p = data + s->table; /* min, max and default (IEEE 754 words), flags */
    c[1] = pick(seed, 0, BLK_MAX_IO);
    c[2] = pick(seed, 0, BLK_MAX_IO);
    c[3] = s->params;
    c[4] = s->params ? s->table : 0u;
    c[5] = pick(seed, 0, 64u) << (s->data % 8u == 0u ? 11u : 0u); /* some need much of the memory */
    for (k = 0; k < FUNCTIONS; k++)
        c[FUNCTIONS + k] =
            k < 3u || (optional >> (k - 3u) & 1u) ? pick(seed, 0, s->code - 1u) : 0u;
    for (k = 0; k < s->params; k++, p += 4) {
        p[0] = 0u;
        p[1] = 0x3F800000u;
        p[2] = 0x3F000000u;
        p[3] = pick(seed, 0, 31u);
    }
}

/* TRLC-LINKS: REQ-FW-230 */
static void fill_header(image *im, const shape *s, uint32_t at_data)
{
    const uint32_t *c = im->w + at_data + s->at_class;
    uint32_t *h = im->w;
    h[0] = 0x4F485831u;
    h[1] = MOD_ABI;
    h[4] = s->code;
    h[5] = s->data;
    h[6] = s->bss;
    h[7] = s->relocs;
    h[8] = s->imports;
    h[9] = s->at_class;
    h[10] = c[5];
    h[11] = 0;
    h[12] = c[1];
    h[13] = c[2];
    h[14] = s->params;
    h[15] = 0;
}

/* TRLC-LINKS: REQ-FW-230 */
void image_build(image *im, uint32_t seed, int large)
{
    uint32_t state = seed | 1u, k, optional = pick(&state, 0, 7u);
    shape s = shape_of(&state, large);
    uint32_t at_data = HEAD + (3u * s.code + 1u) / 2u;
    for (k = 0; k < at_data + s.data; k++)
        im->w[k] = k < at_data ? k * 0x01010101u : 0u;
    fill_class(im->w + at_data, &s, &state, optional);
    im->n = at_data + s.data;
    relocate_code(im, &s, &state);
    relocate_class(im, &s, optional);
    for (k = 0; k < s.imports; k++)
        im->w[im->n++] = pick(&state, 0, mod_import_count - 1u);
    fill_header(im, &s, at_data);
    im->kind = RES_MODULE;
    image_seal(im);
}

/* The first word and the size of a part, as the header has them now. */
/* TRLC-LINKS: REQ-FW-230 */
static void part_of(const image *im, uint32_t part, uint32_t *first, uint32_t *size)
{
    const uint32_t *h = im->w;
    const uint32_t sizes[N_PARTS] = {
        HEAD, h[4] / 2u * 3u + (h[4] & 1u) * 2u, h[5], 2u * h[7], h[8], CLASS_WORDS, im->n};
    uint32_t k;
    *first = 0;
    *size = sizes[part];
    for (k = 0; k < part && part <= PART_IMPORTS; k++)
        *first += sizes[k];
    if (part == PART_CLASS)
        *first = HEAD + sizes[PART_CODE] + h[9];
}

/* Word `at` of a part, 0 when the image ends before it. */
/* TRLC-LINKS: REQ-FW-230 */
static uint32_t *word_of(image *im, uint32_t part, uint32_t at)
{
    uint32_t first, size, k;
    if (im->kind == RES_MODEL)
        model_part(im, part % N_PARTS, &first, &size);
    else
        part_of(im, part % N_PARTS, &first, &size);
    k = first + (size ? at % size : 0u);
    return k < im->n ? &im->w[k] : 0;
}

/* TRLC-LINKS: REQ-FW-230 */
void image_set(image *im, uint32_t part, uint32_t at, uint32_t value)
{
    uint32_t *w = word_of(im, part, at);
    if (w)
        *w = value;
    image_seal(im);
}

/* TRLC-LINKS: REQ-FW-230 */
void image_move(image *im, uint32_t part, uint32_t at, uint32_t by)
{
    uint32_t *w = word_of(im, part, at);
    if (w)
        *w += by;
    image_seal(im);
}

/* The checksum of the first n words of an image. */
/* TRLC-LINKS: REQ-FW-230 */
static uint32_t checksum(const uint32_t *w, uint32_t n)
{
    uint32_t crc = 0xFFFFFFFFu, i, bit;
    for (i = HEAD; i < n; i++) {
        crc ^= w[i];
        for (bit = 0; bit < 32u; bit++)
            crc = crc >> 1 ^ (crc & 1u ? 0xEDB88320u : 0u);
    }
    return ~crc;
}

/* TRLC-LINKS: REQ-FW-230 */
void image_seal_first(image *im, uint32_t n)
{
    if (im->kind != RES_MODULE)
        return;
    im->w[2] = im->n;
    im->w[3] = checksum(im->w, n);
}

/* TRLC-LINKS: REQ-FW-230 */
void image_seal(image *im) { image_seal_first(im, im->n); }

/* TRLC-LINKS: REQ-FW-230 */
int image_is_whole(const uint32_t *w, uint32_t n)
{
    return n > HEAD && w[2] == n && w[3] == checksum(w, n);
}
