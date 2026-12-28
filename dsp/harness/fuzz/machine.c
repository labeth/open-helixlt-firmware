/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * The machine of the fuzzer (fuzz.h), in place of engine/platform.c: the code arena, which must
 * change only where a module goes, and functions that stand for the code of modules. */
#include <string.h>
#include "arena.h"
#include "engine.h"
#include "fuzz.h"
#include "module.h"
#include "proto.h"

#define CODE_DATA_WORDS (3u * MOD_CODE_WORDS / 2u)
#define CODE_ADDRESS    0x8C100u /* as on the board */
#define IMPORTS         128u

const uint32_t mod_imports[IMPORTS] = {0xAC000u};
const uint32_t mod_import_count = IMPORTS;

static uint32_t code[CODE_DATA_WORDS], before[CODE_DATA_WORDS];
static uint32_t loaded; /* instructions of the modules before this one */
static void *amplifier; /* of the present graph */

/* ---- code of modules: what any module may do, on all of its state ---- */

/* TRLC-LINKS: REQ-FW-201 */
static void use_words(uint32_t *w, uint32_t n)
{
    uint32_t k;
    for (k = 0; k < n; k++)
        w[k] += k;
}

/* As many as the class asks for: the engine must have given it no fewer. */
/* TRLC-LINKS: REQ-FW-201 */
static uint32_t state_words(const void *st)
{
    return class_called(st)->state_size / (uint32_t)sizeof(uint32_t);
}

/* TRLC-LINKS: REQ-FW-201 */
static void use_state(void *st) { use_words(st, state_words(st)); }

/* TRLC-LINKS: REQ-FW-201 */
static int init_plain(void *st)
{
    use_state(st);
    return 1;
}

/* TRLC-LINKS: REQ-FW-201 */
static int init_memory(void *st)
{
    void *p = mem_alloc(1000u * (uint32_t)sizeof(uint32_t), MEM_EXT);
    use_state(st);
    if (p)
        use_words(p, 1000u);
    return p != 0;
}

/* TRLC-LINKS: REQ-FW-201 */
static void param_plain(void *st, uint32_t idx, float v)
{
    (void)v;
    if (idx >= BLK_MAX_PARAMS)
        fault("a parameter that no module has");
    use_state(st);
}

/* The amplifier of the graph with item `id`, for one block. */
/* TRLC-LINKS: REQ-FW-201, REQ-FW-207 */
static void play_model(uint32_t id)
{
    static const float in[DSP_BLOCK] = {1.0f};
    float out[DSP_BLOCK];
    if (!amplifier)
        amplifier = mod_nam_new();
    if (!amplifier)
        return;
    while (mod_nam_load(amplifier, id) == NAM_MORE)
        ;
    mod_nam_run(amplifier, in, out);
}

/* TRLC-LINKS: REQ-FW-201 */
static void param_resource(void *st, uint32_t idx, float v)
{
    uint32_t words = 0, k;
    const float *w = mod_resource(idx + 1u, RES_IR, &words);
    for (k = 0; w && k < words; k++)
        v += w[k];
    play_model(idx + 1u);
    param_plain(st, idx, v);
}

/* TRLC-LINKS: REQ-FW-201 */
static void process_plain(void *st, float *const *in, float *const *out, uint32_t n)
{
    const blk_class *cls = class_called(st);
    float sum = 0.1f;
    uint32_t c, k;
    use_state(st);
    for (c = 0; c < cls->n_in; c++)
        for (k = 0; k < n; k++)
            sum += in[c][k];
    for (c = 0; c < cls->n_out; c++)
        for (k = 0; k < n; k++)
            out[c][k] = sum;
}

/* TRLC-LINKS: REQ-FW-201 */
static void send_events(uint32_t n)
{
    uint32_t a[2] = {60u, 0x3F000000u}, k;
    for (k = 0; k < n; k++)
        (void)mod_emit_event(EV_NOTE_ON, a, 2u);
}

/* More events and meters than a block takes. */
/* TRLC-LINKS: REQ-FW-201 */
static void process_events(void *st, float *const *in, float *const *out, uint32_t n)
{
    static const float meters[BLK_MAX_METERS + 1] = {0.5f, -1.0f, 0.0f, 2.0f, 3.0f};
    process_plain(st, in, out, n);
    send_events(20u);
    mod_meters(meters, BLK_MAX_METERS + 1);
}

/* TRLC-LINKS: REQ-FW-201 */
static void process_nan(void *st, float *const *in, float *const *out, uint32_t n)
{
    process_plain(st, in, out, n);
    if (class_called(st)->n_out)
        out[0][n - 1u] = u2f(0x7FC00000u);
}

/* TRLC-LINKS: REQ-FW-201 */
static void event_plain(void *st, uint32_t kind, const uint32_t *a, uint32_t n)
{
    uint32_t k, sum = kind;
    use_state(st);
    for (k = 0; k < n; k++)
        sum += a[k];
    if (sum == 0u)
        mem_zero(st, state_words(st));
}

/* (block.h allows events only in process: the engine must stand it all the same) */
/* TRLC-LINKS: REQ-FW-201 */
static void event_events(void *st, uint32_t kind, const uint32_t *a, uint32_t n)
{
    event_plain(st, kind, a, n);
    send_events(1u);
}

/* TRLC-LINKS: REQ-FW-201 */
static void event_reports(void *st, uint32_t kind, const uint32_t *a, uint32_t n)
{
    event_plain(st, kind, a, n);
    (void)engine_report(MSG_LOG, a, n);
}

/* TRLC-LINKS: REQ-FW-201 */
static void reset_plain(void *st)
{
    mem_zero(st, state_words(st));
}

/* TRLC-LINKS: REQ-FW-201 */
static int idle_plain(void *st)
{
    use_state(st);
    return 0;
}

/* ---- loading ---- */

/* The function's place in the module just loaded. */
/* TRLC-LINKS: REQ-FW-200, REQ-FW-201 */
static uint32_t function_of(uint32_t address)
{
    if (address < CODE_ADDRESS + loaded || address >= CODE_ADDRESS + mod_code_used())
        fault("a function of a class lies outside its module");
    return address - CODE_ADDRESS - loaded;
}

/* (an offset in the image is in words: the loader has added it to the address as it is) */
/* TRLC-LINKS: REQ-FW-200, REQ-FW-201 */
static const blk_param *table_of(const uint32_t *w)
{
    const uint32_t *data = arena_last();
    uint32_t at = w[4] - (uint32_t)(uintptr_t)data, words = arena_last_words();
    if (w[3] == 0u)
        return 0;
    if (w[3] > BLK_MAX_PARAMS || at > words || 4u * w[3] > words - at)
        fault("the parameters of a class lie outside its module");
    return (const blk_param *)(data + at);
}

/* The class at w, with functions of this file in place of the module's. */
/* TRLC-LINKS: REQ-FW-200, REQ-FW-201 */
int mod_class_at(const uint32_t *w, blk_class *to)
{
    static void (*const processes[])(void *, float *const *, float *const *, uint32_t) = {
        process_plain, process_events, process_nan};
    static void (*const events[])(void *, uint32_t, const uint32_t *, uint32_t) = {
        event_plain, event_events, event_reports};
    if (w[1] > BLK_MAX_IO || w[2] > BLK_MAX_IO)
        fault("a class with too many channels");
    to->type = w[0];
    to->n_in = w[1];
    to->n_out = w[2];
    to->n_params = w[3];
    to->params = table_of(w);
    to->state_size = w[5] * (uint32_t)sizeof(uint32_t);
    to->init = function_of(w[6]) % 2u ? init_memory : init_plain;
    to->param = function_of(w[7]) % 2u ? param_resource : param_plain;
    to->process = processes[function_of(w[8]) % 3u];
    to->event = w[9] ? events[function_of(w[9]) % 3u] : 0;
    to->reset = w[10] && function_of(w[10]) < MOD_CODE_WORDS ? reset_plain : 0;
    to->idle = w[11] && function_of(w[11]) < MOD_CODE_WORDS ? idle_plain : 0;
    loaded = mod_code_used();
    return 1;
}

/* ---- the interface of platform.c ---- */

/* TRLC-LINKS: REQ-FW-200 */
uint32_t *mod_code_data(void) { return code; }
/* TRLC-LINKS: REQ-FW-200 */
uint32_t mod_code_address(void) { return CODE_ADDRESS; }

/* A module has been written: nothing outside its instructions may differ. */
/* TRLC-LINKS: REQ-FW-200, REQ-FW-201 */
void mod_code_changed(void)
{
    uint32_t from = 3u * loaded / 2u, end = 3u * mod_code_used() / 2u;
    if (end > CODE_DATA_WORDS || memcmp(code, before, from * sizeof(code[0])) != 0 ||
        memcmp(code + end, before + end, (CODE_DATA_WORDS - end) * sizeof(code[0])) != 0)
        fault("a module has changed code outside its own");
    mem_copy(before + from, code + from, end - from);
}

/* TRLC-LINKS: REQ-FW-203 */
void machine_cleared(void)
{
    loaded = 0;
    amplifier = 0;
}

/* TRLC-LINKS: REQ-FW-205 */
uint32_t hw_cycles(void)
{
    static uint32_t cycles;
    return cycles += 1000u;
}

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
