/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * The fuzzer's own loop (fuzz.h): it changes scripts at random and keeps those that reach code no
 * earlier one has reached (gcc -fsanitize-coverage=trace-pc; without it, nothing is kept).
 *
 *   engine-fuzz LIMIT SEED [FILE...]   runs the files, then new scripts: so many, or for so many
 *                                      seconds (60s)
 *
 * A script that fails is written to engine-fuzz-SEED.txt, one action a line: add it to regressions/. */
#include <sanitizer/common_interface_defs.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include "fuzz.h"
#include "module.h"

/* The checks ask for the functions of C11 Annex K, which the C library here does not have, and do not
 * know the hook of the compiler that this program defines. */
/* NOLINTBEGIN(clang-analyzer-security.insecureAPI.*,bugprone-reserved-identifier,cert-dcl*,clang-diagnostic-unknown-attributes) */

#define CORPUS_MAX  4096u
#define PLACES      65536u

static script corpus[CORPUS_MAX], now;
static uint32_t n_corpus, seed;
static unsigned long runs; /* new scripts */

/* TRLC-LINKS: REQ-FW-230 */
uint32_t next_random(uint32_t *state)
{
    uint32_t x = *state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    return *state = x;
}

/* ---- coverage ---- */

static unsigned char seen[PLACES], hits[PLACES];

void __sanitizer_cov_trace_pc(void);

/* Called by the compiler's instrumentation at the start of every basic block. */
/* TRLC-LINKS: REQ-FW-230 */
__attribute__((no_sanitize_coverage)) void __sanitizer_cov_trace_pc(void)
{
    size_t place = (size_t)__builtin_return_address(0) - (size_t)&script_run;
    unsigned char *h = &hits[place % PLACES];
    if (*h < 255u)
        (*h)++;
}

/* The size class of a count: 1, 2, 3, 4.., 8.., 16.., 32.., 128 and more. */
/* TRLC-LINKS: REQ-FW-230 */
static unsigned char class_of(unsigned char n)
{
    static const unsigned char least[] = {1, 2, 3, 4, 8, 16, 32, 128};
    unsigned char bits = 0;
    uint32_t k;
    for (k = 0; k < sizeof(least); k++)
        if (n >= least[k])
            bits = (unsigned char)(1u << k);
    return bits;
}

/* Whether the last run has reached something new. */
/* TRLC-LINKS: REQ-FW-230 */
static int is_new(void)
{
    uint32_t k;
    int found = 0;
    for (k = 0; k < PLACES; k++) {
        unsigned char c = hits[k] ? class_of(hits[k]) : 0;
        found |= (c & ~seen[k]) != 0;
        seen[k] |= c;
    }
    return found;
}

/* TRLC-LINKS: REQ-FW-230 */
static uint32_t places(void)
{
    uint32_t k, n = 0;
    for (k = 0; k < PLACES; k++)
        n += seen[k] != 0u;
    return n;
}

/* ---- changes ---- */

static uint32_t rnd;

/* TRLC-LINKS: REQ-FW-230 */
static uint32_t below(uint32_t n) { return next_random(&rnd) % n; }

/* Numbers near the limits of the format, of a word and of a product. */
/* TRLC-LINKS: REQ-FW-230 */
static uint32_t number(void)
{
    static const uint32_t edges[] = {
        0u, 12u, 16u, 32u, 40u, 64u, 256u, 512u, 0x4000u, 0x4001u, 0x7000u, 0x8000u, 0x10000u,
        0x100000u, 0x15555555u, 0x2AAAAAABu, 0x40000000u, 0x55555556u, 0x7FFFFFFFu, 0x80000000u,
        0xAAAAAAABu, 0xFFFFFFF0u, 0xFFFFFFFFu, 0x01110000u, 0x01010000u, 0x04000000u, 0x06200000u};
    uint32_t edge = edges[below(sizeof(edges) / sizeof(edges[0]))];
    switch (below(4)) {
    case 0: return below(16);
    case 1: return edge + below(5) - 2u;
    case 2: return next_random(&rnd) >> below(32);
    default: return below(256);
    }
}

/* TRLC-LINKS: REQ-FW-230 */
static action any_action(void)
{
    static const uint32_t ops[] = {0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x10,
                                   0x12, 0x13, 0x14, 0x15, 0x18, 0x19, 0x1A, 0x1B, 0x1C, 0x20,
                                   0x21, 0x22, 0x23, 0x28, 0x29, 0x7E, 0x02, 0x03, 0x05, 0x23};
    action x;
    x.kind = below(N_ACTIONS);
    x.a = number();
    x.b = number();
    x.c = number();
    if (x.kind == ACT_MESSAGE) {
        x.a = ops[below(sizeof(ops) / sizeof(ops[0]))] | below(6) << 8;
        x.b = below(8) ? below(12) : x.b;
        x.c = below(2) ? below(6) : x.c;
    } else if (x.kind == ACT_SEND) {
        x.a = 1u + below(4);
        x.c = below(4) ? 0u : below(16);
    } else if (x.kind == ACT_BEGIN) { /* often one without words */
        x.a = 1u + below(4);
        x.b = below(4) ? RES_MODULE : x.b;
        x.c = below(3) ? 1u : x.c;
    } else if (x.kind == ACT_ADD) {
        x.a = below(6);
        x.c = below(3) ? 0x4001u + below(4) : below(10);
    }
    return x;
}

/* TRLC-LINKS: REQ-FW-230 */
static void insert(script *s, uint32_t at, action x)
{
    if (s->n == SCRIPT_MAX)
        s->n--;
    at = at < s->n ? at : s->n;
    memmove(&s->act[at + 1u], &s->act[at], (s->n - at) * sizeof(x));
    s->act[at] = x;
    s->n++;
}

/* Step k of the load of a resource: begin, two parts, end. */
/* TRLC-LINKS: REQ-FW-230, REQ-FW-209 */
static action load_step(uint32_t id, uint32_t k)
{
    static const uint32_t kinds[] = {ACT_OPEN, ACT_PART, ACT_PART, ACT_END};
    action x = {kinds[k], id, below(2) ? below(6) : 0u, below(2) ? below(40) : 0u};
    return x;
}

/* Modules 1 to 3, as large as the format allows: together they need more code or data than there is. */
/* TRLC-LINKS: REQ-FW-230, REQ-FW-202 */
static uint32_t insert_large(script *s, uint32_t at)
{
    uint32_t k;
    for (k = 0; k < 3u; k++) {
        action build = {ACT_IMAGE, k, next_random(&rnd), 1u};
        action load = {ACT_SEND, 1u + k, k, 0u};
        action add = {ACT_ADD, 8u + k, 0u, 0x4001u + k};
        insert(s, at++, build);
        insert(s, at++, load);
        insert(s, at++, add);
    }
    return at;
}

/* The same nodes again and again: the memory for modules runs out, and what comes after that must find
 * the engine as it was. */
/* TRLC-LINKS: REQ-FW-230, REQ-FW-202 */
static void insert_nodes(script *s, uint32_t at)
{
    uint32_t k, type = 0x4001u + below(4), n = 1u + below(8);
    if (!below(3))
        at = insert_large(s, at);
    for (k = 0; k < n; k++) {
        action x = {ACT_ADD, below(32), 0u, below(3) ? type : 0x4001u + below(4)};
        insert(s, at + k, x);
    }
}

/* Up to three loads among each other, in either bank, perhaps of one resource; steps may be missing. */
/* TRLC-LINKS: REQ-FW-230, REQ-FW-209 */
static void insert_loads(script *s, uint32_t at)
{
    uint32_t ids[3], next[3] = {0}, k, turn;
    for (k = 0; k < 3u; k++)
        ids[k] = 1u + below(3) + (below(4) ? 0u : 32u);
    for (turn = 0; turn < 12u; turn++) {
        k = below(3);
        if (next[k] < 4u && below(5))
            insert(s, at++, load_step(ids[k], next[k]));
        next[k]++;
    }
}

/* TRLC-LINKS: REQ-FW-230 */
static void drop(script *s, uint32_t at)
{
    s->n--;
    memmove(&s->act[at], &s->act[at + 1u], (s->n - at) * sizeof(s->act[0]));
}

/* The end of s becomes that of another script. */
/* TRLC-LINKS: REQ-FW-230 */
static void cross(script *s, const script *other)
{
    uint32_t from = other->n ? below(other->n) : 0u, at = below(s->n + 1u);
    for (s->n = at; from < other->n && s->n < SCRIPT_MAX; from++)
        s->act[s->n++] = other->act[from];
}

/* TRLC-LINKS: REQ-FW-230 */
static void change(script *s)
{
    uint32_t at = below(s->n + 1u);
    action *x = &s->act[at < s->n ? at : 0u];
    switch (s->n ? below(9) : 0u) {
    case 1: drop(s, below(s->n)); break;
    case 2: x->a = number(); break;
    case 3: x->b = number(); break;
    case 4: x->c = number(); break;
    case 5: insert(s, below(s->n + 1u), *x); break;
    case 6: cross(s, &corpus[below(n_corpus)]); break;
    case 7: insert_loads(s, at); break;
    case 8: insert_nodes(s, at); break;
    default: insert(s, at, any_action());
    }
}

/* ---- runs ---- */

/* TRLC-LINKS: REQ-FW-230 */
static void save(void)
{
    char name[40];
    uint32_t k;
    FILE *f;
    (void)snprintf(name, sizeof(name), "engine-fuzz-%u.txt", seed);
    f = fopen(name, "w");
    for (k = 0; f && k < now.n; k++)
        (void)fprintf(f, "%u 0x%X 0x%X 0x%X\n", now.act[k].kind, now.act[k].a, now.act[k].b,
                      now.act[k].c);
    if (f)
        (void)fclose(f);
    (void)fprintf(stderr, "engine-fuzz: after %lu runs, the script is in %s\n", runs, name);
}

/* TRLC-LINKS: REQ-FW-230 */
void fault(const char *what)
{
    (void)fprintf(stderr, "engine-fuzz: %s\n", what);
    save();
    abort();
}

/* TRLC-LINKS: REQ-FW-230 */
static void run(void)
{
    memset(hits, 0, sizeof(hits));
    script_run(&now);
    if (is_new() && n_corpus < CORPUS_MAX)
        corpus[n_corpus++] = now;
}

/* TRLC-LINKS: REQ-FW-230 */
static void run_file(const char *name)
{
    char line[128], *at;
    FILE *f = fopen(name, "r");
    if (!f)
        fault(name);
    now.n = 0;
    while (now.n < SCRIPT_MAX && fgets(line, sizeof(line), f)) {
        action *x = &now.act[now.n++];
        x->kind = (uint32_t)strtoul(line, &at, 0);
        x->a = (uint32_t)strtoul(at, &at, 0);
        x->b = (uint32_t)strtoul(at, &at, 0);
        x->c = (uint32_t)strtoul(at, &at, 0);
    }
    (void)fclose(f);
    run();
}

/* TRLC-LINKS: REQ-FW-230 */
static void run_until(const char *limit)
{
    char *unit;
    unsigned long most = strtoul(limit, &unit, 10);
    time_t start = time(0);
    uint32_t k;
    for (; *unit == 's' ? time(0) < start + (time_t)most : runs < most; runs++) {
        now = corpus[below(n_corpus)];
        for (k = 1u + below(6); k > 0u; k--)
            change(&now);
        run();
    }
}

/* TRLC-LINKS: REQ-FW-230 */
int main(int argc, char **argv)
{
    int k;
    if (argc < 3) {
        (void)fprintf(stderr, "usage: engine-fuzz LIMIT SEED [FILE...]\n");
        return 2;
    }
    __sanitizer_set_death_callback(save);
    seed = (uint32_t)strtoul(argv[2], 0, 10);
    rnd = seed * 2654435769u | 1u;
    n_corpus = 1u; /* the empty script */
    for (k = 3; k < argc; k++)
        run_file(argv[k]);
    run_until(argv[1]);
    printf("engine-fuzz: %d files, %lu runs, %u scripts kept, %u places reached\n", argc - 3, runs,
           n_corpus, places());
    printf("engine-fuzz: no room for a module's code %lu, its data %lu, a state %lu times\n",
           no_room[NO_CODE], no_room[NO_DATA], no_room[NO_STATE]);
    return 0;
}

/* NOLINTEND(clang-analyzer-security.insecureAPI.*,bugprone-reserved-identifier,cert-dcl*,clang-diagnostic-unknown-attributes) */
