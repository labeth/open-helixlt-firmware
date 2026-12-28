/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Board wiring as the engine assumes it. The specs leave the DSP-side audio routing open
 * (spec 05 §1); every assumption is one macro here and is listed in docs/dsp-io.md. The clock
 * pins follow the simulator's inferred board (open-helixlt-sim board::wiring::DspClocks).
 */
#ifndef BOARD_DSP_H
#define BOARD_DSP_H

#include "adsp2146x.h"

/* ---- clocks ---- */
#define BOARD_CLKIN_HZ      25000000u    /* simulator default (board value UNVERIFIED) */
/* CCLK = 2 x PLLM x CLKIN / PLLD = 2 x 18 x 25 MHz / 2 = 450 MHz (HWR 23-2, DS max 450 MHz) */
#define BOARD_PLLM          18u
#define BOARD_PLLD_FIELD    0u           /* 00 = /2 */
#define BOARD_CCLK_HZ       450000000u
/* DDR2 clock CCLK/2 (EPCKR 000 = 2:1, HWR A-9), link clock CCLK/3 (LCKR 10, HWR A-10) */
#define BOARD_EPCKR_FIELD   0u
#define BOARD_LCKR_FIELD    2u

/* ---- converter TDM (DSP 1 receives the ADCs, DSP 2 drives the DACs: spec 05 §1, §2) ----
 * TDM8, 32-bit slots, 48 kHz frames, the converters are the clock masters: frame sync on DAI
 * P16, bit clock on P17 (spec 05 §1.1). Transmit data on P18 (spec 05 §1.1: TDM8 data out),
 * slots 0-7 = outputs 0-7; outputs 8-15 on P20 (a guess: an input
 * until the host sets PINS_OUTPUTS_B). Receive data (no receive port is
 * known, spec 05 §1.1): P13 slots 0-7 = inputs 0-7, P19 slots 8-15 (assumptions).
 * Both DSPs use SPORT1 (its interrupt SP1I reaches P3I by default, HWR Table A-6). */
#define AUDIO_PIN_FS        16u
#define AUDIO_PIN_SCLK      17u
#define AUDIO_PIN_TX_A      18u
#define AUDIO_PIN_TX_B      20u
#define AUDIO_PIN_RX_A      13u
#define AUDIO_PIN_RX_B      19u
#define AUDIO_SLOTS         8u
/* Frame delay in bit clocks: 0, the first bit comes with the frame sync; 1, one clock after it (HWR rev. 1.1,
 * 11-23). Nobody knows what the converters expect. We send with 1 because that does no harm under both: a
 * converter that expects 0 gets our words one bit late, so half the level (hw_tdm.s, hw_tdm_signs). With 0, one
 * that expects 1 would get every sample doubled, and above half of full scale with the wrong sign. */
#define AUDIO_MFD_TX        1u
/* Received, neither does no harm. With 1 a converter that sends with the sync would give every sample doubled, and
 * noise only above half of full scale; with 0 one that sends a clock later would turn every small negative sample
 * into noise of full scale. So 1. */
#define AUDIO_MFD_RX        1u
#define AUDIO_IVN           IVN_P3I
#define AUDIO_IRPTL         IRPTL_P3I

/* ---- USB audio: the host's I2S0 (spec 05 §3) on DSP 1 (which DSP is UNVERIFIED) ----
 * 8 x 32-bit slots per 48 kHz frame, clocked like the converter port (P17 bit clock, P16
 * frame sync), so USB audio is sample-synchronous with the converters. SPORT2 transmits
 * DSP -> host on P05 (slot 0 marked: bit 0 = 1, the other slots bit 0 = 0, spec 05 §3.3),
 * SPORT3 receives host -> DSP on P06. The host's I2S0 is word-select slave (spec 05 §3.2):
 * the bit clock goes out on P20 (P17 routed through) and word select on P08 from PCG A
 * (external clock = the 24.576 MHz master clock on P07, frame sync / 128 = 192 kHz). The pins
 * are our own choice, given to the simulator as well: nothing of it starts, and P05, P08 and P20
 * stay inputs, until the host sets PINS_USB (dsp/board/pins.txt). */
#define USB_PIN_TX          5u
#define USB_PIN_RX          6u
#define USB_PIN_BCLK        20u
#define USB_PIN_WS          8u
#define USB_MCLK_PIN        7u
#define USB_MFD             0u           /* our own choice, given to the simulator as well */
#define USB_WS_DIV          128u         /* 24.576 MHz / 128 = 192 kHz */

/* ---- DSP 1 -> DSP 2 audio (spec 03 §5: LP0 receives, LP1 transmits on each DSP; the
 * chip-to-chip pairing is open): DSP 1 sends on LP1, DSP 2 receives on LP0. */
#define LINK_TX_LCTL        LCTL1
#define LINK_TX_II          IILB1
#define LINK_TX_IM          IMLB1
#define LINK_TX_C           CLB1
#define LINK_RX_LCTL        LCTL0
#define LINK_RX_II          IILB0
#define LINK_RX_IM          IMLB0
#define LINK_RX_C           CLB0

/* ---- host link (spec 03 §2, §4): SPI slave on the boot SPI port; ready = FLAG3 low.
 * Spec 03 §2 leaves the pin open (FLAG2 or FLAG3). The maker's firmware, seen in the
 * simulator and not measured on a unit, drives both high at its start and drops FLAG3 alone
 * when it is ready (open-helixlt-sim docs/open-questions.md, board 2). Nobody knows what FLAG2
 * does on the board, so it stays high
 * (docs/dsp-io.md). ---- */
#define LINK_SPICTL   SPICTL
#define LINK_SPISTAT  SPISTAT
#define LINK_RXSPI    RXSPI
#define LINK_TXSPI    TXSPI
#define LINK_IVN      IVN_P1I
#define LINK_IMASK    IRPTL_P1I
#define READY_FLAG_VALUE   FLAGS_FLG3
#define HIGH_FLAGS_VALUE   (FLAGS_FLG2 | FLAGS_FLG3)
#define HIGH_FLAGS_OUTPUT  (FLAGS_FLG2O | FLAGS_FLG3O)

/* ---- memory ----
 * DDR2, 32-bit words from 0x200000; at least 32 MiB assumed (UNVERIFIED). Checked against the
 * linked image by tools/ddr2_check.py. The engine needs what lies below the loop arena. */
#define DDR2_NEEDED_WORDS   0x00220000u
/* The block arena of the graph: delay lines, tables of modules (4 MiB). */
#define EXT_ARENA_BASE      0x00200000u
#define EXT_ARENA_WORDS     0x00100000u
/* (0x300000-0x30FFFF: .ext data, board/engine21469.mem) */
/* Host messages waiting for their due block (engine/hw_main.c, docs/dsp-protocol.md section 7). */
#define MSGQ_ARENA_BASE     0x00310000u
#define MSGQ_ARENA_WORDS    0x00010000u
/* The resource store's two banks (sound modules, impulse responses, models; engine/res.c):
 * 512 Ki words each. */
#define RES_ARENA_BASE      0x00320000u
#define RES_ARENA_WORDS     0x00100000u
/* The looper's loop and undo layer, to the end of the assumed 32 MiB: 64.2 s mono or 32.1 s
 * stereo (blocks/looper.c LOOP_WORDS). */
#define LOOP_ARENA_BASE     0x00420000u
#define LOOP_ARENA_WORDS    0x005E0000u

#endif
