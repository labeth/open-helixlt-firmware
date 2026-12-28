/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Looper (2 in, 2 out): the input passes through, the loop plays on top. Mono (input 0, played
 * on both outputs) or stereo, in the DDR2 loop arena (engine/board_dsp.h): up to 64.2 s mono
 * or 32.1 s stereo at 48 kHz (less on a smaller DDR2 part: the boot probe sizes the arena).
 *
 * Two buffers: `base` holds the loop, `layer` the last overdub, so UNDO drops the last
 * overdub. No command touches the whole buffer at once (a 60 s loop is 2.9 M words, ~100
 * blocks of copying): the first take writes base and clears layer as it goes; an overdub
 * folds the previous layer into base sample by sample as it passes them (base += layer,
 * layer = in), so what plays, base + layer, does not change by the fold; UNDO marks the
 * samples the overdub reached and a background sweep (UNDO_PER_BLOCK frames a block) clears
 * them in layer, playback leaving layer out wherever the sweep has not been yet. An OVERDUB
 * during the sweep starts when it ends (1.34 s for a full 64.2 s mono loop). The first RECORD sets
 * the loop length when it ends (PLAY or OVERDUB). Reverse plays backwards (it changes
 * between overdubs, not during one); half speed plays at half rate with linear
 * interpolation and overdubs at the frames it lands on. ONCE plays to the end and stops.
 * Nothing clicks (docs/dsp-protocol.md §6 has the rules): what stops playing goes on for
 * FADE samples while it fades out (`old`), beside what starts and fades in; an overdub goes on
 * for FADE frames and fades out as it began; and what is played over the end of the first take
 * is mixed into the loop's first FADE frames, so that the end runs into the start.
 * A block works on windows in internal memory: the frames of base and layer it touches (at
 * most 33) are copied in, processed and copied back, so DDR2 sees a few sequential runs a
 * block instead of scattered single accesses.
 * Commands arrive as EV_COMMAND (docs/dsp-protocol.md §6); state changes and, while
 * running, the position every 100 ms are reported with MSG_LOOPER, once a block at most.
 */
#include "engine.h"
#include "blocks.h"
#include "dmath.h"
#include "proto.h"

#ifdef DSP_TEST
#define LOOP_WORDS     8448u      /* both buffers: 4096 frames each and the bank offset (layer_offset) */
#define UNDO_PER_BLOCK 256u
#else
#define LOOP_WORDS     0x5E0000u  /* the whole loop arena (LOOP_ARENA_WORDS) */
#define UNDO_PER_BLOCK 1536u   /* frames: in stereo the longest block of all, 12 210 cycles with the
                                  * play and the fades (tools/engine_cost.py); 10 s clear in 0.21 s */
#endif

/* Frames one block can touch while the loop plays: DSP_BLOCK positions and the interpolation
 * neighbour of the last. */
#define LW_FRAMES    (DSP_BLOCK + 1u)

/* A fade: 4 ms, 6 blocks. */
#define FADE         192u
#define FADE_STEP    (1.0f / (float)FADE)

#define LS_EMPTY     0u
#define LS_RECORD    1u
#define LS_PLAY      2u
#define LS_OVERDUB   3u
#define LS_STOP      4u

/* The one loop buffer. (Not in the state, which lies beside those of sounds.) */
static struct {
    float *base, *layer; /* ch samples a frame, interleaved */
    uint32_t words;      /* both buffers: LOOP_WORDS, or less on a smaller DDR2 part */
} loop;

/* A place in the loop and the way it moves. */
typedef struct {
    float pos; /* frames */
    uint32_t len, reverse, half;
} way;

typedef struct {
    uint32_t ch;               /* channels (1, 2) */
    uint32_t len;              /* loop length in frames (0 while the first take records) */
    float pos;                 /* play/record position in frames */
    uint32_t state, has_layer, reverse, half, once;
    /* the current overdub: first frame, direction, frames written */
    uint32_t od_start, od_rev, od_count;
    /* what the last whole frame of the overdub was before its input came in */
    float od_was[2];
    /* undo sweep over the overdub's frames [z_done, z_count); an overdub waiting for it */
    uint32_t z_on, z_done, z_count, od_pending;
    float level, dry, mode;
    float g_cur;
    uint32_t report_count;
    uint32_t fade_in;          /* samples until the loop plays in full; FADE: it is silent */
    /* what played before a command and fades out: samples left, whether the layer frames the
     * undo sweep has still to clear are left out */
    way old;
    uint32_t old_left, old_masked;
    float last[2], old_last[2]; /* the last samples of the loop, and of `old` */
    /* an `old` that a second command within the fade has pushed out: its last samples go to 0 */
    float rest[2];
    uint32_t rest_left;
    /* the end of an overdub: its place and the frames still to write */
    way end;
    uint32_t end_left;
    /* the end of the first take: frames of the loop's start to mix with the input, and left */
    uint32_t take_n, take_left;
    uint32_t asked; /* a command that waits for that, or 0 */
    float take_step; /* 1 / take_n */
    /* the block's windows of base and layer (internal memory, the block state) */
    float wb[LW_FRAMES * 2u], wy[LW_FRAMES * 2u];
    float played[2][DSP_BLOCK]; /* what one part of the block plays */
} looper_st;

static const blk_param looper_p[] = {
    {-60.0f, 6.0f, 0.0f, PF_SMOOTH},   /* 0 loop level dB */
    {0.0f, 1.0f, 1.0f, PF_INT},        /* 1 dry through (0/1) */
    {1.0f, 2.0f, 2.0f, PF_INT},        /* 2 channels: 1 mono, 2 stereo (taken at RECORD) */
};

/* Distance of the undo layer from base: about half the buffer, and DDR2_BANK_APART modulo
 * DDR2_BANK_CYCLE, so frame k of base and of the layer (read and written together every
 * sample) always sit in different DDR2 banks: no row ping-pong between them. */
/* TRLC-LINKS: REQ-FW-074 */
static uint32_t layer_offset(uint32_t words)
{
    return (words / 2u & ~(DDR2_BANK_CYCLE - 1u)) + DDR2_BANK_APART;
}

/* Frames of ch channels that a loop can have. */
/* TRLC-LINKS: REQ-FW-074 */
static uint32_t capacity(uint32_t ch)
{
    return (loop.words - layer_offset(loop.words)) >> (ch - 1u);
}

/* The words of the loop arena, as the boot found it (hw_main.c ddr2_probe: fewer on a smaller part). */
/* TRLC-LINKS: REQ-FW-074 */
static uint32_t arena_words(void)
{
#ifdef DSP_TEST
    return LOOP_WORDS;
#else
    return dm_umin(mem_region_words(MEM_LOOP) & ~3u, LOOP_WORDS);
#endif
}

/* All of it; 0 when that is not enough for a loop (none on an 8 MiB part: the node is then refused). */
/* TRLC-LINKS: REQ-FW-074 */
static float *arena(uint32_t words)
{
#ifdef DSP_TEST
    return (float *)mem_alloc(words * (uint32_t)sizeof(float), MEM_LOOP);
#else
    return words >= 2u * DSP_FS ? (float *)mem_alloc_raw(words * (uint32_t)sizeof(float), MEM_LOOP) : 0;
#endif
}

/* TRLC-LINKS: REQ-FW-074 */
static int looper_init(void *s)
{
    looper_st *l = (looper_st *)s;
    uint32_t words = arena_words();
    float *mem = arena(words);
    if (!mem)
        return 0;
    loop.words = words;
    loop.base = mem;
    loop.layer = mem + layer_offset(words);
    l->g_cur = 1.0f;
    l->fade_in = FADE;
    l->mode = 2.0f;
    l->ch = 2u;
    return 1;
}

/* TRLC-LINKS: REQ-FW-074 */
static void clear(looper_st *l)
{
    l->len = 0;
    l->pos = 0.0f;
    l->has_layer = 0;
    l->z_on = 0;
    l->od_pending = 0;
    l->state = LS_EMPTY;
}

/* Whether pos is a frame before `end`, or half way to the next: compared as words, so that no NaN and nothing
 * negative is. */
/* TRLC-LINKS: REQ-FW-074, REQ-FW-055 */
static DSP_NOINLINE int within(float pos, uint32_t end)
{
    float halves = 2.0f * pos;
    return f2u(pos) < f2u((float)end) && (float)(uint32_t)halves == halves;
}

/* TRLC-LINKS: REQ-FW-074 */
static DSP_NOINLINE way way_of(const looper_st *l)
{
    way v;
    v.pos = l->pos;
    v.len = l->len;
    v.reverse = l->reverse;
    v.half = l->half;
    return v;
}

/* Whether the undo sweep stays in the loop. */
/* TRLC-LINKS: REQ-FW-074, REQ-FW-055 */
static int sweep_fits(const looper_st *l)
{
    return l->od_start < l->len && l->z_done <= l->z_count && l->z_count <= l->len;
}

/* Whether a way stays in its loop, which has a block's frames at least, and in the buffers. */
/* TRLC-LINKS: REQ-FW-074, REQ-FW-055 */
static DSP_NOINLINE int way_fits(const way *v, uint32_t cap)
{
    return v->len >= DSP_BLOCK && v->len <= cap && within(v->pos, v->len) &&
           (v->half || (float)(uint32_t)v->pos == v->pos);
}

/* Whether everything that the looper forms addresses from lies in its buffers. */
/* TRLC-LINKS: REQ-FW-074, REQ-FW-055 */
static DSP_NOINLINE int fits(const looper_st *l)
{
    uint32_t cap;
    way v = way_of(l);
    if (l->ch != 1u && l->ch != 2u)
        return 0;
    if ((l->fade_in | l->old_left | l->rest_left | l->end_left) >= 256u) /* (none is above FADE) */
        return 0;
    cap = capacity(l->ch);
    if (l->old_left && !way_fits(&l->old, cap))
        return 0;
    if (l->end_left && !way_fits(&l->end, cap))
        return 0;
    if (l->take_left && (l->take_left > l->take_n || l->take_n > l->len))
        return 0;
    if (l->z_on && !sweep_fits(l))
        return 0;
    if (l->state == LS_RECORD || l->len == 0u) /* (a first take ends with the last frame there is room for) */
        return l->len == 0u && within(l->pos, cap);
    return way_fits(&v, cap);
}

/* The state lies beside those of sounds: one that a sound has written over is given up, with its loop, and
 * counted (g_eng.dropped). */
/* TRLC-LINKS: REQ-FW-074, REQ-FW-055 */
static uint32_t given_up(looper_st *l)
{
    if (fits(l))
        return 0;
    clear(l);
    l->ch = 2u;
    l->fade_in = FADE;
    l->old_left = 0;
    l->rest_left = 0;
    l->end_left = 0;
    l->take_left = 0;
    l->asked = 0;
    g_eng.dropped++;
    return 1;
}

/* TRLC-LINKS: REQ-FW-074 */
static void looper_param(void *s, uint32_t i, float v)
{
    looper_st *l = (looper_st *)s;
    if (i == 0) l->level = dm_db2lin(v);
    else if (i == 1) l->dry = v;
    else l->mode = v;
}

/* The length of `frames` as the host gets it: seconds, as the bits of a float. */
/* TRLC-LINKS: REQ-FW-074 */
static uint32_t seconds(float frames)
{
    return f2u(frames * (1.0f / DSP_FS_F)); /* (a division would be 40 words of program each time) */
}

/* TRLC-LINKS: REQ-FW-074, REQ-FW-451 */
static void report(looper_st *l)
{
    /* capacity in frames */
    uint32_t room = capacity(l->mode < 1.5f ? 1u : 2u);
    uint32_t m[5];
    m[0] = l->state;
    m[1] = seconds(l->pos);
    m[2] = seconds((float)l->len);
    m[3] = seconds((float)room);
    m[4] = (l->reverse ? LOOP_IS_REVERSE : 0u) | (l->half ? LOOP_IS_HALF : 0u);
    engine_report(MSG_LOOPER, m, 5);
}

/* Offset of frame k from the overdub's first frame, along its direction. */
/* TRLC-LINKS: REQ-FW-074 */
static uint32_t od_offset(const looper_st *l, uint32_t len, uint32_t k)
{
    uint32_t d = l->od_rev ? l->od_start + len - k : k + len - l->od_start;
    return d >= len ? d - len : d;
}

/* TRLC-LINKS: REQ-FW-074 */
static uint32_t runs(const looper_st *l)
{
    return l->len > 0u && (l->state == LS_PLAY || l->state == LS_OVERDUB);
}

/* `old` ends before its fade does: the value of its last sample goes to 0 instead. */
/* TRLC-LINKS: REQ-FW-440 */
static void push_out(looper_st *l)
{
    float w = (float)(int32_t)l->rest_left * FADE_STEP;
    if (!l->rest_left) /* (whatever is there: no number times 0 is not 0) */
        l->rest[0] = l->rest[1] = 0.0f;
    l->rest[0] = l->rest[0] * w + l->old_last[0];
    l->rest[1] = l->rest[1] * w + l->old_last[1];
    l->rest_left = FADE;
    l->old_left = 0;
}

/* TRLC-LINKS: REQ-FW-441 */
static DSP_NOINLINE uint32_t end_is_at(const looper_st *l, const way *v)
{
    const way *e = &l->end;
    return l->end_left && e->pos == v->pos && e->len == v->len && e->reverse == v->reverse && e->half == v->half;
}

/* What plays now fades out from here, as loud as it is, and what plays next fades in. */
/* TRLC-LINKS: REQ-FW-440 */
static void let_go(looper_st *l)
{
    if (l->fade_in >= FADE)
        return;
    if (l->old_left)
        push_out(l);
    l->old = way_of(l);
    l->old_last[0] = l->last[0];
    l->old_last[1] = l->last[1];
    l->old_masked = l->z_on;
    l->old_left = FADE - l->fade_in;
    l->fade_in = FADE;
}

/* The same between two blocks, by a command. While the end of an overdub is written at another place, that is the one
 * place beside the loop's that a block has the time to read: the value of the last sample goes to 0 then. */
/* TRLC-LINKS: REQ-FW-440 */
static void leave(looper_st *l)
{
    let_go(l);
    if (l->old_left && l->end_left && !end_is_at(l, &l->old))
        push_out(l);
}

/* An overdub that ends goes on writing while its input fades out, from as loud as it was. */
/* TRLC-LINKS: REQ-FW-441 */
static void end_overdub(looper_st *l)
{
    if (l->state != LS_OVERDUB)
        return;
    l->end = way_of(l);
    l->end_left = dm_umin(l->od_count, FADE);
}

/* Overdubs write at whole frames; at half speed pos may sit half way (a take that filled the
 * buffer in the middle of a block, half speed on), and the first frame written is then the
 * next one along the direction. */
/* TRLC-LINKS: REQ-FW-074 */
static float loop_start(const looper_st *l)
{
    return l->reverse ? (float)(l->len - 1u) : 0.0f;
}

/* "Play once" is over when an overdub starts, or a new take: only ONCE itself asks for it. */
/* TRLC-LINKS: REQ-FW-444 */
static void start_overdub(looper_st *l)
{
    l->once = 0;
    l->od_start = (uint32_t)l->pos;
    if (!l->reverse && (float)l->od_start < l->pos)
        l->od_start++;
    if (l->od_start >= l->len)
        l->od_start -= l->len;
    l->od_rev = l->reverse;
    l->od_count = 0;
    l->has_layer = 1;
    l->state = LS_OVERDUB;
}

/* TRLC-LINKS: REQ-FW-074 */
static void request_overdub(looper_st *l)
{
    if (l->z_on || l->end_left)
        l->od_pending = 1; /* after the undo sweep, or the end of the last overdub */
    else
        start_overdub(l);
}

/* The first take ends here; a take shorter than one frame (RECORD and PLAY, STOP or OVERDUB in
 * one batch) is no loop: back to EMPTY. Callers check len. */
/* TRLC-LINKS: REQ-FW-074 */
static DSP_NOINLINE void end_first_take(looper_st *l)
{
    if (l->state == LS_RECORD && l->len == 0) {
        l->len = (uint32_t)l->pos;
        l->pos = 0.0f;
        l->take_n = dm_umin(l->len, FADE);
        l->take_left = l->take_n;
        if (l->len < 1u)
            l->state = LS_EMPTY;
        else
            l->take_step = 1.0f / (float)(int32_t)l->take_n;
    }
}

/* TRLC-LINKS: REQ-FW-074 */
static DSP_NOINLINE void obey(looper_st *l, const uint32_t *a, uint32_t n)
{
    switch (a[0]) {
    case LOOP_RECORD:
        if (l->state == LS_EMPTY) {
            clear(l);
            l->ch = l->mode < 1.5f ? 1u : 2u;
            l->once = 0;
            l->take_left = 0;
            if (l->old_left)
                push_out(l); /* its frames are about to be written over */
            l->state = LS_RECORD;
        } else if (l->state == LS_RECORD) {
            end_first_take(l);
            if (l->len)
                l->state = LS_PLAY;
        } else if (l->state != LS_OVERDUB) {
            request_overdub(l);
        }
        break;
    case LOOP_OVERDUB:
        if (l->state == LS_RECORD) {
            end_first_take(l);
            if (l->len)
                l->state = LS_PLAY;
        }
        if (l->len == 0 || l->state == LS_OVERDUB)
            break;
        request_overdub(l);
        break;
    case LOOP_PLAY:
        if (l->state == LS_RECORD)
            end_first_take(l);
        if (l->len == 0)
            break;
        end_overdub(l);
        if (l->state == LS_STOP)
            l->pos = loop_start(l);
        l->once = 0;
        l->od_pending = 0;
        l->state = LS_PLAY;
        break;
    case LOOP_ONCE:
        if (l->len == 0)
            break;
        end_overdub(l);
        leave(l);
        l->pos = loop_start(l);
        l->once = 1;
        l->od_pending = 0;
        l->state = LS_PLAY;
        break;
    case LOOP_STOP:
        if (l->state == LS_RECORD)
            end_first_take(l);
        end_overdub(l);
        leave(l);
        l->od_pending = 0;
        l->state = l->len ? LS_STOP : LS_EMPTY;
        break;
    case LOOP_UNDO:
        if (l->has_layer && !l->z_on) {
            l->end_left = 0;
            leave(l); /* with the overdub */
            l->z_on = 1;
            l->z_done = 0;
            l->z_count = l->od_count < l->len ? l->od_count : l->len;
            l->has_layer = 0;
            if (l->state == LS_OVERDUB)
                l->state = LS_PLAY;
        }
        break;
    case LOOP_CLEAR:
        l->end_left = 0;
        l->take_left = 0;
        l->asked = 0;
        leave(l);
        clear(l); /* nothing to wipe: the next first take overwrites base and clears layer */
        break;
    case LOOP_REVERSE:
        if (l->state != LS_OVERDUB)
            l->reverse = n >= 2 && a[1];
        break;
    case LOOP_HALF_SPEED:
        l->half = n >= 2 && a[1];
        /* at full speed the positions are whole frames: between two of them an overdub would
         * never write */
        if (!l->half)
            l->pos = (float)(uint32_t)l->pos;
        break;
    default:
        break;
    }
}

/* The command that has waited for the start of the loop. */
/* TRLC-LINKS: REQ-FW-443 */
static DSP_NOINLINE uint32_t obey_late(looper_st *l)
{
    uint32_t asked = l->asked;
    if (!asked || l->take_left)
        return 0;
    l->asked = 0;
    obey(l, &asked, 1u);
    return 1;
}

/* PLAY, ONCE and STOP wait while the start of the loop is mixed (4 ms at most): an old place that fades out or the
 * end of an overdub beside it would be more than a block has the time for. */
/* TRLC-LINKS: REQ-FW-074, REQ-FW-443 */
static void looper_event(void *s, uint32_t kind, const uint32_t *a, uint32_t n)
{
    looper_st *l = (looper_st *)s;
    if (kind != EV_COMMAND || n < 1)
        return;
    (void)given_up(l);
    (void)obey_late(l);
    if (l->take_left && (a[0] == LOOP_PLAY || a[0] == LOOP_ONCE || a[0] == LOOP_STOP))
        l->asked = a[0];
    else
        obey(l, a, n);
    report(l);
}

/* One block's share of the undo sweep: up to UNDO_PER_BLOCK frames, in runs that are
 * contiguous in memory (the overdub's frames from its start along its direction, wrapping at
 * the loop end), each cleared with mem_zero. */
/* TRLC-LINKS: REQ-FW-074, REQ-FW-075 */
static void undo_sweep(looper_st *l)
{
    uint32_t left = l->z_count - l->z_done, k, run;
    if (left > UNDO_PER_BLOCK)
        left = UNDO_PER_BLOCK;
    /* a run to the loop end (or frame 0), then one of the remaining left frames */
    LOOP_MAX(2)
    while (left) {
        /* frame of offset z_done */
        k = l->od_rev ? l->od_start + l->len - l->z_done : l->od_start + l->z_done;
        LOOP_MAX(1)
        while (k >= l->len)
            k -= l->len;
        if (l->od_rev) {
            run = k + 1u; /* frames k, k - 1, ... 0 */
            if (run > left)
                run = left;
            mem_zero(&loop.layer[(k + 1u - run) * l->ch], run * l->ch);
        } else {
            run = l->len - k; /* frames k .. len - 1 */
            if (run > left)
                run = left;
            mem_zero(&loop.layer[k * l->ch], run * l->ch);
        }
        l->z_done += run;
        left -= run;
    }
    if (l->z_done >= l->z_count)
        l->z_on = 0;
}

/* The work between the commands and the block: the undo sweep, once nothing plays the undone
 * overdub any more, and the overdub that waits for it or for the end of the last one, playing
 * or stopped (od_pending is set only then: PLAY, ONCE, STOP and CLEAR clear it; none waits on,
 * SM-FW-LOOPER INV-LOOP-PENDING-DURING-UNDO). Returns 1 when that has started, or a
 * command that waited has been done. */
/* TRLC-LINKS: REQ-FW-074, REQ-FW-075 */
static uint32_t before_block(looper_st *l)
{
    uint32_t late = obey_late(l);
    if (l->z_on && !l->old_left)
        undo_sweep(l);
    if (!l->od_pending || l->z_on || l->end_left)
        return late;
    l->od_pending = 0;
    start_overdub(l);
    return 1; /* reported at the block's end */
}

/* TRLC-LINKS: REQ-FW-075 */
static void win_copy(float *dst, const float *src, uint32_t n)
{
    mem_copy(dst, src, n);
}

/* Frames w0 .. w0 + w - 1 of a buffer, wrapping at frame `wrap`, into a window or back: one or
 * two runs contiguous in memory, one copy each (a DDR2 stream on the hardware image). */
/* TRLC-LINKS: REQ-FW-075 */
static DSP_NOINLINE void win_load(float *win, const float *buf, uint32_t w0, uint32_t w, uint32_t wrap, uint32_t ch)
{
    uint32_t a = wrap - w0;
    if (a > w)
        a = w;
    win_copy(win, &buf[w0 * ch], a * ch);
    if (a < w)
        win_copy(&win[a * ch], buf, (w - a) * ch);
}

/* TRLC-LINKS: REQ-FW-075 */
static DSP_NOINLINE void win_store(float *buf, const float *win, uint32_t w0, uint32_t w, uint32_t wrap, uint32_t ch)
{
    uint32_t a = wrap - w0;
    if (a > w)
        a = w;
    win_copy(&buf[w0 * ch], win, a * ch);
    if (a < w)
        win_copy(buf, &win[a * ch], (w - a) * ch);
}

/* Both windows back into the buffers. (Not in line: three parts of the block end with it.) */
/* TRLC-LINKS: REQ-FW-075 */
static DSP_NOINLINE void put_back(const looper_st *l, uint32_t w0, uint32_t w, uint32_t wrap)
{
    win_store(loop.base, l->wb, w0, w, wrap, l->ch);
    win_store(loop.layer, l->wy, w0, w, wrap, l->ch);
}

/* Window index of loop frame k: the window holds frames w0, w0 + 1, ... modulo len. */
/* TRLC-LINKS: REQ-FW-075 */
static uint32_t win_at(uint32_t len, uint32_t w0, uint32_t k)
{
    return k >= w0 ? k - w0 : k + len - w0;
}

/* The frames that a position touches on its way over hd half frames: the first one and, in
 * *w, how many. pos moves by halves; hf is its half now. A position between two frames also
 * reads the frame above it, in both directions. Forward: k0 .. ceil(last); backward:
 * floor(last) .. k0 + hf. At most LW_FRAMES, or the whole loop. */
/* TRLC-LINKS: REQ-FW-075 */
static uint32_t win_range(const way *v, uint32_t hd, uint32_t *w)
{
    uint32_t len = v->len, k0 = (uint32_t)v->pos, hf = v->pos > (float)k0 ? 1u : 0u, n, top;
    n = (hd + hf + 1u) / 2u + 1u;
    if (n > len)
        n = len;
    *w = n;
    if (!v->reverse)
        return k0;
    top = k0 + hf + 1u; /* after the highest frame */
    if (top > len)
        top -= len;
    return top >= n ? top - n : top + len - n; /* the window may wrap below frame 0 */
}

/* One block: its samples, what its parts need besides the state. */
typedef struct {
    float *const *in, *const *out;
    float g0, dg;    /* the level: at sample 0 and its step */
    uint32_t n;
    uint32_t rep;    /* a report is due */
    uint32_t ended;   /* the end of an overdub has had its block */
    uint32_t stopped; /* ONCE has stopped the loop in this block */
    uint32_t taken;  /* the sample after the first take, when that ended in this block */
    uint32_t w0, w;  /* the frames in the windows: the first and how many, */
    uint32_t h;      /* and where among them, in half frames, the first sample is */
} looper_blk;

/* Copies the frames that v touches in n samples into the windows. With `masked` the layer frames that the undo
 * sweep has not cleared yet are 0 there: the offset o of frame w0 + j in the overdub steps by one along its
 * direction. */
/* TRLC-LINKS: REQ-FW-075 */
static DSP_NOINLINE void fetch(looper_st *l, looper_blk *r, const way *v, uint32_t n, uint32_t masked)
{
    uint32_t ch = l->ch, len = v->len, k = (uint32_t)v->pos, w, w0, j, o;
    w0 = win_range(v, (n - 1u) * (v->half ? 1u : 2u), &w);
    win_load(l->wb, loop.base, w0, w, len, ch);
    win_load(l->wy, loop.layer, w0, w, len, ch);
    r->w0 = w0;
    r->w = w;
    r->h = 2u * win_at(len, w0, k) + (v->pos > (float)k ? 1u : 0u);
    if (!masked)
        return;
    o = od_offset(l, len, w0);
    LOOP_MAX(33)
    for (j = 0; j < w; j++) {
        if (o >= l->z_done && o < l->z_count) {
            l->wy[j * ch] = 0.0f;
            l->wy[j * ch + ch - 1u] = 0.0f;
        }
        if (l->od_rev)
            o = o == 0 ? len - 1u : o - 1u;
        else if (++o == len)
            o = 0;
    }
}

/* The n samples of one channel along v from the windows, whose first is at the half frame h: the loop with its
 * overdub, between two frames the line between them. (A loop has a block's frames at least, so no way goes round
 * inside the windows.) `was` stands for the frame just passed when an overdub has written it: the input is heard
 * from the next time round on. */
/* TRLC-LINKS: REQ-FW-074, REQ-FW-442, REQ-FW-445 */
static DSP_NOINLINE void play_way(const looper_st *l, const looper_blk *r, const way *v, uint32_t c, uint32_t n,
                              const float *was, float *p)
{
    int32_t ch = (int32_t)l->ch, d = v->reverse ? -ch : ch;
    const float *b = &l->wb[(int32_t)(r->h >> 1) * ch + (int32_t)c], *y = &l->wy[(int32_t)(r->h >> 1) * ch + (int32_t)c];
    uint32_t i, odd = r->h & 1u;
    if (!v->half) {
        LOOP_MAX(32)
        for (i = 0; i < n; i++) {
            p[i] = *b + *y;
            b += d;
            y += d;
        }
        return;
    }
    if (odd) { /* half way: the frame above is part of it, in both directions */
        p[0] = 0.5f * (b[0] + y[0] + b[ch] + y[ch]);
        if (was) /* and the frame to come the other */
            p[0] = 0.5f * (was[c] + (v->reverse ? b[0] + y[0] : b[ch] + y[ch]));
        if (!v->reverse) {
            b += ch;
            y += ch;
        }
    }
    LOOP_MAX(16)
    for (i = odd; i + 1u < n; i += 2u) {
        float a = *b + *y;
        b += d;
        y += d;
        p[i] = a;
        p[i + 1u] = 0.5f * (a + *b + *y);
    }
    if (i < n)
        p[i] = *b + *y;
}

/* The way n samples on. */
/* TRLC-LINKS: REQ-FW-074 */
static DSP_NOINLINE void move_on(way *v, uint32_t n)
{
    float by = (float)(int32_t)n * (v->half ? 0.5f : 1.0f), len = (float)(int32_t)v->len;
    float pos = v->reverse ? v->pos - by : v->pos + by;
    if (pos < 0.0f)
        pos += len;
    else if (pos >= len)
        pos -= len;
    v->pos = pos;
}

/* Samples until v crosses the end of the loop. */
/* TRLC-LINKS: REQ-FW-074 */
static DSP_NOINLINE uint32_t to_end(const way *v)
{
    uint32_t h = (uint32_t)(2.0f * v->pos);
    h = v->reverse ? h + 1u : 2u * v->len - h; /* half frames */
    return v->half ? h : (h + 1u) >> 1;
}

/* Plays n samples along v from sample i on at the gain f, which moves by df a sample between 0 and 1; `last` gets
 * the last ones. */
/* TRLC-LINKS: REQ-FW-074, REQ-FW-440 */
static DSP_NOINLINE void mix(looper_st *l, const looper_blk *r, const way *v, uint32_t i, uint32_t n, float f, float df,
                             const float *was, float *last)
{
    uint32_t c, k;
    for (c = 0; c < 2u; c++) {
        float *p = l->played[c], *out = &r->out[c][i], g = f, x = 0.0f;
        float level = r->g0 + r->dg * (float)(int32_t)i, step = r->dg;
        play_way(l, r, v, dm_umin(c, l->ch - 1u), n, was, p);
        LOOP_MAX(32)
        for (k = 0; k < n; k++) {
            x = p[k] * (level * g);
            out[k] += x;
            level += step;
            g = dm_min(dm_max(g + df, 0.0f), 1.0f);
        }
        last[c] = x;
    }
}

/* Records the input from sample i on into the windows, at the whole frames of the n samples along v, `most` at
 * most: at the gain f, which moves by df a frame up to 1. In the first pass of an overdub the previous layer goes
 * into base and the new one starts. Returns how many frames. */
/* TRLC-LINKS: REQ-FW-074, REQ-FW-441, REQ-FW-447 */
static DSP_NOINLINE uint32_t dub(looper_st *l, const looper_blk *r, const way *v, uint32_t i, uint32_t n, float f,
                                 float df, uint32_t most)
{
    uint32_t odd = r->h & 1u, two = v->half ? 2u : 1u, c = l->ch, m, k, first;
    int32_t ch = (int32_t)c, d = v->reverse ? -ch : ch, at = (int32_t)((r->h + (v->reverse ? 0u : 1u)) >> 1) * ch;
    m = dm_umin(v->half ? (n + 1u - odd) >> 1 : n, most);
    first = l->od_count < v->len ? dm_umin(m, v->len - l->od_count) : 0u;
    LOOP_MAX(2)
    while (c-- > 0u) {
        const float *x = &r->in[c][i + (v->half ? odd : 0u)];
        float *b = &l->wb[at + (int32_t)c], *y = &l->wy[at + (int32_t)c], g = f;
        LOOP_MAX(32)
        for (k = 0; k < first; k++) {
            *b += *y;
            *y = *x * g;
            b += d;
            y += d;
            x += two;
            g = dm_min(g + df, 1.0f);
        }
        LOOP_MAX(32)
        for (; k < m; k++) {
            *y += *x * g;
            y += d;
            x += two;
            g = dm_min(g + df, 1.0f);
        }
    }
    l->od_count += m;
    return m;
}

/* TRLC-LINKS: REQ-FW-074 */
static void run_dry(const looper_st *l, const looper_blk *r)
{
    float dry = l->dry > 0.5f ? 1.0f : 0.0f;
    uint32_t c, i;
    for (c = 0; c < 2u; c++) {
        const float *in = r->in[c];
        float *out = r->out[c];
        for (i = 0; i < DSP_BLOCK; i++)
            out[i] = in[i] * dry;
    }
}

/* TRLC-LINKS: REQ-FW-440 */
static void run_rest(looper_st *l, const looper_blk *r)
{
    uint32_t c, i, n = dm_umin(l->rest_left, r->n);
    for (c = 0; c < 2u; c++) {
        float *out = r->out[c], step = l->rest[c] * FADE_STEP, x = step * (float)(int32_t)l->rest_left;
        LOOP_MAX(32)
        for (i = 0; i < n; i++) {
            out[i] += x;
            x -= step;
        }
    }
    l->rest_left -= n;
}

/* The end of an overdub, whose frames are in the windows: it goes on along its way while the input fades out. */
/* TRLC-LINKS: REQ-FW-441 */
static DSP_NOINLINE void run_dub_end(looper_st *l, looper_blk *r)
{
    float f = (float)(int32_t)l->end_left * FADE_STEP;
    l->end_left -= dub(l, r, &l->end, 0, r->n, f, -FADE_STEP, l->end_left);
    put_back(l, r->w0, r->w, l->end.len);
    move_on(&l->end, r->n);
}

/* What fades out, from sample i on. */
/* TRLC-LINKS: REQ-FW-440 */
static DSP_NOINLINE void run_old(looper_st *l, looper_blk *r, uint32_t i)
{
    uint32_t n = r->n - i;
    fetch(l, r, &l->old, n, l->old_masked);
    mix(l, r, &l->old, i, n, (float)(int32_t)l->old_left * FADE_STEP, -FADE_STEP, 0, l->old_last);
    l->old_left -= dm_umin(n, l->old_left);
    move_on(&l->old, n);
}

/* The first take: base gets the input, layer is cleared. It ends here when it fills the
 * buffer, and plays from the next sample. Returns that one, or n. */
/* TRLC-LINKS: REQ-FW-074 */
static uint32_t run_take(looper_st *l, looper_blk *r)
{
    uint32_t ch = l->ch, cap = capacity(ch), k0 = (uint32_t)l->pos, m = dm_umin(r->n, cap - k0), i, c;
    mem_zero(l->wy, m * ch);
    for (c = 0; c < ch; c++) {
        const float *in = r->in[c];
        float *b = &l->wb[c];
        LOOP_MAX(32)
        for (i = 0; i < m; i++) {
            *b = in[i];
            b += ch;
        }
    }
    put_back(l, k0, m, cap);
    l->pos += (float)(int32_t)m;
    if (k0 + m < cap)
        return r->n;
    end_first_take(l);
    l->state = LS_PLAY;
    r->rep = 1;
    r->taken = m;
    return m;
}

/* What is played after the first take, frame by frame into the start of the loop: from only
 * that to only the take. */
/* TRLC-LINKS: REQ-FW-443 */
static void run_take_end(looper_st *l, const looper_blk *r)
{
    uint32_t ch = l->ch, k = l->take_n - l->take_left, m = dm_umin(r->n - r->taken, l->take_left), i, c;
    win_load(l->wb, loop.base, k, m, l->len, ch);
    for (c = 0; c < ch; c++) {
        const float *x = &r->in[c][r->taken];
        float *b = &l->wb[c], w = (float)(int32_t)k * l->take_step;
        LOOP_MAX(32)
        for (i = 0; i < m; i++) {
            *b = x[i] + (*b - x[i]) * w;
            b += ch;
            w += l->take_step;
        }
    }
    win_store(loop.base, l->wb, k, m, l->len, ch);
    l->take_left -= m;
}

/* The loop from sample i on, and the overdub into it, or the end of the last one; ONCE stops it at its end, the
 * next time it plays from its start, and what stops there fades out past the end. */
/* TRLC-LINKS: REQ-FW-074, REQ-FW-075, REQ-FW-440, REQ-FW-441 */
static void run_loop(looper_st *l, looper_blk *r, uint32_t i)
{
    way v = way_of(l);
    uint32_t n = r->n - i, m = l->once ? dm_umin(n, to_end(&v)) : n, ov = l->state == LS_OVERDUB;
    uint32_t end = l->once && m == to_end(&v), count = l->od_count;
    fetch(l, r, &v, m, l->z_on);
    mix(l, r, &v, i, m, (float)(int32_t)(FADE - l->fade_in) * FADE_STEP, FADE_STEP, ov && count > 0u ? l->od_was : 0,
        l->last);
    l->fade_in -= dm_umin(m, l->fade_in);
    if (ov) {
        (void)dub(l, r, &v, i, m, (float)(int32_t)dm_umin(count, FADE) * FADE_STEP, FADE_STEP, m);
        l->od_was[0] = l->played[0][m - 1u];
        l->od_was[1] = l->played[1][m - 1u];
        put_back(l, r->w0, r->w, v.len);
    } else if (m == r->n && end_is_at(l, &v)) {
        run_dub_end(l, r);
        r->ended = 1;
    }
    move_on(&v, m);
    l->pos = v.pos;
    if (end) {
        let_go(l);
        if (i + m < r->n && l->old_left)
            run_old(l, r, i + m);
        l->pos = loop_start(l);
        l->state = LS_STOP;
        r->rep = 1;
        r->stopped = 1;
    }
}

/* The block works on windows in internal memory (wb, wy): the frames that a part of it touches
 * are copied in from the loop buffers before and written back after, never accessed one by one
 * in DDR2. The parts, in this order: what fades out; the first take, which may fill the buffer
 * and play on; the loop playing or overdubbing, which ONCE may stop; the ends of what has been
 * recorded, after the loop: it plays its frames as they were. The end of an overdub is written in the windows of
 * what plays at its place, if anything does: to load them once more would cost more than all the rest of it. */
/* TRLC-LINKS: REQ-FW-074, REQ-FW-075, REQ-FW-440 */
static void looper_proc(void *s, float *const *in, float *const *out, uint32_t n)
{
    looper_st *l = (looper_st *)s;
    uint32_t i = 0, late, damaged = given_up(l);
    way v;
    looper_blk r;
    r.in = in;
    r.out = out;
    r.g0 = l->g_cur;
    r.dg = (l->level - l->g_cur) * (1.0f / (float)DSP_BLOCK);
    r.n = n;
    r.taken = 0;
    r.ended = 0;
    r.stopped = 0;
    r.rep = before_block(l) | damaged;
    v = way_of(l);
    /* What fades out plays first, or last with the end of an overdub at its place: not when that is the loop's place
     * too, nor when the loop stops in this block and takes its turn to fade out. */
    late = l->old_left && end_is_at(l, &l->old) && !(runs(l) && (end_is_at(l, &v) || (l->once && to_end(&v) <= n)));
    run_dry(l, &r);
    if (l->rest_left)
        run_rest(l, &r);
    if (l->old_left && !late)
        run_old(l, &r, 0);
    if (l->state == LS_RECORD)
        i = run_take(l, &r);
    if (runs(l) && i < n)
        run_loop(l, &r, i);
    if (late)
        run_old(l, &r, 0);
    if (l->end_left && !r.ended) {
        if (!late)
            fetch(l, &r, &l->end, n, 0);
        run_dub_end(l, &r);
    }
    if (r.stopped && l->end_left && l->old_left)
        push_out(l); /* as leave() does */
    if (l->take_left && r.taken < n)
        run_take_end(l, &r);
    l->g_cur = l->level;
    /* state changes inside the block (and an overdub that waited) are reported once, at its
     * end, and so is the position while running: one report a block at most */
    if (l->state == LS_PLAY || l->state == LS_OVERDUB || l->state == LS_RECORD) {
        if (++l->report_count >= (uint32_t)(0.1f * DSP_FS_F / (float)DSP_BLOCK)) {
            l->report_count = 0;
            r.rep = 1;
        }
    }
    if (r.rep)
        report(l);
}

const blk_class blk_looper = {T_LOOPER, 2, 2, 3, looper_p, sizeof(looper_st), looper_init,
                              looper_param, looper_proc, looper_event, 0};
