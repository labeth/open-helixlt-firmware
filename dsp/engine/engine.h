/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * The portable engine: graph runtime (graph.c) and protocol dispatcher (proto.c). The hardware
 * main loop (hw_main.c) and the simulator tests (harness/dsp-tests/c/shim.c) drive it the same
 * way: fill the input buffers, engine_block(), take the output buffers, and feed received
 * messages to proto_rx() / drain proto_out.
 */
#ifndef ENGINE_H
#define ENGINE_H

#include <stdint.h>
#include "dmath.h"
#include "dsp.h"
#include "block.h"

#define ENGINE_MAX_NODES   32
#define ENGINE_MAX_SLOTS   64
#define ENGINE_MAX_METERS  24
#define ENGINE_MAX_RES     64 /* two banks of 32 */
#define BLK_MAX_METERS     4

/* A parameter of a node: its value, and while it moves where to, how far in a block and for how many blocks. */
typedef struct moving {
    float cur, to, step;
    uint32_t left;
} moving;

/* node.direct: the node writes its outputs in place (none is an input, written twice,
 * BUF_ZERO or added into; set by graph_add) */
typedef struct node {
    const blk_class *cls;
    void *st;
    uint32_t type;          /* as the host asked for it: module ids are not in the class */
    uint32_t slot, part, flags, direct;
    uint32_t in[BLK_MAX_IO], out[BLK_MAX_IO];
    moving p[BLK_MAX_PARAMS];
    uint32_t ramping;       /* parameters that move */
    uint32_t bypass;        /* BYP_* */
    float wet, wet_step;    /* 1 = processed, 0 = bypassed: the dry signal has the rest of 1 */
    float in_g, in_step;    /* how much of its input it gets: trails fade that, */
    float out_g, out_step;  /* and how much of its output is heard: a bypass fades this */
    uint32_t wet_left;      /* blocks until all three are where they go */
    uint32_t cycles;        /* of its last block */
    uint32_t items;         /* res_begun when it was last given an item: a later one is another (one number
                             * for all of its items: docs/dsp-protocol.md) */
    uint32_t emits;         /* it has sent events (route.c) */
    uint32_t n_peak;        /* meters since the last report, their largest magnitudes */
    float peak[BLK_MAX_METERS];
    float power;            /* mean square of what it gives out, over 20 ms (level.c) */
    float before[2];        /* the same at the last two full seconds of the engine */
} node;

typedef struct engine {
    uint32_t dsp;                     /* 1 or 2, from OP_HELLO */
    uint32_t output;                  /* word 2 of HELLO: OUTPUT_FULL, or the low level (hw_line.h) */
    uint32_t pins;                    /* pins the host lets it drive, from OP_HELLO: PINS_* */
    uint32_t selftest;                /* boot self-test results (HELLO word 5), SELFTEST_* */
    uint32_t ddr2_mib;                /* DDR2 part size found at boot (HELLO word 6) */
    uint32_t stopped_in;              /* the call into a sound in which the DSP stopped before
                                       * this start (HELLO word 7), CALL_*; 0: none is known */
    uint32_t link_gap_max;            /* cycles: longest gap between host-link services */
    uint32_t dropped;                 /* host messages too long for the engine; given up: lanes of msgq.c, reports,
                                       * loops, models */
    node nodes[ENGINE_MAX_NODES];     /* in processing order */
    uint32_t n_nodes;
    uint32_t graph;                   /* the tag of its GRAPH_BEGIN */
    uint32_t zero_list[BUF_COUNT];    /* buffers written with NF_ADD: cleared each block */
    uint32_t n_zero;
    float master, master_step;        /* fade of everything the graph writes */
    uint32_t master_left;
    float mute_g;                     /* output mute (tuner): gain now, 0..1 */
    uint32_t mute;                    /* requested: outputs fade to silence */
    uint32_t building;                /* between GRAPH_BEGIN and GRAPH_END */
    uint32_t busy;                    /* fading out: the dispatcher waits */
    /* metering */
    uint32_t meter_ids[ENGINE_MAX_METERS], n_meters, meter_period, meter_count;
    float meter_peak[ENGINE_MAX_METERS], meter_sq[ENGINE_MAX_METERS];
    /* load (cycles per block from the hardware, 0 in tests) */
    uint32_t load_period, load_count, overruns, blocks;
    float load_sum, load_peak;
    /* DSP 1 -> DSP 2 block hand-off (hw_main.c), since boot, once the stream ran. Counted by
     * DSP 2: blocks repeated or skipped (a sequence gap: DSP 1 dropped one). DSP 1: blocks it
     * dropped (DSP 2 counts them as missed). link_waited / link_wait_max stay 0 since the
     * hand-off runs in the audio interrupts (LOAD words 7, 8 kept for the host). */
    uint32_t link_missed, link_waited, link_wait_max, link_dropped;
    /* Block-accurate message timing (hw_main.c, docs/dsp-protocol.md §7). blk: the block
     * being processed, or between blocks the next one (0 in the test image, where messages act
     * at once). graph_late: graph activations (GRAPH_END) that came after their due block because
     * the build was not done; msg_late: other messages applied after their due block. Both must
     * stay 0: a late effect depends on processing speed. */
    /* node i has set-up (idle) work left, as its idle hook last said, or may have (a message
     * reached it since): a graph goes live with none left */
    uint32_t node_prep[ENGINE_MAX_NODES];
    uint32_t prep_next; /* round-robin position of graph_prep_step */
    uint32_t idle_next, idle_left; /* and of graph_idle; nodes that may have idle work */
    uint32_t blk, graph_late, msg_late;
    /* audio periods whose block went out late or not at all (the main loop was still busy
     * when the next one started; hardware only): while a graph played (LOAD word 12, must
     * stay 0: an overrun) and while one was built (word 13: silence goes out and the
     * per-block state is kept in step, engine_skip_block); silent blocks a fade-out for
     * GRAPH_BEGIN keeps before the graph is cleared (set by hw_main.c: every converter and
     * link buffer then holds silence for the build; 0 in the test image) */
    uint32_t skipped, skipped_build, fade_tail, tail_left;
    uint32_t span_max; /* cycles: longest time from a period's start until its outputs were out */
    /* cycles: longest step of the work between blocks (hardware): a block that falls due waits so long */
    uint32_t step_max;
    uint32_t reach_max; /* the same for a turn of the sounds' idle work: how far it reached into a period */
    uint32_t idle_max; /* cycles: longest call of graph_idle over the LOAD period (hardware) */
    uint32_t host_frame, host_gone; /* the number of the host's last new frame; blocks since it came */
    uint32_t lost; /* reports that found no room in the ring, since boot */
    uint32_t acc_late; /* FIR accelerator runs not finished within their period (acc.c) */
    uint32_t acc_refused;      /* channels that did not fit into a run, */
    uint32_t acc_refused_slot; /* and whose the last one was */
} engine;

extern engine g_eng;
extern float g_buf[BUF_COUNT][DSP_BLOCK];

/* Buffer `id`, the last one for a number behind it. The numbers are checked when they come from the host, but
 * they lie in g_eng, where a stray write of a sound reaches them: every number that is kept goes through here. */
/* TRLC-LINKS: REQ-FW-004, REQ-FW-055 */
static inline float *buf_at(uint32_t id) { return g_buf[dm_umin(id, BUF_COUNT - 1u)]; }

/* ---- calls into sounds (call.c) ---- */
uint32_t call_slot(void); /* the sound that runs */

/* The functions of a sound, as g_eng.stopped_in names them: function << 8 | slot. */
#define CALL_INIT    1u
#define CALL_PARAM   2u
#define CALL_PROCESS 3u
#define CALL_EVENT   4u
#define CALL_RESET   5u
#define CALL_IDLE    6u
/* After a start, once g_eng is clear: the call in which the DSP stopped before, and the marks. */
void call_start(void);
int call_init(node *nd);
void call_param(node *nd, uint32_t idx, float v);
void call_ramps(node *nd);
void call_process(node *nd, float *const *in, float *const *out);
/* (nothing if it has no such function) */
void call_event(node *nd, uint32_t kind, const uint32_t *a, uint32_t n);
void call_reset(node *nd);
/* Whether work is left; the sound has the function. */
uint32_t call_idle(node *nd);

void engine_init(void);
/* Run one block: transport triggers, every node, fades, meters. */
void engine_block(void);
/* A block the main loop could not process (hw_main.c): the per-block state that does not
 * belong to a node advances as in engine_block (transport, fades), so it stays in step with
 * the audio periods. */
void engine_skip_block(void);
/* Runs the slow set-up (blk_class.idle) of one node that runs, in turns: 1 if it has no work left, 2 if it
 * has; 0 if since the last block every node has said that it has none. */
uint32_t graph_idle(void);
/* Set-up of the nodes of a graph that is being built: one node's idle hook per call, in turn; returns the
 * number of nodes with work left (0: all set up). graph_prep_dirty: a message may have given them work. */
uint32_t graph_prep_step(void);
/* The time for the set-up is over: bypasses the nodes of the graph being built that have work left, and
 * tells the host (FAULT_SET_UP). */
void graph_prep_stop(void);
void graph_prep_dirty(void);
/* Account the load of the last block: busy cycles out of the cycles one block lasts. */
void engine_load(uint32_t busy_cycles, uint32_t block_cycles);
/* Reports the load every so many blocks from now on, 0 for never. */
void engine_load_every(uint32_t blocks);

/* ---- protocol (proto.c) ---- */

/* One message from the host (words as in proto.h). Returns 0 if it must be retried later
 * (the engine is fading out); the caller keeps it. */
int proto_rx(const uint32_t *m, uint32_t n);
/* A step of the check of a module that arrives, for the time between audio blocks; 0 when there
 * is none left. The last one answers its RES_END. */
int proto_check_step(void);
void proto_reset(void);
/* Queued DSP -> host words: a ring of whole messages. */
#define PROTO_OUT_WORDS 2048u
/* The longest report, its two head words included: the link takes no longer one, and it would hold
 * up every report after it. */
#define REPORT_MAX 256u
extern uint32_t proto_out[PROTO_OUT_WORDS];
extern uint32_t proto_out_head, proto_out_count;
/* Take one whole outbound message into dst (at most max words); returns its length or 0. */
uint32_t proto_take(uint32_t *dst, uint32_t max);
/* Words of the next queued report (id, len, payload), 0 if none. */
uint32_t proto_peek_len(void);

/* ---- graph operations used by the dispatcher (graph.c) ---- */
/* a: n words, type, part, flags, inputs, outputs, then the buffer ids. */
uint32_t graph_add(uint32_t slot, const uint32_t *a, uint32_t n);
uint32_t graph_param(uint32_t slot, uint32_t idx, float v, float ramp_ms);
uint32_t graph_bypass(uint32_t slot, uint32_t mode);
uint32_t graph_reset_node(uint32_t slot);
uint32_t graph_event(uint32_t slot, uint32_t kind, const uint32_t *a, uint32_t n);
void graph_part_event(uint32_t part, uint32_t kind, const uint32_t *a, uint32_t n);
/* Lists the buffers to clear before each block again. */
void graph_zero_list(void);
/* The transport's tempo to every parameter with PF_TEMPO. */
void graph_tempo(void);
/* Bypasses node i at once, without a fade, and tells the host why (FAULT_*). */
void graph_fault(uint32_t i, uint32_t reason, uint32_t value);
void graph_clear(void);
/* Runs node i for one block (run.c). */
void node_run(uint32_t i);
/* The outputs of the node that runs, when it is not to write into the buffers. */
extern float tmp_out[BLK_MAX_IO][DSP_BLOCK];
/* Where a node's output i goes in this block: from the engine's numbers, never from the array that the sound
 * was given. */
/* TRLC-LINKS: REQ-FW-004, REQ-FW-055 */
static inline float *node_out(const node *nd, uint32_t i)
{
    return nd->direct ? buf_at(nd->out[i]) : tmp_out[i];
}
/* Its inputs and outputs, at most BLK_MAX_IO: a stray write can reach the engine's copy of a class too. */
/* TRLC-LINKS: REQ-FW-004, REQ-FW-055 */
static inline uint32_t node_ins(const node *nd) { return dm_umin(nd->cls->n_in, BLK_MAX_IO); }
/* TRLC-LINKS: REQ-FW-004, REQ-FW-055 */
static inline uint32_t node_outs(const node *nd) { return dm_umin(nd->cls->n_out, BLK_MAX_IO); }
/* Its parameters, for the same reason at most as many as a node has room for. */
/* TRLC-LINKS: REQ-FW-120, REQ-FW-055 */
static inline uint32_t node_params(const node *nd) { return dm_umin(nd->cls->n_params, BLK_MAX_PARAMS); }
/* The nodes in the list, at most ENGINE_MAX_NODES: a module may have written over g_eng.n_nodes, which
 * nothing else reads to go through the list. */
uint32_t graph_count(void);
/* The blocks of the engine itself (blocks/registry.c), 0: no such type; the i-th of them. */
const blk_class *blk_find(uint32_t type);
const blk_class *blk_index(uint32_t i);
/* After a block that took too long: a module that keeps doing it is bypassed (watch.c). */
void watch_overrun(void);
void watch_reset(void);
/* The neural amp is free again (nam/nam.c). */
void nam_release(void);

/* ---- how loud the sounds are (level.c) ---- */
float eng_power(const float *x);
/* A node is added; at each block; after a sound has run, which may bypass it; MSG_NODE_LEVELS. */
void level_start(node *nd);
void level_age(void);
void level_check(node *nd, int ran);
void level_report(void);

/* ---- what nodes send (route.c) ---- */
void route_reset(void);
void route_clear(void);
/* Where the events of MIDI sources go: a part (PROTO_NONE: none), and to the host. */
void route_set(uint32_t part, uint32_t report);
/* At the start of a block, around a node, and at the end of a block. */
void route_begin(void);
void route_enter(uint32_t i);
void route_leave(void);
void route_meters(void);
/* Node i sends no more events: the notes it left on end. */
void route_silence(uint32_t i);

/* ---- step sequencer (seq.c) ---- */
void seq_reset(void);
uint32_t seq_notes(const uint32_t *a, uint32_t n);
uint32_t seq_pattern(const uint32_t *a, uint32_t n);
uint32_t seq_chain(const uint32_t *a, uint32_t n);
/* The steps of this block; sound 0: the position moves on without notes. */
void seq_block(int sound);

void graph_fade(float to, uint32_t blocks);

/* ---- the volume of the converter outputs (volume.c) ---- */
/* What is played now, where it goes, by how much each block and in how many. */
typedef struct { uint32_t now, to, step, left; } volume_ramp;
extern volume_ramp g_volume, g_volume_inverted;
/* Factors are the bits of a float from 0 to 1. `now` without a ramp: 0 at the start of a DSP. */
void volume_start(uint32_t now);
/* The status of OP_VOLUME; the ramp begins at the volume of this moment and takes a block at least. */
uint32_t volume_set(uint32_t to, float ramp_ms);
/* The factor at the start of the block, 0 (and a report) when a sound has written over it, and at its end. */
float volume_now(void);
float volume_step(void);
/* From 0 to where the volume was going, not faster than its ramp: after the outputs were silent. */
void volume_again(void);
/* OP_HELLO word 2: pins whose use on the board is not known, so that they stay inputs until the
 * host names them (dsp/board/pins.txt). Other bits mean nothing. */
#define PINS_USB       1u /* USB audio: DSP 1 */
#define PINS_OUTPUTS_B 2u /* converter outputs 8 to 15: DSP 2 */

#define SELFTEST_CRC            1u  /* link CRC known answer failed */
#define SELFTEST_DDR2_SMALL     2u  /* DDR2 under the assumed 32 MiB: the looper is shorter */
#define SELFTEST_NO_LOOPER      4u  /* no room for the loop arena: looper nodes are refused */
#define SELFTEST_DDR2_TOO_SMALL 8u  /* under the 8.5 MiB below the loop arena */
/* Mute (1) or unmute (0) everything this DSP sends out, with a ~5 ms fade (tuner). */
void engine_mute(int on);
/* Once a block on the board: the number of the last new frame of the host. After a second without one the
 * outputs fade to silence, until the next one comes. */
void engine_host(uint32_t frame);

/* ---- resources (res.c) ---- */
/* The status of an operation that must be tried again later (no ST_ code). */
#define RETRY 0xFFFFFFFFu
/* The status of one that is taken and answered later. */
#define LATER 0xFFFFFFFEu
void res_reset_all(void);
uint32_t res_begin(uint32_t id, uint32_t kind, uint32_t words);
uint32_t res_data(uint32_t id, uint32_t off, const uint32_t *w, uint32_t n);
uint32_t res_end(uint32_t id);
uint32_t res_free(uint32_t id);
/* An id alone does not say whether a resource is still the same. res_begun: how many have begun since the
 * start; res_serial: which of them has this id now, from 1 up; 0: none. */
uint32_t res_begun(void);
uint32_t res_serial(uint32_t id);
/* The class of module resource id, loaded for this graph; 0: *status says why. */
const blk_class *res_class(uint32_t id, uint32_t *status);
void res_forget_classes(void);

/* memory regions (mem.c): the hardware build points them at internal memory and DDR2 */
void mem_reset(void);
/* Buffer loops of the runtime (asm/eng_kern.s; C on the build host, graph.c): n a multiple
 * of 4, for eng_add of 8. dst = src; dst = dst + src; p = p * g with g = g0, g0 + dg, ... In eng_copy dst must not be
 * src + 1: one instruction would then load and store the same word. */
void eng_copy(float *dst, const float *src, uint32_t n);
void eng_add(float *dst, const float *src, uint32_t n);
/* One step of the moving values of a node's table (BLK_MAX_PARAMS places), `moves` > 0 of them, and a call of its
 * function for each. How many got where they go to. */
typedef struct {
    void (*param)(void *st, uint32_t i, float v);
    void *st;
} ramp_call;
uint32_t eng_ramps(moving *p, const ramp_call *to, uint32_t moves);
void eng_ramp(float *p, uint32_t n, float g0, float dg);

/* A gain over a block: the first value, and its step from sample to sample. */
typedef struct {
    float from, step;
} gain_way;
/* y = y * gains[0] + dry * gains[1], over one block. dry is y or lies apart from it. */
void eng_mix(float *y, const float *dry, const gain_way *gains);
/* The n > 0 inputs times a gain, over one block: into y one after the other, where in[] points from then on. y
 * lies apart from them. */
void eng_fade(float *y, float **in, const gain_way *gain, uint32_t n);
void mem_copy(void *dst, const void *src, uint32_t n);
uint32_t mem_sum(const uint32_t *p, uint32_t n); /* modulo 2^32; the unit only */
/* Low 32 bits of the core cycle counter (0 on the build host). */
uint32_t hw_cycles(void);
/* The FIR accelerator's chained run of the channels added in the last block (acc.c):
 * engine_block starts it before any node runs; graph_clear stops it. */
void acc_kick(void);
void acc_stop(void);
/* GRAPH_END: mem_alloc_hot's buffers to internal memory where it has room (mem.c). */
void mem_promote(void);
/* Whether the block arena holds all of so many words from an address as the DMA has it, with the bits of
 * MEM_LOCAL only. */
#define MEM_LOCAL 0x7FFFFu
int mem_int_holds(uint32_t at, uint32_t words);
void mem_setup(uint32_t *int_base, uint32_t int_words, uint32_t *ext_base, uint32_t ext_words);
/* External arena of the hardware build (DDR2); the internal arena stays the static pool. */
void mem_set_ext(uint32_t *ext_base, uint32_t ext_words);
void mem_set_loop(uint32_t *loop_base, uint32_t loop_words);
/* Free space in sizeof units (words on the SHARC, bytes on the build host). */
uint32_t mem_free_words(uint32_t region);
/* Resource memory: a separate arena so a new graph keeps downloaded IRs and models. */
void mem_set_res(uint32_t *res_words, uint32_t words);
void *res_alloc(uint32_t words, uint32_t bank);
void res_bank_reset(uint32_t bank);
void res_reset(void);

/* The engine's own transport. The one of block.h is a copy for sounds, which could write over it. */
extern transport g_clock;
void transport_reset(void);
void transport_set(uint32_t flags, float bpm, float swing, float pos);
void transport_prepare(void);
void transport_advance(void);

#endif
