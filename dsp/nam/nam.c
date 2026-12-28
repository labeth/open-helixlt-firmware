/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * The neural amp, a service of the engine to modules (block.h mod_nam_*): NAM WaveNets with weights
 * loaded at run time, on open-helixlt-sounds' shared WaveNet kernels and relocatable instance
 * images (sound_dsp::wload): "nano" (~12 % of a DSP), "feather" (~39 %, 21K words of state) and
 * "4x7-2x3" (4 channels, dilations 1..64, then 2 channels, dilations 128, 256, 512; ~8 %). The
 * model item says which (its ARCH chunk).
 *
 * The item is an .ohm file as the host has it (open-helixlt-sounds docs/formats.md section 4:
 * architecture header, ARCH descriptor, f32 tensors in NAM order); a model of another
 * architecture, or with quantised tensors, is refused. One instance per DSP: image bank 2 (weights,
 * read over the PM bus) is static in internal block 2, bank 1 (history, context) and bank 3 come
 * from the block arena in block 3.
 *
 * Set-up of a model (the image's recipe): zero the banks, write the nonzero initial words,
 * relocate, fill the weight regions. The build host has no kernel: it passes the input through.
 */
#include "block.h"
#include "dmath.h"
#include "engine.h"
#include "nam_nano_sizes.h"
#include "nam_feather_sizes.h"
#include "nam_n4x7_2x3_sizes.h"
#include "nam_nano_img.inc"
#include "nam_feather_img.inc"
#include "nam_n4x7_2x3_img.inc"

#ifdef DSP_HOST
/* the kernels are SHARC assembly; the host build only checks parsing and placement */
#define wn_run 0
#define wnf_run 0
#define wnc_run 0
#else
void wn_run(uint32_t *ctx, const float *x, float *y);
void wnf_run(uint32_t *ctx, const float *x, float *y);
void wnc_run(uint32_t *ctx, const float *x, float *y);
#endif
void wl_load(const uint32_t *map, const uint32_t *regions, const float *w, int hs);
void wl_reloc(const uint32_t *relocs, int n, const uint32_t *bases);

/* One architecture: its .ohm ARCH descriptor, image and kernel. */
typedef struct nam_arch {
    const uint32_t *arch;
    uint32_t arch_words, weights, frames, b1, b2, b3, init_nz;
    const uint32_t *init, *relocs, *map;
    uint32_t nrelocs, nsyms;
    uint32_t *const *syms;
    uint32_t head_scale, ctx_bank, ctx_off, reg_bank, reg_off;
    void (*run)(uint32_t *ctx, const float *x, float *y);
} nam_arch;

#define ARCH(P, p, fn)                                                                        \
    {p##_arch, P##_ARCH_WORDS, P##_WEIGHTS, P##_FRAMES_WORD, P##_BANK1_WORDS, P##_BANK2_WORDS, \
     P##_BANK3_WORDS, P##_INIT_NZ, p##_init_nz, p##_relocs, p##_map, P##_RELOCS, P##_SYMS,     \
     p##_syms, P##_HEAD_SCALE, P##_CTX_BANK, P##_CTX_OFFSET, P##_REGIONS_BANK,                 \
     P##_REGIONS_OFFSET, fn}
static const nam_arch nam_archs[] = {
    ARCH(NAM_NANO, nam_nano, wn_run),
    ARCH(NAM_FEATHER, nam_feather, wnf_run),
    ARCH(NAM_N4X7_2X3, nam_n4x7_2x3, wnc_run),
};
#define N_ARCHS (sizeof(nam_archs) / sizeof(nam_archs[0]))
#define W_MAX (NAM_FEATHER_WEIGHTS > NAM_NANO_WEIGHTS ? NAM_FEATHER_WEIGHTS : NAM_NANO_WEIGHTS)
#define B2_MAX (NAM_FEATHER_BANK2_WORDS > NAM_NANO_BANK2_WORDS ? NAM_FEATHER_BANK2_WORDS : NAM_NANO_BANK2_WORDS)
/* the 4x7-2x3 model (622 weights) and its banks are smaller than nano's and feather's */
typedef char nam_c_fits[NAM_N4X7_2X3_WEIGHTS <= W_MAX && NAM_N4X7_2X3_BANK2_WORDS <= NAM_FEATHER_BANK2_WORDS ? 1 : -1];

#define N_BANKS 5u /* 0 and 4 are unused */
#define N_SYMS  8u

/* The addresses and lengths that a kernel goes by lie together in bank 1: first the descriptors of the layers,
 * then, behind the histories, those of the head and the context. */
typedef struct {
    const uint32_t *w;
    uint32_t words;
} table;
#define N_TABLES  2u
#define TABLE_GAP 64u /* no table has as many zeros in a row; between the two there are more */

typedef struct nam_st {
    const nam_arch *a;         /* what runs, 0 = nothing */
    const nam_arch *alloc_for; /* the architecture banks 1 and 3 were allocated for */
    uint32_t *bank[N_BANKS];
    uint32_t *ctx;
    float gin, gout; /* the model's own gains */
    uint32_t item;    /* the model's item (res_serial) */
    uint32_t settled; /* layers whose history holds the response to silence */
    uint32_t settling; /* until all do, the output is muted */
    uint32_t fade_in; /* the first block after that fades in */
    float x[DSP_BLOCK];
    table tables[N_TABLES];
    uint32_t sum; /* of the tables, after the kernel ran */
} nam_st;

/* The one instance. (Not in the block arena, beside the states of the sounds: the kernel is called through it.) */
static nam_st amp;
static uint32_t bank2[B2_MAX + 2u];
/* The weights of the item being loaded, in the order the image wants them (DDR2: read once). */
#ifndef DSP_HOST
__attribute__((section(".extbss")))
#endif
static float nam_w[W_MAX];
static uint32_t nam_taken;

/* Samples of a step of settle(): even, as the kernels want it, and few, so that a step is short. */
#define SETTLE_FRAMES 4u

/* Words of an architecture before its layer arrays, of an array before its dilations, and where an
 * array has its channels and the number of its layers. */
#define ARCH_HEAD  2u
#define ARRAY_HEAD 9u
#define A_CHANNELS 3u
#define A_LAYERS   8u
/* A layer array in a context: four words, then the address of a descriptor for each layer, which
 * starts with the address and the words of the layer's history ring and the next word to write. */
#define CTX_HEAD 4u
typedef struct {
    float *ring;
    uint32_t words;
    float *next;
} layer;

#define TAG(a, b, c, d) ((uint32_t)(a) | (uint32_t)(b) << 8 | (uint32_t)(c) << 16 | (uint32_t)(d) << 24)

/* Chunks of an .ohm item, and the words of an entry of TENS. */
typedef struct {
    const uint32_t *w;
    uint32_t n;
} chunk;
#define TENSOR_WORDS 10u

/* TRLC-LINKS: REQ-FW-207 */
void nam_release(void)
{
    static const nam_st blank;
    nam_taken = 0;
    amp = blank; /* its banks were in the arena */
}

/* TRLC-LINKS: REQ-FW-207 */
void *mod_nam_new(void)
{
    if (nam_taken)
        return 0;
    nam_taken = 1u;
    return &amp;
}

/* A chunk of the item f; w = 0 when it is missing or lies outside. */
/* TRLC-LINKS: REQ-FW-207 */
static chunk ohm_chunk(const uint32_t *f, uint32_t words, uint32_t tag)
{
    chunk c = {0, 0};
    const uint32_t *e;
    uint32_t k;
    for (k = 0; k < f[2]; k++) {
        e = f + 8u + 4u * k;
        if (e[0] != tag || ((e[1] | e[2]) & 3u) || e[1] / 4u + e[2] / 4u > words)
            continue;
        c.w = f + e[1] / 4u;
        c.n = e[2] / 4u;
        break;
    }
    return c;
}

/* The descriptor ar is that of architecture a (word 1, the head scale, is a weight). */
/* TRLC-LINKS: REQ-FW-207 */
static int same_arch(const nam_arch *a, chunk ar)
{
    uint32_t k;
    if (ar.n != a->arch_words)
        return 0;
    for (k = 0; k < ar.n; k++)
        if (k != 1u && ar.w[k] != a->arch[k])
            return 0;
    return 1;
}

/* TRLC-LINKS: REQ-FW-207 */
static const nam_arch *find_arch(uint32_t weights, chunk ar)
{
    uint32_t j;
    for (j = 0; j < N_ARCHS; j++)
        if (weights == nam_archs[j].weights - 1u && same_arch(&nam_archs[j], ar))
            return &nam_archs[j];
    return 0;
}

/* Copies n finite values; 0 when one is not. */
/* TRLC-LINKS: REQ-FW-207 */
static int copy_finite(float *to, const uint32_t *from, uint32_t n)
{
    uint32_t i;
    for (i = 0; i < n; i++) {
        to[i] = u2f(from[i]);
        if (!dm_finite(to[i]))
            return 0;
    }
    return 1;
}

/* The f32 tensors, in their order, into nam_w: exactly `weights` values. */
/* TRLC-LINKS: REQ-FW-207 */
static int copy_tensors(chunk tens, chunk data, uint32_t weights)
{
    uint32_t k, off, n, got = 0;
    const uint32_t *e;
    if (tens.n < 1u || !data.w || tens.w[0] > (tens.n - 1u) / TENSOR_WORDS)
        return 0;
    for (k = 0; k < tens.w[0]; k++) {
        e = tens.w + 1u + TENSOR_WORDS * k;
        off = e[7] / 4u;
        n = e[8] / 4u;
        if (e[3] != 0u || (e[7] & 3u) || off + n > data.n || got + n > weights)
            return 0;
        if (!copy_finite(nam_w + got, data.w + off, n))
            return 0;
        got += n;
    }
    return got == weights;
}

/* The gain of a value in dB, within a range that keeps the samples finite. */
/* TRLC-LINKS: REQ-FW-207 */
static float own_gain(float db)
{
    return dm_db2lin(dm_clamp(db, -40.0f, 40.0f));
}

/* Reads an item: its weights into nam_w (the head scale last, as NAM has it), its gains into
 * s; the architecture it runs on, 0 when it is refused. */
/* TRLC-LINKS: REQ-FW-207 */
static const nam_arch *read_item(nam_st *s, const uint32_t *f, uint32_t words)
{
    chunk hd, ar, da;
    const nam_arch *a;
    float db[2];
    if (words < 8u || f[0] != TAG('O', 'H', 'S', 'M') || (f[1] & 0xFFFFu) != 1u)
        return 0;
    if (f[2] > 64u || 8u + 4u * f[2] > words)
        return 0;
    hd = ohm_chunk(f, words, TAG('M', 'D', 'H', 'D'));
    ar = ohm_chunk(f, words, TAG('A', 'R', 'C', 'H'));
    da = ohm_chunk(f, words, TAG('D', 'A', 'T', 'A'));
    if (hd.n < 16u || hd.w[0] != 1u || hd.w[1] != 1u)
        return 0;
    a = find_arch(hd.w[6], ar);
    if (!a || !copy_tensors(ohm_chunk(f, words, TAG('T', 'E', 'N', 'S')), da, a->weights - 1u))
        return 0;
    if (!copy_finite(db, hd.w + 8, 2u))
        return 0;
    s->gin = own_gain(db[0]);
    s->gout = own_gain(db[1]);
    return copy_finite(&nam_w[a->weights - 1u], &ar.w[1], 1u) ? a : 0;
}

/* Banks 1 and 3 for architecture a, taken once per graph and architecture. */
/* TRLC-LINKS: REQ-FW-207 */
static int take_banks(nam_st *s, const nam_arch *a)
{
    if (s->alloc_for == a)
        return 1;
    s->alloc_for = 0;
    s->bank[1] = (uint32_t *)mem_alloc(a->b1 * (uint32_t)sizeof(uint32_t), MEM_INT);
    s->bank[3] = a->b3 ? (uint32_t *)mem_alloc(a->b3 * (uint32_t)sizeof(uint32_t), MEM_INT) : 0;
    if (!s->bank[1] || (a->b3 && !s->bank[3]))
        return 0;
    s->alloc_for = a;
    return 1;
}

#ifndef DSP_HOST
/* The bank 1 lies beside the states of sounds. Words that one of them has changed there would send the kernel
 * anywhere, so their sum is formed after the kernel ran and before it runs again. */
/* TRLC-LINKS: REQ-FW-207, REQ-FW-055 */
static uint32_t sum_tables(const nam_st *s)
{
    uint32_t sum = 0, k;
    for (k = 0; k < N_TABLES; k++)
        sum += mem_sum(s->tables[k].w, s->tables[k].words);
    return sum;
}

/* The tables of architecture a: the words that its image sets, in rising order, all in bank 1. */
/* TRLC-LINKS: REQ-FW-207, REQ-FW-055 */
static void find_tables(nam_st *s, const nam_arch *a)
{
    const uint32_t *e = a->init, *end = a->init + 3u * a->init_nz;
    uint32_t k, first;
    for (k = 0; k < N_TABLES; k++) {
        first = e[1];
        for (e += 3; e < end && e[1] - e[-2] < TABLE_GAP; e += 3) {
        }
        s->tables[k].w = s->bank[1] + first;
        s->tables[k].words = e[-2] + 1u - first;
    }
    s->sum = sum_tables(s);
}
#endif

/* Places the instance image of architecture a in the banks and relocates it. */
/* TRLC-LINKS: REQ-FW-207 */
static void place_image(nam_st *s, const nam_arch *a)
{
    const uint32_t *e;
    uint32_t i, bases[N_BANKS + N_SYMS];
    s->bank[2] = bank2;
    mem_zero(s->bank[1], a->b1);
    mem_zero(s->bank[2], a->b2);
    if (s->bank[3])
        mem_zero(s->bank[3], a->b3);
    for (i = 0; i < a->init_nz; i++) {
        e = &a->init[3u * i];
        s->bank[e[0]][e[1]] = e[2];
    }
    for (i = 0; i < N_BANKS; i++)
        bases[i] = (uint32_t)(uintptr_t)s->bank[i];
    for (i = 0; i < a->nsyms && i < N_SYMS; i++)
        bases[N_BANKS + i] = (uint32_t)(uintptr_t)a->syms[i];
#ifndef DSP_HOST
    wl_reloc(a->relocs, (int)a->nrelocs, bases);
    wl_load(a->map, s->bank[a->reg_bank] + a->reg_off, nam_w, (int)a->head_scale);
#else
    (void)bases; /* the build host checks the placement only */
#endif
    s->ctx = s->bank[a->ctx_bank] + a->ctx_off;
#ifndef DSP_HOST
    find_tables(s, a);
#endif
}

/* y = the model's output for the n samples x. A model whose tables were changed is gone (counted in g_eng.dropped):
 * 0, and the input goes through until a model is loaded again. */
/* TRLC-LINKS: REQ-FW-207, REQ-FW-055 */
static int run_model(nam_st *s, const float *x, float *y, uint32_t n)
{
#ifndef DSP_HOST
    if (sum_tables(s) != s->sum) {
        s->a = 0;
        g_eng.dropped++;
        return 0;
    }
    s->ctx[s->a->frames] = n;
    s->a->run(s->ctx, x, y);
    s->sum = sum_tables(s);
#else
    (void)s;
    eng_copy(y, x, n);
#endif
    return 1;
}

#ifndef DSP_HOST
/* Layer k of the model and the words of a frame of its history (its channels, padded to an even
 * number); 0 after the last. */
/* TRLC-LINKS: REQ-FW-224 */
static const layer *layer_of(const nam_st *s, uint32_t k, uint32_t *frame)
{
    const uint32_t *a = s->a->arch + ARCH_HEAD, *end = s->a->arch + s->a->arch_words, *c = s->ctx;
    for (; a < end; a += ARRAY_HEAD + a[A_LAYERS]) {
        if (k < a[A_LAYERS]) {
            *frame = (a[A_CHANNELS] + 1u) & ~1u;
            return (const layer *)(uintptr_t)c[CTX_HEAD + k];
        }
        k -= a[A_LAYERS];
        c += CTX_HEAD + a[A_LAYERS];
    }
    return 0;
}

/* Fills the ring of a layer with the frame that was written last. */
/* TRLC-LINKS: REQ-FW-224 */
static void spread(const layer *l, uint32_t frame)
{
    const float *last = (l->next == l->ring ? l->ring + l->words : l->next) - frame;
    uint32_t i;
    for (i = 0; i < frame; i++)
        l->ring[i] = last[i];
    for (; i < l->words; i++)
        l->ring[i] = l->ring[i - frame];
}
#endif

/* NAM pads a model's input with a receptive field of zeros (its layer histories then hold the
 * response to silence, which the biases make nonzero); a freshly placed image has all-zero
 * histories, a start-up transient of up to 10x the signal's RMS. That response is constant, so it
 * needs no receptive field of silence: a layer whose predecessors have settled gets its own constant
 * in a few samples, and spread() gives it to the whole history. One layer a step; 1 when all have. */
/* TRLC-LINKS: REQ-FW-224 */
static uint32_t settle(nam_st *s)
{
#ifndef DSP_HOST
    static const float silence[SETTLE_FRAMES];
    float y[SETTLE_FRAMES];
    uint32_t frame = 0;
    const layer *l = layer_of(s, s->settled, &frame);
    if (l) {
        if (!run_model(s, silence, y, SETTLE_FRAMES))
            return 0;
        spread(l, frame);
        s->settled++;
        return NAM_MORE;
    }
#endif
    s->settling = 0;
    return 1;
}

/* TRLC-LINKS: REQ-FW-207, REQ-FW-224 */
uint32_t mod_nam_load(void *h, uint32_t id)
{
    nam_st *s = &amp;
    uint32_t words = 0;
    const void *item;
    const nam_arch *a;
    if (h != s || !nam_taken)
        return 0;
    if (s->settling && s->item == res_serial(id))
        return settle(s);
    item = mod_resource(id, RES_MODEL, &words);
    a = item ? read_item(s, item, words) : 0;
    s->a = 0;
    s->settling = 0;
    if (!a || !take_banks(s, a))
        return 0;
    place_image(s, a);
    s->a = a;
    s->item = res_serial(id);
    s->settled = 0;
    s->settling = 1u;
    s->fade_in = 1u;
    return NAM_MORE;
}

/* TRLC-LINKS: REQ-FW-207, REQ-FW-224 */
void mod_nam_run(void *h, const float *x, float *y)
{
    nam_st *s = &amp;
    uint32_t i;
    float g, d = 0.0f;
    if (h != s || !s->a) {
        eng_copy(y, x, DSP_BLOCK);
        return;
    }
    if (s->settling) { /* (a module that does not wait for its model) */
        mem_zero(y, DSP_BLOCK);
        return;
    }
    for (i = 0; i < DSP_BLOCK; i++)
        s->x[i] = x[i] * s->gin;
    if (!run_model(s, s->x, y, DSP_BLOCK)) {
        eng_copy(y, x, DSP_BLOCK);
        return;
    }
    g = s->gout;
    if (s->fade_in) {
        s->fade_in = 0;
        d = g / (float)DSP_BLOCK;
        g = 0.0f;
    }
    for (i = 0; i < DSP_BLOCK; i++) {
        g += d;
        y[i] *= g;
    }
}
