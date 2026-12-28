/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * The resource store: sound modules, impulse responses and models from the host. Ids are
 * 1 + slot + 32 x bank (docs/dsp-protocol.md): the host fills one bank for the next preset
 * while the other plays, and frees a bank's ids before it uses it again.
 */
#include "dmath.h"
#include "engine.h"
#include "module.h"
#include "proto.h"

typedef struct resource {
    uint32_t kind, words;
    uint32_t used, done;  /* words received; all of them, and good */
    uint32_t serial;      /* its number among all that have begun */
    uint32_t sum;         /* of a module that passed the check */
    uint32_t *data;       /* 0: this entry is free */
    const blk_class *cls; /* the class of a module, once the present graph has loaded it */
} resource;

static resource res_tab[ENGINE_MAX_RES]; /* of id 1, 2, .. */
static uint32_t n_begun;

/* TRLC-LINKS: REQ-FW-209 */
static uint32_t res_bank(uint32_t id)
{
    return ((id - 1u) >> 5) & 1u;
}

/* A bank without resources gets its memory back. */
/* TRLC-LINKS: REQ-FW-209 */
static void res_bank_check(uint32_t bank)
{
    uint32_t i;
    for (i = 0; i < ENGINE_MAX_RES; i++)
        if (res_tab[i].data && res_bank(i + 1u) == bank)
            return;
    res_bank_reset(bank);
}

/* Sounds ask for their items in every block: the entry follows from the id, without a search. */
/* TRLC-LINKS: REQ-FW-209 */
static resource *res_find(uint32_t id)
{
    resource *r = &res_tab[(id - 1u) % ENGINE_MAX_RES];
    return id - 1u < ENGINE_MAX_RES && r->data ? r : 0;
}

/* TRLC-LINKS: REQ-FW-209, REQ-FW-201 */
static void release(resource *r)
{
    mod_check_forget((uint32_t)(r - res_tab) + 1u);
    r->data = 0;
}

/* TRLC-LINKS: REQ-FW-209 */
void res_reset_all(void)
{
    uint32_t i;
    for (i = 0; i < ENGINE_MAX_RES; i++)
        release(&res_tab[i]);
    res_reset();
}

/* (One without words would have the address of the next one.) */
/* TRLC-LINKS: REQ-FW-209, REQ-FW-201 */
uint32_t res_begin(uint32_t id, uint32_t kind, uint32_t words)
{
    resource *r;
    if (id == 0u || id > ENGINE_MAX_RES || words == 0u)
        return ST_BAD_ARG;
    (void)res_free(id); /* replaced */
    r = &res_tab[id - 1u];
    r->data = (uint32_t *)res_alloc(words, res_bank(id));
    if (!r->data)
        return ST_NO_MEMORY;
    r->kind = kind;
    r->words = words;
    r->used = 0;
    r->done = 0;
    r->serial = ++n_begun;
    r->cls = 0;
    if (kind == RES_MODULE)
        mod_check_begin(id, r->data, words);
    return ST_OK;
}

/* The data comes in order: a chunk starts at or before the words received so far, so nothing
 * of a resource that had these words before (the banks are not cleared) can be read. The words
 * of a module are checked as they come, so each comes once. */
/* TRLC-LINKS: REQ-FW-209, REQ-FW-201 */
uint32_t res_data(uint32_t id, uint32_t off, const uint32_t *w, uint32_t n)
{
    resource *r = res_find(id);
    /* (no off + n: it could wrap) */
    if (!r || off > r->used || n > r->words - off || r->done)
        return ST_BAD_ARG;
    if (r->kind == RES_MODULE && off != r->used)
        return ST_BAD_ARG;
    mem_copy(r->data + off, w, n);
    if (off + n > r->used)
        r->used = off + n;
    if (r->kind == RES_MODULE)
        mod_check_words(id, r->used);
    return ST_OK;
}

/* TRLC-LINKS: REQ-FW-209, REQ-FW-201, REQ-FW-220 */
uint32_t res_end(uint32_t id)
{
    resource *r = res_find(id);
    if (!r || r->done)
        return ST_BAD_ARG;
    if (r->used != r->words) {
        (void)res_free(id); /* a part was refused or never sent */
        return r->kind == RES_MODULE ? ST_BAD_MODULE : ST_BAD_ARG;
    }
    if (r->kind == RES_MODULE && mod_check_waits())
        return LATER; /* the main loop is still at it */
    if (r->kind == RES_MODULE && !mod_check_end(id)) {
        (void)res_free(id);
        return ST_BAD_MODULE;
    }
    r->sum = mod_check_sum();
    r->done = 1;
    return ST_OK;
}

/* TRLC-LINKS: REQ-FW-209 */
uint32_t res_free(uint32_t id)
{
    resource *r;
    if (id == PROTO_NONE) {
        res_reset_all();
        return ST_OK;
    }
    r = res_find(id);
    if (r)
        release(r);
    res_bank_check(res_bank(id));
    return ST_OK;
}

/* TRLC-LINKS: REQ-FW-209, REQ-FW-228 */
uint32_t res_begun(void) { return n_begun; }

/* TRLC-LINKS: REQ-FW-207, REQ-FW-209 */
uint32_t res_serial(uint32_t id)
{
    const resource *r = res_find(id);
    return r ? r->serial : 0u;
}

/* TRLC-LINKS: REQ-FW-209 */
const uint32_t *res_get(uint32_t id, uint32_t *words)
{
    resource *r = res_find(id);
    if (!r || !r->done)
        return 0;
    if (words)
        *words = r->used; /* the words received, at most the declared */
    return r->data;
}

/* TRLC-LINKS: REQ-FW-209 */
const float *mod_resource(uint32_t id, uint32_t kind, uint32_t *words)
{
    resource *r = res_find(id);
    const void *data = r && r->kind == kind ? res_get(id, words) : 0;
    return data;
}

/* The classes of the last graph are gone with its memory. */
/* TRLC-LINKS: REQ-FW-203 */
void res_forget_classes(void)
{
    uint32_t i;
    for (i = 0; i < ENGINE_MAX_RES; i++)
        res_tab[i].cls = 0;
}

/* Only while a graph is built (a playing one takes no node), when no block is held up and no sound runs between
 * the sum and the loading. */
/* TRLC-LINKS: REQ-FW-202, REQ-FW-201 */
static const blk_class *load(const resource *r, uint32_t *status)
{
    const blk_class *cls;
    *status = ST_BAD_MODULE;
    if (mod_sum(0, r->data, r->used) != r->sum)
        return 0;
    cls = mod_load(r->data);
    *status = cls ? ST_OK : ST_NO_MEMORY;
    return cls;
}

/* TRLC-LINKS: REQ-FW-202 */
const blk_class *res_class(uint32_t id, uint32_t *status)
{
    resource *r = res_find(id);
    *status = ST_BAD_TYPE;
    if (!r || !r->done || r->kind != RES_MODULE)
        return 0;
    *status = ST_OK;
    if (!r->cls)
        r->cls = load(r, status);
    return r->cls;
}
