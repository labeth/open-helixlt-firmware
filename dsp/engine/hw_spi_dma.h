/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Host link word mover with chained DMA for OHL frames (open-helixlt-sdk docs/link-protocol.md) (spec 03 §2.1: 16-bit host frames). Design and register sequence follow
 * an earlier link_dma.c of open-helixlt-sdk; see
 * docs/third-party.md. Changes: a 16-frame receive ring with a completed-buffer count from
 * the receive DMA interrupt, so a main loop that falls a whole ring behind is detected
 * instead of reading half-overwritten frames; frames are taken whole from the ring once in
 * sync; four transmit frames in a circular chain, so a busy audio block does not resend a
 * stale frame.
 */
#ifndef HW_SPI_DMA_H
#define HW_SPI_DMA_H

#include <stdint.h>
#include "ohl.h"

#define SPI_DMA_RX_FRAMES 16u  /* receive ring, frames of OHL_FRAME_WORDS words (6.4 ms) */
#define SPI_DMA_TX_FRAMES 4u   /* transmit chain */

struct spi_dma_stats {
    uint32_t frames_ok;  /* frames handed to the link layer */
    uint32_t resyncs;    /* words skipped looking for marker + CRC */
    uint32_t laps;       /* the main loop fell a whole ring behind: data dropped */
    uint32_t tx_frames;  /* transmit frames refilled */
    uint32_t halfsyncs;  /* frame start moved by half a word (see hw_spi_dma.c) */
    uint32_t stamp_full; /* frames left for the host to resend: no room to stamp them */
};
extern volatile struct spi_dma_stats spi_dma_stats;
/* Receive buffers completed, counted by the receive DMA interrupt (hw_spi_dma_isr.s). */
extern volatile uint32_t spi_dma_rx_done;

/* Where the counts of blocks and of received frames begin. A test builds an image that starts just below
 * their limits (renders/age_check.sh): a unit that is never switched off gets there after 16 days. */
#ifndef FIRST_BLOCK
#define FIRST_BLOCK 0u
#endif

/* Route SPIB onto the link pins, start both chains (all transmit frames idle). */
void spi_dma_start(struct ohl *o);
/* Hands a received OHL frame (marker + CRC) to ohl_on_frame, or refills a transmit frame that went out
 * (ohl_next_frame): one of them, in turns while both wait, because a due block waits for the whole call.
 * Returns nonzero while more are waiting. */
uint32_t spi_dma_poll(struct ohl *o);
/* Nonzero when a whole frame may be waiting (the main loop must not sleep). */
uint32_t spi_dma_rx_pending(void);
/* Arrival stamps (docs/dsp-protocol.md §7). The audio interrupt calls spi_dma_snap(n) at
 * the start of audio period n: it records how many words the receive DMA had written by
 * then. Every frame the link layer accepts is stamped with its arrival block, the first
 * period n whose snapshot covers the frame's last word, and with the stream position of that
 * word. spi_dma_stamp(p) gives both for the frame that carried OHL inbound word p (counted
 * from boot, see spi_dma_in_total); stamps of frames before it are released. */
void spi_dma_snap(uint32_t n);
/* Words the receive DMA has written since the start (mod 2^32). */
uint32_t spi_dma_produced(void);
/* Payload words the link layer has accepted into its inbound buffer since boot. */
uint32_t spi_dma_in_total(void);
void spi_dma_stamp(uint32_t p, uint32_t *word_end, uint32_t *blk);
/* The receive DMA interrupt (P1I vector of hw_crt0.s). */
void spi_fast_isr(void);

#endif
