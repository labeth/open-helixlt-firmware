// SPDX-License-Identifier: GPL-3.0-or-later
// The program of registers.rs, which puts instructions in the place of the words with a $.
    .section .data;
    .global _spi_dma_rx_done;
_spi_dma_rx_done:
    .word 0;
    .global __sharc_isr_table;
__sharc_isr_table:
    $table
// of the handler: the interrupt, MODE1, all buffer lengths; of the probe: I12 at its end
    .global _seen;
_seen:
    .word 0; .word 0; .word 0; .word 0;

    .section .text;
    .global _main;
_main:
    IDLE;
    JUMP _main;

_handler:
    DM(_seen) = R4;
    R0 = MODE1;
    DM(_seen + 1) = R0;
    R1 = 0;
    $note
    DM(_seen + 2) = R1;
    $overwrite
    I12 = DM(M7, I6);
    JUMP (M14, I12) (DB);
    NOP;
    RFRAME;

// void probe(uint32_t bits): both halves and saturation are on when the interrupts come
    .global _probe;
_probe:
    USTAT1 = R4;
    $fill
    BIT SET MODE1 0x202000;
    NOP;
    IRPTL = USTAT1;
    NOP; NOP; NOP; NOP;
    NOP; NOP; NOP; NOP;
    BIT CLR MODE1 0x202000;
    NOP;
    DM(_seen + 3) = I12;
    I12 = DM(M7, I6);
    JUMP (M14, I12) (DB);
    NOP;
    RFRAME;

    .global _tidy;
_tidy:
    $clear
    I12 = DM(M7, I6);
    JUMP (M14, I12) (DB);
    NOP;
    RFRAME;
