/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * The loader of sound modules (module.h). An image is untrusted: every rule of
 * docs/sound-modules.md section 5 is checked before any of it is used. open-helixlt-sounds
 * crates/soundpack/src/dspx.rs applies the same rules on the host.
 */
#include "module.h"
#include "arena.h"
#include "dmath.h"
#include "engine.h"
#include "ohl.h"

/* Header words. */
enum {
    H_MAGIC, H_ABI, H_WORDS, H_CRC, H_CODE, H_DATA, H_BSS, H_RELOCS,
    H_IMPORTS, H_CLASS, H_STATE_INT, H_STATE_EXT, H_IN, H_OUT, H_PARAMS, H_EVENTS,
    HEADER_WORDS
};

#define MOD_MAGIC       0x4F485831u /* "OHX1" */
#define MAX_WORDS       0x10000u
#define MAX_CODE        16384u /* instructions */
#define MAX_DATA        16384u /* data and bss */
#define MAX_IMPORTS     256u
#define MAX_STATE_INT   28672u
#define MAX_STATE_EXT   0x100000u

/* Words of blk_class (block.h). */
enum {
    C_TYPE, C_IN, C_OUT, C_PARAMS, C_TABLE, C_STATE, C_INIT, C_PARAM, C_PROCESS,
    C_EVENT, C_RESET, C_IDLE,
    CLASS_WORDS
};

/* What a relocation adds, and "nothing". */
enum { BASE_CODE, BASE_DATA, BASE_IMPORT, BASE_NONE };

/* Relocation types: the whole data word; the low 24 or 32 bits of an instruction. */
#define R_DATA32  1u
#define R_CODE24  4u
#define R_CODE32  6u

/* The word offsets of an image's parts after the code. */
typedef struct {
    uint32_t data, relocs, imports, end;
} layout;

typedef struct {
    uint32_t type, base, in_data, import, offset;
} reloc;

/* Words of a step of the check: at most about 8000 cycles. */
#define CHECK_STEP 32u

/* The image being checked. */
static struct {
    uint32_t id;                 /* of its resource; 0: none, or it has failed */
    const uint32_t *w;
    uint32_t words, have, seen, crc; /* of the image, received, checked */
    uint32_t h[HEADER_WORDS];    /* the header as it was checked: a sound can write over the image */
    uint32_t sum;                /* mod_sum of the words that are checked */
    uint32_t step[CHECK_STEP];   /* the words that are checked now: the image lies in memory that is slow to read */
    layout at;
    uint32_t next[2];            /* the least offset the next relocation may have: code, data */
    uint32_t bases[CLASS_WORDS]; /* the bases of the words of the class */
} chk;

/* ---- check ---- */

/* The CRC-32 of the image goes on from crc over the next n words, at most CHECK_STEP and in chk.step, which it
 * changes: the link's function starts anew each time (ohl.h), and a start in another state is the same as another
 * first word. */
/* TRLC-LINKS: REQ-FW-201 */
static uint32_t crc_goes_on(uint32_t crc, uint32_t n)
{
    chk.step[0] ^= ~crc;
    return n > 0u ? ~ohl_crc32_words(chk.step, n) : crc;
}

/* A sum that costs far less than the CRC. A change of one word always changes it. The rotation and the odd
 * factor are for what an overrun writes most, the same value over many words: without the factor 32 of
 * them cancel each other. */
/* TRLC-LINKS: REQ-FW-201, REQ-FW-055 */
uint32_t mod_sum(uint32_t sum, const uint32_t *w, uint32_t n)
{
    uint32_t i;
    for (i = 0; i < n; i++)
        sum = (sum << 5 | sum >> 27) * 0x9E3779B1u + w[i];
    return sum;
}

/* Words of n packed instructions. */
/* TRLC-LINKS: REQ-FW-200 */
static uint32_t code_words(uint32_t n)
{
    return (3u * n + 1u) / 2u;
}

/* Only for a header with sizes in range: no sum can wrap. */
/* TRLC-LINKS: REQ-FW-200 */
static layout layout_of(const uint32_t *h)
{
    layout l;
    l.data = HEADER_WORDS + code_words(h[H_CODE]);
    l.relocs = l.data + h[H_DATA];
    l.imports = l.relocs + 2u * h[H_RELOCS];
    l.end = l.imports + h[H_IMPORTS];
    return l;
}

/* TRLC-LINKS: REQ-FW-201 */
static int sizes_ok(const uint32_t *h)
{
    static const uint32_t max[HEADER_WORDS] = {
        MOD_MAGIC, MOD_ABI, MAX_WORDS, 0xFFFFFFFFu, MAX_CODE, MAX_DATA, MAX_DATA, MAX_WORDS / 2u,
        MAX_IMPORTS, MAX_DATA, MAX_STATE_INT, MAX_STATE_EXT, BLK_MAX_IO, BLK_MAX_IO,
        BLK_MAX_PARAMS, 0xFFFFFFFFu,
    };
    uint32_t k;
    for (k = 0; k < HEADER_WORDS; k++)
        if (h[k] > max[k])
            return 0;
    return 1;
}

/* TRLC-LINKS: REQ-FW-201 */
static int header_ok(void)
{
    const uint32_t *h = chk.h;
    if (h[H_MAGIC] != MOD_MAGIC || h[H_ABI] != MOD_ABI || !sizes_ok(h))
        return 0;
    chk.at = layout_of(h);
    if (h[H_WORDS] != chk.words || chk.at.end != chk.words)
        return 0;
    return h[H_DATA] + h[H_BSS] <= MAX_DATA && h[H_CLASS] + CLASS_WORDS <= h[H_DATA];
}

/* TRLC-LINKS: REQ-FW-200 */
static reloc read_reloc(const uint32_t *w)
{
    reloc r;
    r.type = w[0] >> 24;
    r.base = (w[0] >> 20) & 15u;
    r.in_data = (w[0] >> 16) & 15u;
    r.import = w[0] & 0xFFFFu;
    r.offset = w[1];
    return r;
}

/* TRLC-LINKS: REQ-FW-201 */
static int type_ok(const reloc *r)
{
    if (r->in_data)
        return r->in_data == 1u && r->type == R_DATA32;
    return r->type == R_CODE24 || r->type == R_CODE32;
}

/* The relocations name each field at most once: those of the code in ascending order, then
 * those of the data. */
/* TRLC-LINKS: REQ-FW-201 */
static int reloc_ok(const uint32_t *w)
{
    const uint32_t *h = chk.h;
    reloc r = read_reloc(w);
    uint32_t size = r.in_data ? h[H_DATA] : h[H_CODE], k;
    if (!type_ok(&r) || r.offset >= size || r.offset < chk.next[r.in_data])
        return 0;
    if (r.base > BASE_IMPORT || (r.base == BASE_IMPORT && r.import >= h[H_IMPORTS]))
        return 0;
    chk.next[r.in_data] = r.offset + 1u;
    if (!r.in_data)
        return 1;
    chk.next[0] = MAX_CODE; /* none for the code after this one */
    k = r.offset - h[H_CLASS];
    if (k < CLASS_WORDS)
        chk.bases[k] = r.base;
    return 1;
}

/* Word k, of a relocation (it is checked at its second word) or an import. */
/* TRLC-LINKS: REQ-FW-201 */
static int word_ok(const uint32_t *w, uint32_t k)
{
    if (k >= chk.at.imports)
        return w[k] < mod_import_count;
    return ((k - chk.at.relocs) & 1u) == 0u || reloc_ok(&w[k - 1u]);
}

/* The words from chk.seen up to have. */
/* TRLC-LINKS: REQ-FW-201 */
static int words_ok(const uint32_t *w, uint32_t have)
{
    uint32_t k, n;
    if (chk.seen == 0u) {
        mem_copy(chk.h, w, HEADER_WORDS);
        if (!header_ok())
            return 0;
        chk.seen = HEADER_WORDS;
        chk.sum = mod_sum(0u, chk.h, HEADER_WORDS);
    }
    n = dm_umin(have - chk.seen, CHECK_STEP);
    mem_copy(chk.step, w + chk.seen, n);
    chk.sum = mod_sum(chk.sum, chk.step, n);
    chk.crc = crc_goes_on(chk.crc, n);
    for (k = chk.seen < chk.at.relocs ? chk.at.relocs : chk.seen; k < have; k++)
        if (!word_ok(w, k))
            return 0;
    chk.seen = have;
    return 1;
}

/* TRLC-LINKS: REQ-FW-201 */
void mod_check_begin(uint32_t id, const uint32_t *w, uint32_t words)
{
    uint32_t k;
    chk.id = words > HEADER_WORDS && words <= MAX_WORDS ? id : 0u;
    chk.w = w;
    chk.words = words;
    chk.have = chk.seen = 0;
    chk.crc = 0xFFFFFFFFu;
    chk.next[0] = chk.next[1] = 0;
    for (k = 0; k < CLASS_WORDS; k++)
        chk.bases[k] = BASE_NONE;
}

/* TRLC-LINKS: REQ-FW-201 */
void mod_check_words(uint32_t id, uint32_t have)
{
    if (chk.id == id)
        chk.have = have;
}

/* TRLC-LINKS: REQ-FW-201 */
void mod_check_forget(uint32_t id)
{
    if (chk.id == id)
        chk.id = 0;
}

/* TRLC-LINKS: REQ-FW-201 */
int mod_check_waits(void)
{
    return chk.id != 0u && chk.have >= HEADER_WORDS && chk.seen < chk.have;
}

/* TRLC-LINKS: REQ-FW-201 */
int mod_check_step(void)
{
    uint32_t left = chk.have - chk.seen;
    if (!mod_check_waits())
        return 0;
    if (!words_ok(chk.w, chk.seen + (left < CHECK_STEP ? left : CHECK_STEP)))
        chk.id = 0;
    return 1;
}

/* Word k of the class is a function of the module, or none where it may be. */
/* TRLC-LINKS: REQ-FW-201 */
static int function_ok(uint32_t v, uint32_t k)
{
    uint32_t base = chk.bases[k];
    if (k >= C_EVENT && base == BASE_NONE)
        return v == 0u;
    return base == BASE_CODE && v < chk.h[H_CODE];
}

/* So large that no control needs it, and the span of two such values is still a number, also after a relocation. */
#define LARGEST 1.0e30f

/* TRLC-LINKS: REQ-FW-201 */
static int value_ok(float v) { return dm_finite(v) && dm_fabs(v) <= LARGEST; }

/* A sound gets its defaults, and the steps of its ramps, from this table without another check. */
/* TRLC-LINKS: REQ-FW-201 */
static int values_ok(const uint32_t *t, uint32_t n)
{
    float min, max, def;
    LOOP_MAX(BLK_MAX_PARAMS)
    for (; n > 0u; n--, t += 4) {
        min = u2f(t[0]);
        max = u2f(t[1]);
        def = u2f(t[2]);
        if (!value_ok(min) || !value_ok(max) || !value_ok(def) || min > def || def > max)
            return 0;
    }
    return 1;
}

/* TRLC-LINKS: REQ-FW-201 */
static int table_ok(uint32_t at)
{
    uint32_t words = 4u * chk.h[H_PARAMS];
    if (words == 0u)
        return 1;
    return chk.bases[C_TABLE] == BASE_DATA && words <= chk.h[H_DATA] &&
           at <= chk.h[H_DATA] - words &&
           values_ok(chk.w + chk.at.data + at, chk.h[H_PARAMS]);
}

/* The numbers of the class stay what they are: a relocation would add an address to them. */
/* TRLC-LINKS: REQ-FW-201 */
static int numbers_ok(void)
{
    uint32_t k;
    for (k = 0; k < C_INIT; k++)
        if (k != C_TABLE && chk.bases[k] != BASE_NONE)
            return 0;
    return 1;
}

/* The class agrees with the header and points into the module. */
/* TRLC-LINKS: REQ-FW-201 */
static int class_ok(void)
{
    const uint32_t *h = chk.h, *c = chk.w + chk.at.data + h[H_CLASS];
    uint32_t k;
    if (!numbers_ok() || c[C_IN] != h[H_IN] || c[C_OUT] != h[H_OUT])
        return 0;
    if (c[C_PARAMS] != h[H_PARAMS] || c[C_STATE] != h[H_STATE_INT] || !table_ok(c[C_TABLE]))
        return 0;
    for (k = C_INIT; k < CLASS_WORDS; k++)
        if (!function_ok(c[k], k))
            return 0;
    return 1;
}

/* TRLC-LINKS: REQ-FW-201 */
int mod_check_end(uint32_t id)
{
    if (chk.id != id || chk.seen != chk.words)
        return 0;
    chk.id = 0;
    return ~chk.crc == chk.h[H_CRC] && class_ok();
}

/* TRLC-LINKS: REQ-FW-201, REQ-FW-055 */
uint32_t mod_check_sum(void)
{
    return chk.sum;
}

/* ---- load ---- */

static uint32_t code_used; /* instructions */
static blk_class classes[MOD_LOADS_MAX];
static uint32_t n_classes;

/* TRLC-LINKS: REQ-FW-203 */
void mod_reset(void)
{
    code_used = 0;
    n_classes = 0;
}

/* TRLC-LINKS: REQ-FW-203 */
uint32_t mod_code_used(void)
{
    return code_used;
}

/* Adds to the low 24 or 32 bits of instruction k: they start in the low half of a word when k
 * is even, else in the high half. */
/* TRLC-LINKS: REQ-FW-200 */
static void add_to_code(uint32_t *code, const reloc *r, uint32_t add)
{
    uint32_t *p = code + 3u * r->offset / 2u, odd = r->offset & 1u;
    uint32_t mask = r->type == R_CODE24 ? 0x00FFFFFFu : 0xFFFFFFFFu;
    uint32_t v = odd ? p[0] >> 16 | p[1] << 16 : p[0];
    v = (v & ~mask) | ((v + add) & mask);
    if (odd) {
        p[0] = (p[0] & 0xFFFFu) | v << 16;
        p[1] = (p[1] & 0xFFFF0000u) | v >> 16;
    } else {
        p[0] = v;
    }
}

/* The parts of a module in memory: the code as data words and as instructions. */
typedef struct {
    uint32_t *code, *data;
    uint32_t bases[BASE_IMPORT];
} place;

/* TRLC-LINKS: REQ-FW-200 */
static void relocate(const uint32_t *w, const layout *l, const place *to)
{
    uint32_t k, add;
    reloc r;
    for (k = l->relocs; k < l->imports; k += 2u) {
        r = read_reloc(&w[k]);
        add = r.base == BASE_IMPORT ? mod_imports[w[l->imports + r.import]] : to->bases[r.base];
        if (r.in_data)
            to->data[r.offset] += add;
        else
            add_to_code(to->code, &r, add);
    }
}

/* ENGMODEL-LINKS: IF-FW-MODULE-LOADER */
/* TRLC-LINKS: REQ-FW-200, REQ-FW-202 */
const blk_class *mod_load(const uint32_t *w)
{
    layout l = layout_of(w);
    uint32_t n = (w[H_CODE] + 1u) & ~1u; /* a module starts on a whole word */
    place to;
    if (n > MOD_CODE_WORDS - code_used || n_classes >= MOD_LOADS_MAX)
        return 0;
    to.data = (uint32_t *)mem_alloc((w[H_DATA] + w[H_BSS]) * (uint32_t)sizeof(uint32_t), MEM_INT);
    if (!to.data)
        return 0;
    to.code = mod_code_data() + code_words(code_used);
    to.bases[BASE_CODE] = mod_code_address() + code_used;
    to.bases[BASE_DATA] = (uint32_t)(uintptr_t)to.data;
    code_used += n;
    mem_copy(to.code, w + HEADER_WORDS, l.data - HEADER_WORDS);
    mem_copy(to.data, w + l.data, w[H_DATA]);
    relocate(w, &l, &to);
    mod_code_changed();
    return mod_class_at(to.data + w[H_CLASS], &classes[n_classes]) ? &classes[n_classes++] : 0;
}
