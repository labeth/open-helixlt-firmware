/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Runs a script of the fuzzer (fuzz.h) the way the board's main loop runs the engine: messages come
 * over the link in frames, wait in the two lanes of engine/msgq.c, and are tried again when
 * the engine asks for it. */
#include "engine.h"
#include "fuzz.h"
#include "link_rx.h"
#include "module.h"
#include "msgq.h"
#include "proto.h"

#define IMAGES       4u
#define RES_BANK_WORDS 0x80000u
#define PIECE        243u /* words of one RES_DATA, as the host sends them */
#define QUEUE_WORDS  4096u
#define ROUNDS_MAX   40u  /* of the main loop until a graph's fade is over */

static image images[IMAGES];
static struct ohl host, dsp;
static struct ohl_rx port;
static uint32_t ends, answers; /* RES_END messages taken, and what they got */
unsigned long no_room[N_ROOMS];

/* ---- the main loop ---- */

/* TRLC-LINKS: REQ-FW-230 */
static void take_reports(void)
{
    uint32_t report[REPORT_MAX];
    while (proto_take(report, REPORT_MAX))
        answers += report[0] == MSG_ACK && report[3] == OP_RES_END;
    if (proto_out_count != 0u)
        fault("a report that nobody can take");
}

/* TRLC-LINKS: REQ-FW-230 */
static int run_lane(uint32_t lane)
{
    const message *m = msgq_first(lane);
    if (!m || msgq_waits(lane) || !proto_rx(m->w, m->n))
        return 0;
    ends += m->n >= 3u && m->w[0] >> 24 == OP_RES_END;
    msgq_done(lane);
    take_reports();
    return 1;
}

/* TRLC-LINKS: REQ-FW-230 */
static void receive(void)
{
    static message m;
    while (msgq_room() && link_recv(&dsp, m.w, &m.n))
        msgq_put(&m);
}

/* TRLC-LINKS: REQ-FW-230 */
static void block(void)
{
    engine_block();
    engine_load(1u, 2u);
    graph_idle();
    take_reports();
}

/* Until every message is done, or waits for more than the check. */
/* TRLC-LINKS: REQ-FW-230 */
static void serve(void)
{
    uint32_t round;
    for (round = 0; round < ROUNDS_MAX; round++) {
        receive();
        while (run_lane(LANE_PLAY) || run_lane(LANE_RESOURCE))
            receive();
        if (!msgq_first(LANE_PLAY) && !msgq_first(LANE_RESOURCE))
            return;
        if (!proto_check_step())
            block();
    }
}

/* ---- the link ---- */

/* TRLC-LINKS: REQ-FW-230 */
static void push_frame(const uint32_t *f)
{
    uint32_t k;
    for (k = 0; k < OHL_FRAME_WORDS; k++)
        (void)ohl_rx_push(&port, &dsp, f[k] << 16 | f[k] >> 16);
}

/* Sends what waits at the host; the answers of the DSP open its window again. */
/* TRLC-LINKS: REQ-FW-230 */
static void exchange(void)
{
    uint32_t f[OHL_FRAME_WORDS], round;
    for (round = 0; round < ROUNDS_MAX && host.out_len; round++) {
        ohl_next_frame(&host, f);
        push_frame(f);
        ohl_next_frame(&dsp, f);
        (void)ohl_on_frame(&host, f);
        serve();
    }
    host.out_len = 0;
}

/* TRLC-LINKS: REQ-FW-230 */
static void send(uint32_t op, uint32_t target, const uint32_t *a, uint32_t n)
{
    uint32_t m[OHL_MAX_MESSAGE], k;
    m[0] = op << 24 | (n + 1u);
    m[1] = target;
    m[2] = PROTO_TAG_ACK;
    for (k = 0; k < n; k++)
        m[3u + k] = a[k];
    (void)ohl_send(&host, MSG_TYPE_IN, m, 3u + n);
    exchange();
}

/* ---- actions ---- */

/* TRLC-LINKS: REQ-FW-230 */
static image *image_of(uint32_t a) { return &images[a % IMAGES]; }

/* Words `from` up of the image, as many as fit. */
/* TRLC-LINKS: REQ-FW-230 */
static void send_piece(uint32_t id, const image *im, uint32_t off, uint32_t from, uint32_t n)
{
    uint32_t a[2u + PIECE], k;
    a[0] = id;
    a[1] = off;
    for (k = 0; k < n && k < PIECE; k++)
        a[2u + k] = im->w[(from + k) % IMAGE_MAX];
    send(OP_RES_DATA, PROTO_NONE, a, 2u + k);
}

/* TRLC-LINKS: REQ-FW-230 */
static void begin(uint32_t id, uint32_t kind, uint32_t words)
{
    const uint32_t a[3] = {id, kind, words};
    send(OP_RES_BEGIN, PROTO_NONE, a, 3u);
}

/* TRLC-LINKS: REQ-FW-230 */
static void end(uint32_t id) { send(OP_RES_END, PROTO_NONE, &id, 1u); }

/* Piece c / 4 is lost (c % 4 == 1), sent twice (2) or changed on the way (3). */
/* TRLC-LINKS: REQ-FW-230 */
static void send_image(uint32_t id, image *im, uint32_t c)
{
    uint32_t off, k = 0, n;
    image_seal(im);
    begin(id, im->kind, im->n);
    for (off = 0; off < im->n; off += n, k++) {
        n = im->n - off < PIECE ? im->n - off : PIECE;
        if (k == c / 4u && c % 4u == 1u)
            continue;
        if (k == c / 4u && c % 4u == 2u)
            send_piece(id, im, off, off, n);
        send_piece(id, im, off, k == c / 4u && c % 4u == 3u ? off + 1u : off, n);
    }
    end(id);
}

/* TRLC-LINKS: REQ-FW-230 */
static void check_all(void)
{
    while (proto_check_step())
        ;
}

/* A module that the engine has taken must have come whole. */
/* TRLC-LINKS: REQ-FW-230, REQ-FW-201 */
static void check_module(uint32_t id)
{
    uint32_t words = 0;
    const void *w = mod_resource(id, RES_MODULE, &words);
    if (w && !image_is_whole(w, words))
        fault("a module that never came whole is taken");
}

/* ---- loads that are open at the same time, one for each image ---- */

typedef struct {
    uint32_t words;  /* as declared */
    uint32_t sealed; /* the first words, which the checksum is right for */
    uint32_t sent;
} load;

static load loads[IMAGES];

/* TRLC-LINKS: REQ-FW-230, REQ-FW-209 */
static void load_open(const action *x)
{
    image *im = image_of(x->a);
    load *l = &loads[x->a % IMAGES];
    const uint32_t sizes[] = {im->n, 0u, 1u, im->n - 1u, RES_BANK_WORDS, ~0u};
    l->words = sizes[x->b % (sizeof(sizes) / sizeof(sizes[0]))];
    l->sealed = im->n - x->c % (im->n + 1u);
    l->sent = 0;
    image_seal_first(im, l->sealed);
    begin(x->a, im->kind, l->words);
}

/* The words up to the end of the sealed ones, or those behind them: one message at least, so an empty
 * one when nothing is left. */
/* TRLC-LINKS: REQ-FW-230, REQ-FW-209 */
static void load_part(const action *x)
{
    load *l = &loads[x->a % IMAGES];
    uint32_t to = l->sent < l->sealed ? l->sealed : image_of(x->a)->n, n;
    to = to < l->words ? to : l->words;
    do {
        n = to > l->sent ? to - l->sent : 0u;
        n = n < PIECE ? n : PIECE;
        send_piece(x->a, image_of(x->a), l->sent, l->sent, n);
        l->sent += n;
    } while (l->sent < to);
}

/* TRLC-LINKS: REQ-FW-230, REQ-FW-201 */
static void load_end(const action *x)
{
    end(x->a);
    check_all();
    check_module(x->a);
}

/* TRLC-LINKS: REQ-FW-230 */
static void send_any(const action *x)
{
    uint32_t a[MSG_MAX + 8u], n = x->b % (MSG_MAX + 6u), k, state = x->c | 1u;
    for (k = 0; k < n; k++)
        a[k] = k == 0u ? x->c : next_random(&state) >> next_random(&state) % 32u;
    send(x->a & 0xFFu, x->a >> 8, a, n);
}

/* TRLC-LINKS: REQ-FW-230, REQ-FW-201 */
static const blk_class *class_of_module(uint32_t id)
{
    uint32_t status = 0, refused = arena_refusals();
    const blk_class *c;
    if (g_eng.building != 1u)
        return 0; /* the engine asks for no class then */
    check_module(id);
    c = res_class(id, &status);
    check_all();
    if (status == ST_NO_MEMORY)
        no_room[arena_refusals() == refused ? NO_CODE : NO_DATA]++;
    return c;
}

/* TRLC-LINKS: REQ-FW-230 */
static void add_node(const action *x)
{
    uint32_t a[5u + 2u * BLK_MAX_IO] = {x->c}, n = 5u, k, refused;
    const blk_class *c = x->c >= T_MODULE ? class_of_module(x->c - T_MODULE) : blk_find(x->c);
    a[1] = x->b & 3u;
    a[2] = x->b >> 2 & 1u;
    a[3] = c ? c->n_in : x->b >> 3 & 7u;
    a[4] = c ? c->n_out : x->b >> 6 & 7u;
    for (k = 0; k < a[3] + a[4] && k < 2u * BLK_MAX_IO; k++)
        a[n++] = (x->b >> 9) % 7u + (x->b >> 12) * k % BUF_COUNT;
    refused = arena_refusals();
    send(OP_NODE_ADD, x->a, a, n);
    no_room[NO_STATE] += x->c >= T_MODULE && c && arena_refusals() != refused;
}

/* A frame with a right checksum around whatever it holds. */
/* TRLC-LINKS: REQ-FW-230 */
static void send_frame(const action *x)
{
    uint32_t f[OHL_FRAME_WORDS] = {0}, p[OHL_MAX_PAYLOAD], k, state = x->c | 1u;
    uint32_t n = x->b % (OHL_MAX_PAYLOAD + 1u);
    for (k = 0; k < n; k++)
        p[k] = k == 0u ? x->c : next_random(&state) >> next_random(&state) % 32u;
    ohl_build(f, OHL_KIND_DATA, dsp.epoch, dsp.rx_seq + 1u, dsp.next_seq - 1u, x->a & 0xFFu,
              dsp.last_count + 1u, p, n);
    push_frame(f);
    serve();
}

/* TRLC-LINKS: REQ-FW-230 */
static void act(const action *x)
{
    image *im = image_of(x->a);
    uint32_t k;
    switch (x->kind % N_ACTIONS) {
    case ACT_IMAGE: image_build(im, x->b, x->c == 1u); break;
    case ACT_SET: image_set(im, x->a / IMAGES, x->b, x->c); break;
    case ACT_MOVE: image_move(im, x->a / IMAGES, x->b, x->c); break;
    case ACT_BEGIN: begin(x->a, x->b, x->c ? x->c - 1u : im->n); break;
    case ACT_DATA: send_piece(x->a, im, x->b, x->b, x->c); break;
    case ACT_SEND: send_image(x->a, image_of(x->b), x->c); break;
    case ACT_MESSAGE: send_any(x); break;
    case ACT_ADD: add_node(x); break;
    case ACT_STEP:
        for (k = 0; k < x->a % 4096u && proto_check_step(); k++)
            ;
        break;
    case ACT_BLOCK:
        for (k = 0; k < x->a % 32u; k++)
            block();
        break;
    case ACT_MODEL: model_build(im, x->b); break;
    case ACT_OPEN: load_open(x); break;
    case ACT_PART: load_part(x); break;
    case ACT_END: load_end(x); break;
    default: send_frame(x);
    }
}

/* The host waits for the answer to each RES_END: none may be lost. */
/* TRLC-LINKS: REQ-FW-230 */
static void finish(void)
{
    uint32_t id;
    check_all();
    for (id = 1u; id <= ENGINE_MAX_RES; id++)
        check_module(id);
    block();
    if (answers != ends)
        fault("a module that arrived got no answer");
}

/* TRLC-LINKS: REQ-FW-230 */
static void start(void)
{
    static uint32_t ring[QUEUE_WORDS];
    static const load none;
    uint32_t k;
    ends = answers = 0;
    memory_forget();
    mod_check_begin(0, 0, 0);
    engine_init();
    msgq_init(ring, QUEUE_WORDS);
    ohl_init(&host);
    ohl_init(&dsp);
    ohl_rx_init(&port);
    for (k = 0; k < IMAGES; k++) {
        image_build(&images[k], k + 1u, 0);
        loads[k] = none;
    }
}

/* TRLC-LINKS: REQ-FW-230 */
void script_run(const script *s)
{
    uint32_t k;
    start();
    for (k = 0; k < s->n; k++)
        act(&s->act[k]);
    finish();
}
