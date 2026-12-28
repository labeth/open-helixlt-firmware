// SPDX-License-Identifier: GPL-3.0-or-later
// Host-link receive DMA interrupt (P1I, entered directly from the vector of hw_crt0.s): the
// SPI receive chain has PCI set in every TCB, so this runs once per received frame buffer
// (1 KiB, ~400 us at 20.4 MHz) and only counts it (hw_spi_dma.c uses the count to tell how
// far the DMA is ahead of the main loop). Same entry rules as every handler here: PUSH STS,
// then leave SIMD/broadcast/secondary-register modes before the first store (PGR A-4).
.section .text
.global _spi_fast_isr
_spi_fast_isr:
    PUSH STS;
    BIT CLR MODE1 0x00E0A4FF;
    NOP;
    // R0 has 40 bits, a store 32 of them: it goes out through PX, in two words
    DM(I7, M7) = PX1;
    DM(I7, M7) = PX2;
    PX = R0;
    DM(I7, M7) = PX1;
    DM(I7, M7) = PX2;
    R0 = DM(_spi_dma_rx_done);
    R0 = R0 + 1;
    DM(_spi_dma_rx_done) = R0;
    PX1 = DM(2, I7);
    PX2 = DM(1, I7);
    R0 = PX;
    PX1 = DM(4, I7);
    PX2 = DM(3, I7);
    MODIFY(I7, 4);
    POP STS;
    RTI;
