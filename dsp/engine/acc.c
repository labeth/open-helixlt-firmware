/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * FIR accelerator jobs (HWR chapter 7 "FIR Accelerator", TCB table 3-19): every block that
 * hands work to the accelerator adds its channel in a block (acc_add), and the next block's
 * engine_block starts all of them as one chained run before any node runs (acc_kick). A run
 * therefore has a whole block period to finish: a block that adds a channel in block b reads
 * its outputs in block b + 2, while the run of block b + 1 writes the other half of its
 * double output buffer.
 *
 * Bounded by construction: on the board acc_kick reads the status once. If the previous run has not
 * finished (it should take a fraction of the period: HWR 7-50, (49 + 4 N + W (N / 4 + 2))
 * PCLK per channel), it counts g_eng.acc_late and lets it run for one more period, without the new
 * channels; the blocks then play that period's stale tail. Only a run that is late twice is stopped: what
 * the accelerator still writes after a stop is not known, and its addresses may belong to others by then:
 * if it writes back its place in the list of channels, a word of the block after next goes to the buffer of
 * the stopped run, which acc_ready does not know.
 * acc_ready tells a sound in every block whether the outputs that it is about to read are whole.
 * The accelerator's timing and arithmetic are the simulator's model of the HWR description
 * (open-helixlt-sim adsp2146x acc.rs) and are to be checked on the unit; what it carries at once:
 * docs/dsp-budget.md "Neural models and impulse responses".
 *
 * The build host has no accelerator: acc_available() is 0 there and the blocks keep their core
 * path.
 */
#include "engine.h"

#ifndef DSP_HOST
#include "adsp2146x.h"
#define REG(a) (*(volatile unsigned int *)(a))

#define ACC_MAX_CH 8u
/* The words of a channel (HWR table 3-19), from the lowest address: the chain pointer names the last one. */
enum { CP, CC, CM, CI, OB, OC, OM, OI, IB, IC, IM, II, CTL };
#define STOP_READS 20000u /* of the status, about a period: acc_stop waits no longer */
#ifdef DSP_TEST
/* The test image runs blocks back to back, without the period: acc_kick polls so often for the run. 0: the
 * run is late. The board never waits. */
uint32_t acc_test_wait = 100000u;
#endif
/* The channels of the run in progress and those of the next: the engine's own, as the accelerator reads them
 * while sounds run, and the acc_ch of a sound lies in its memory. */
static acc_ch acc_list[2][ACC_MAX_CH];
static uint32_t acc_next; /* which of the two is the next run's */
static uint32_t acc_n;
static uint32_t acc_busy; /* the periods of the run in progress, 0: none */
static uint32_t acc_whole = 1u; /* the channels of two blocks ago have run in time, or there were none */

/* TRLC-LINKS: REQ-FW-001 */
uint32_t acc_available(void) { return 1; }

/* TRLC-LINKS: REQ-FW-001 */
uint32_t acc_ready(void) { return acc_whole; }

/* TRLC-LINKS: REQ-FW-001 */
static uint32_t acc_addr(const void *p)
{
    return (uint32_t)p & MEM_LOCAL;
}

/* TRLC-LINKS: REQ-FW-001 */
void acc_ch_set(acc_ch *c, const float *coef, uint32_t taps, const float *in, uint32_t in_len,
                uint32_t ii, float *out)
{
    c->tcb[CC] = taps;
    c->tcb[CI] = acc_addr(coef);
    c->tcb[OI] = acc_addr(out);
    c->tcb[IB] = acc_addr(in);
    c->tcb[IC] = in_len;
    c->tcb[II] = acc_addr(in + ii);
}

/* What the accelerator reads and writes for a channel lies in the block arena. */
/* TRLC-LINKS: REQ-FW-001, REQ-FW-055 */
static int inside(const uint32_t *t)
{
    return t[CC] - 1u < FIRCTL2_TAPLEN && mem_int_holds(t[CI], t[CC]) && mem_int_holds(t[OI], DSP_BLOCK) &&
           mem_int_holds(t[IB], t[IC]) && t[II] - t[IB] < t[IC];
}

/* (a channel with an address or a length that is wrong does not run) */
/* TRLC-LINKS: REQ-FW-001, REQ-FW-055 */
uint32_t acc_add(acc_ch *c)
{
    uint32_t *t = acc_list[acc_next][acc_n % ACC_MAX_CH].tcb;
    if (acc_n >= ACC_MAX_CH) {
        g_eng.acc_refused++;
        g_eng.acc_refused_slot = call_slot();
        return 0;
    }
    mem_copy(t, c->tcb, CTL);
    if (!inside(t))
        return 0;
    t[CM] = t[OM] = t[IM] = 1;
    t[OB] = t[OI];
    t[OC] = DSP_BLOCK;
    t[CTL] = ((t[CC] - 1u) & FIRCTL2_TAPLEN) | ((uint32_t)DSP_BLOCK << FIRCTL2_WINDOW_SHIFT & FIRCTL2_WINDOW);
    acc_n++;
    return 1;
}

/* (reading the status clears it) */
/* TRLC-LINKS: REQ-FW-001 */
static int done(void)
{
    if (acc_busy && (REG(FIRDMASTAT) & FIRDMASTAT_FIR_DMAACDONE))
        acc_busy = 0;
    return !acc_busy;
}

/* TRLC-LINKS: REQ-FW-001 */
void acc_kick(void)
{
    uint32_t k, n = acc_n, periods = acc_busy;
    acc_ch *run = acc_list[acc_next];
    acc_n = 0;
#ifdef DSP_TEST
    LOOP_MAX(100000)
    for (k = 0; !done() && k < acc_test_wait; k++)
        ;
#endif
    /* (what was added while a late run went on has not run) */
    acc_whole = done() && periods < 2u;
    if (acc_busy) {
        g_eng.acc_late++;
        if (acc_busy++ == 1u)
            return;
    }
    REG(FIRCTL1) = 0;
    acc_busy = 0;
    if (n == 0)
        return;
    LOOP_MAX(8)
    for (k = 0; k < n; k++)
        run[k].tcb[CP] = acc_addr(&run[k + 1u < n ? k + 1u : 0u].tcb[CTL]);
    REG(CPFIR) = acc_addr(&run[0].tcb[CTL]);
    acc_next ^= 1u;
    (void)REG(FIRDMASTAT); /* clear the sticky done bits of the last run */
    REG(FIRCTL1) = FIRCTL1_FIR_EN | FIRCTL1_FIR_DMAEN | ((n - 1u) << 1);
    acc_busy = 1;
}

/* TRLC-LINKS: REQ-FW-001 */
void acc_stop(void)
{
    uint32_t k;
    LOOP_MAX(STOP_READS)
    for (k = 0; !done() && k < STOP_READS; k++)
        ;
    REG(FIRCTL1) = 0;
    acc_busy = 0;
    acc_n = 0;
    acc_whole = 1u;
}
#else
/* TRLC-LINKS: REQ-FW-001 */
uint32_t acc_available(void) { return 0; }
/* (out is written by the accelerator on the SHARC: not const) */
/* TRLC-LINKS: REQ-FW-001 */
void acc_ch_set(acc_ch *c, const float *coef, uint32_t taps, const float *in, uint32_t in_len,
                uint32_t ii, float *out) // NOLINT(readability-non-const-parameter)
{
    (void)c; (void)coef; (void)taps; (void)in; (void)in_len; (void)ii; (void)out;
}
/* TRLC-LINKS: REQ-FW-001 */
uint32_t acc_add(acc_ch *c)
{
    (void)c;
    return 0;
}
/* TRLC-LINKS: REQ-FW-001 */
uint32_t acc_ready(void) { return 1; }
/* TRLC-LINKS: REQ-FW-001 */
void acc_kick(void) {}
/* TRLC-LINKS: REQ-FW-001 */
void acc_stop(void) {}
#endif
