/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * The engine on the ADSP-21469: clocks, converter TDM on SPORT1 with chained DMA, the DSP 1 ->
 * DSP 2 audio link on link port 0, the host link (docs/dsp-protocol.md §1) and the block loop with the load
 * meter. docs/dsp-engine.md describes the timing; board_dsp.h holds the board assumptions.
 *
 * Both DSPs boot the same image (spec 03 §3.1). Until the host says which DSP this is
 * (OP_HELLO), only the host link runs; then DSP 1 starts receiving the converters and sending
 * the link, DSP 2 starts receiving the link and driving the converters.
 *
 * Sources: ADSP-214xx HWR rev 1.1 (PLL ch. 23 and PMCTL Table A-3; SPORT ch. 11, SPCTL
 * Table A-84, SPMCTL, multichannel mode 11-27..; DMA chaining 3-33..3-46, TCB order 3-35;
 * link ports ch. 5, LCTL Table A-31, LSTAT A-32; SRU appendix A tables A-76..A-89).
 */
#include <sharc.h>
#include "board_dsp.h"
#include "dmath.h"
#include "engine.h"
#include "module.h"
#include "proto.h"
#include "ohl.h"
#include "msgq.h"
#include "hw_line.h"
#include "hw_spi_dma.h"
#include "adsp2146x_dma.h"

#define REG(a) (*(volatile unsigned int *)(a))

void ready_init(void);
void ready_assert(void);

/* TRLC-LINKS: REQ-FW-123 */
static void irq_off(void) { __builtin_sysreg_bit_clr(SYSREG_MODE1, MODE1_IRPTEN); }
/* TRLC-LINKS: REQ-FW-123 */
static void irq_on(void) { __builtin_sysreg_bit_set(SYSREG_MODE1, MODE1_IRPTEN); }

/* ---------------------------------------------------------------- clocks */

/* TRLC-LINKS: REQ-FW-124 */
static void spin(uint32_t n)
{
    volatile uint32_t i;
    for (i = 0; i < n; i++)
        ;
}

/* HWR 23-4: put the PLL in bypass, change the multiplier, wait, leave bypass, wait for lock;
 * then new dividers with DIVEN in a separate write (A-9 forbids DIVEN with a PLLBP change). */
/* TRLC-LINKS: REQ-FW-124 */
static void pll_init(void)
{
    uint32_t p = REG(PMCTL);
    p |= PMCTL_PLLBP;
    REG(PMCTL) = p;
    spin(64);
    p &= ~(PMCTL_PLLM | PMCTL_INDIV);
    p |= ADSP_FIELD_VAL(PMCTL_PLLM, PMCTL_PLLM_SHIFT, BOARD_PLLM);
    REG(PMCTL) = p;
    /* PLL lock: at least 4096 CLKIN cycles in bypass before leaving it (HWR 23-8). The loop
     * runs at CLKIN in bypass and takes more than one cycle per iteration. */
    spin(8192);
    p &= ~PMCTL_PLLBP;
    REG(PMCTL) = p;
    spin(64);
    p &= ~(PMCTL_PLLD | PMCTL_EPCKR | PMCTL_LCKR);
    p |= ADSP_FIELD_VAL(PMCTL_PLLD, PMCTL_PLLD_SHIFT, BOARD_PLLD_FIELD) |
         ADSP_FIELD_VAL(PMCTL_EPCKR, PMCTL_EPCKR_SHIFT, BOARD_EPCKR_FIELD) |
         ADSP_FIELD_VAL(PMCTL_LCKR, PMCTL_LCKR_SHIFT, BOARD_LCKR_FIELD) | PMCTL_DIVEN;
    REG(PMCTL) = p;
    spin(64);
}

/* What decides about our interrupts and the accelerator and is written nowhere else, as after a reset (HWR
 * appendix B): which peripheral has which interrupt; all clocks on, the FIR accelerator chosen (HWR A-11 to
 * A-13). The boot program that ran before us may have left something else. */
/* TRLC-LINKS: REQ-FW-429 */
static void known_state(void)
{
    REG(PICR0) = 0x0A418820u;
    REG(PICR1) = 0x16A4A0E6u;
    REG(PICR2) = 0x2307B9ACu;
    REG(PICR3) = 0x00000012u;
    REG(PMCTL1) = 0;
}

/* ---------------------------------------------------------------- SRU */

/* TRLC-LINKS: REQ-FW-124 */
static void set_field(uint32_t reg, uint32_t shift, uint32_t width, uint32_t value)
{
    uint32_t m = ((1u << width) - 1u) << shift;
    REG(reg) = (REG(reg) & ~m) | ((value << shift) & m);
}

static const uint32_t sru_pin_regs[5] = {SRU_PIN0, SRU_PIN1, SRU_PIN2, SRU_PIN3, SRU_PIN4};
static const uint32_t sru_pben_regs[4] = {SRU_PBEN0, SRU_PBEN1, SRU_PBEN2, SRU_PBEN3};

/* Pin n's output source: field (n-1) % 4 of SRU_PIN((n-1)/4), 7 bits (Figures A-79..A-83);
 * output enable: field (n-1) % 5 of SRU_PBEN((n-1)/5), 6 bits (Figures A-86..A-89). */
/* TRLC-LINKS: REQ-FW-124 */
static void pin_output(uint32_t pin, uint32_t pin_src, uint32_t pben_src)
{
    set_field(sru_pin_regs[(pin - 1u) / 4u], 7u * ((pin - 1u) % 4u), 7u, pin_src);
    set_field(sru_pben_regs[(pin - 1u) / 5u], 6u * ((pin - 1u) % 5u), 6u, pben_src);
}

/* TRLC-LINKS: REQ-FW-124 */
static void pin_input(uint32_t pin)
{
    set_field(sru_pben_regs[(pin - 1u) / 5u], 6u * ((pin - 1u) % 5u), 6u, SRU_PBEN_SRC_LOW);
}

#define DPI_MISO_PBEN 0xFC0u /* the field of DPI P02 in SRU2_PBEN0 */

/* Every DAI and DPI pin an input, before any port starts; MISO alone stays as the boot left it
 * until the host link takes it over. After a reset the chip has the pins follow its serial ports
 * (HWR appendix B, SRU_PBEN0-3: P05 and P06 the data of SPORT1, P09 and P10 that of SPORT2), so
 * a port that transmits would drive pins that nobody chose. */
/* TRLC-LINKS: REQ-FW-342 */
static void pins_to_inputs(void)
{
    uint32_t pin;
    for (pin = 1; pin <= 20u; pin++)
        pin_input(pin);
    REG(SRU2_PBEN0) &= DPI_MISO_PBEN;
    REG(SRU2_PBEN1) = 0;
    REG(SRU2_PBEN2) = 0;
}

/* ---------------------------------------------------------------- converter TDM */

#define TDM_WORDS (DSP_BLOCK * AUDIO_SLOTS)
#define TX_FILL_READS 1000u /* reads of a control register: the DMA needs a few */
#define PORT_REST 3u /* the buffers that play when the pins get the port are zeros by then */

/* DMA TCB in ascending address order {CP, C, IM, II}; the chain pointer addresses II
 * (HWR 3-35: "points to the highest address of the TCB"). */
typedef struct tcb { uint32_t cp, c, im, ii; } tcb;

/* the two data lines of the converters: DSP 1 receives, DSP 2 sends */
static line_block buf_a[2], buf_b[2];
static tcb tcb_a[2], tcb_b[2];
static volatile uint32_t audio_pending, audio_done_buf, audio_overruns;
/* audio periods since the converters started: period n starts with the n-th interrupt, and
 * the block processed after it is block n (g_eng.blk) */
static volatile uint32_t audio_n = FIRST_BLOCK;
/* (diagnostics, read by the simulator: cycle count at the last period start; for the last
 * block that went out late: its number, the start delay and the processing time) */
static volatile uint32_t audio_t;
uint32_t late_n, late_start, late_busy;
static uint32_t audio_next;
static uint32_t role; /* 0 none, 1 DSP 1, 2 DSP 2 */
static uint32_t port_rest; /* periods until the converter port may carry sound (tdm_watch) */
/* periods in a row that the main loop left alone. After so many it has stopped (no set-up of a graph takes
 * as long), and the outputs would repeat their last two blocks until the host resets the DSP. */
#define STUCK_BLOCKS 8u
static uint32_t audio_stuck;

/* TRLC-LINKS: REQ-FW-229 */
static void tdm_silence(uint32_t which)
{
    const uint32_t b = which & 1u;
    line_silence(&buf_a[b]);
    line_silence(&buf_b[b]);
    /* the other one goes out now, and a zero follows it (hw_tdm.s, hw_tdm_signs) */
    buf_a[b ^ 1u].word[TDM_WORDS - 1u] &= ~0xFFu;
    buf_b[b ^ 1u].word[TDM_WORDS - 1u] &= ~0xFFu;
    /* and its waiting frame is of before the silence */
    mem_zero(buf_a[b ^ 1u].word + LINE_WORDS, LINE_SLOTS);
    mem_zero(buf_b[b ^ 1u].word + LINE_WORDS, LINE_SLOTS);
}

#define CP_PCI (1u << 19)
/* TRLC-LINKS: REQ-FW-123 */
static uint32_t cp_of(tcb *t) { return ((uint32_t)&t->ii & 0x7FFFFu) | CP_PCI; }

static void lp_isr_take(void);
extern uint32_t lp_sync_isr;
static void lp_isr_send(void);

/* Start of an audio period: the converter buffers swap; the host link's word count is
 * snapshotted (arrival stamps, hw_spi_dma.h) and DSP 2 takes the block DSP 1 sent in the
 * period before (lp_isr_take), all at the same point of the period whatever the main loop
 * is doing. */
/* TRLC-LINKS: REQ-FW-123 */
static void audio_isr(void)
{
    audio_done_buf = audio_next;
    audio_next ^= 1u;
    if (audio_pending) {
        audio_overruns++;
        if (++audio_stuck >= STUCK_BLOCKS && role == 2)
            tdm_silence(audio_done_buf);
    } else {
        audio_stuck = 0;
    }
    audio_n++;
    audio_t = hw_cycles();
    spi_dma_snap(audio_n);
    if (role == 2)
        lp_isr_take();
    else if (role == 1)
        lp_isr_send();
    audio_pending = 1;
}

/* TRLC-LINKS: REQ-FW-123 */
static void tdm_chain(tcb *t, const uint32_t *first, const uint32_t *second)
{
    uint32_t k;
    for (k = 0; k < 2u; k++) {
        t[k].ii = (uint32_t)(k == 0u ? first : second);
        t[k].im = 1;
        t[k].c = TDM_WORDS;
        t[k].cp = cp_of(&t[k ^ 1u]);
    }
}

/* Whether the DMA has filled the buffers `full` of the transmitter with the control register `spctl`. A port that
 * goes on with an empty buffer sends a word too much, and may stay that word behind for good; so its channels are
 * enabled last (HWR rev. 1.1, 11-60 and 11-61 steps 7 and 8). */
/* TRLC-LINKS: REQ-FW-434 */
static int tx_filled(uint32_t spctl, uint32_t full)
{
    uint32_t k;
    for (k = 0; k < TX_FILL_READS; k++)
        if ((REG(spctl) & full) == full)
            return 1;
    return 0;
}

/* The data pins of DSP 2: low, or the port. */
/* TRLC-LINKS: REQ-FW-342, REQ-FW-343, REQ-FW-435 */
static void tdm_pins(uint32_t port)
{
    pin_output(AUDIO_PIN_TX_A, port ? SRU_PIN_SRC_SPORT1_DA_O : SRU_PIN_SRC_LOW,
               port ? SRU_PBEN_SRC_SPORT1_DA_PBEN_O : SRU_PBEN_SRC_HIGH);
    if (g_eng.pins & PINS_OUTPUTS_B)
        pin_output(AUDIO_PIN_TX_B, port ? SRU_PIN_SRC_SPORT1_DB_O : SRU_PIN_SRC_LOW,
                   port ? SRU_PBEN_SRC_SPORT1_DB_PBEN_O : SRU_PBEN_SRC_HIGH);
}

/* The port begins with the buffers `first`, at the next edge of the frame sync. */
/* TRLC-LINKS: REQ-FW-123, REQ-FW-434 */
static void port_start(uint32_t tx, uint32_t first)
{
    port_rest = PORT_REST;
    /* Chain pointers first; enabling SDEN with SCHEN then loads the first TCB (HWR 3-33). */
    REG(CPSP1A) = cp_of(&tcb_a[first]);
    REG(CPSP1B) = cp_of(&tcb_b[first]);
    REG(SPCTLN1) = SPCTLN_FSED; /* never in the middle of a frame sync (HWR A-85) */
    REG(SPCTL1) = ADSP_FIELD_VAL(SPCTL_SLEN, SPCTL_SLEN_SHIFT, 31u) | SPCTL_SDEN_A | SPCTL_SCHEN_A |
                  SPCTL_SDEN_B | SPCTL_SCHEN_B | (tx ? SPCTL_SPTRAN : 0u);
    if (tx && !tx_filled(SPCTL1, SPCTL_DXS_A | SPCTL_DXS_B))
        return; /* no port without words: the pins stay low */
    REG(SPMCTL1) = SPMCTL_MCEA | SPMCTL_MCEB |
                   ADSP_FIELD_VAL(SPMCTL_MFD, SPMCTL_MFD_SHIFT, tx ? AUDIO_MFD_TX : AUDIO_MFD_RX) |
                   ADSP_FIELD_VAL(SPMCTL_NCH, SPMCTL_NCH_SHIFT, AUDIO_SLOTS - 1u);
}

/* TRLC-LINKS: REQ-FW-123, REQ-FW-342, REQ-FW-343 */
static void audio_start(uint32_t tx)
{
    pin_input(AUDIO_PIN_FS);
    pin_input(AUDIO_PIN_SCLK);
    set_field(SRU_CLK0, SRU_CLK0_SPORT1_CLK_I_SHIFT, 5u, AUDIO_PIN_SCLK - 1u);
    set_field(SRU_FS0, SRU_FS0_SPORT1_FS_I_SHIFT, 5u, AUDIO_PIN_FS - 1u);
    if (tx) {
        tdm_pins(0);
    } else {
        pin_input(AUDIO_PIN_RX_A);
        pin_input(AUDIO_PIN_RX_B);
        set_field(SRU_DAT0, SRU_DAT0_SPORT1_DA_I_SHIFT, 6u, AUDIO_PIN_RX_A - 1u);
        set_field(SRU_DAT0, SRU_DAT0_SPORT1_DB_I_SHIFT, 6u, AUDIO_PIN_RX_B - 1u);
    }
    tdm_chain(tcb_a, buf_a[0].word, buf_a[1].word);
    tdm_chain(tcb_b, buf_b[0].word, buf_b[1].word);
    audio_next = 0;
    audio_pending = 0;
    sharc_install_isr(AUDIO_IVN, audio_isr);
    __builtin_sysreg_bit_set(SYSREG_IMASK, AUDIO_IRPTL);
    /* Every TDM slot active (channel select, one bit per slot). */
    REG(SP1CS0) = (1u << AUDIO_SLOTS) - 1u;
    port_start(tx, 0);
}

/* Samples: 24-bit (or more) left-aligned in 32-bit slots (spec 05 §3.3 uses the same form).
 * The conversions are hw_tdm.s (assembly): 8 channels per call. */
void hw_tdm_in(const uint32_t *tdm, float *dst);
void hw_tdm_out_usb(const float *src, uint32_t *tdm);

/* TRLC-LINKS: REQ-FW-123 */
static void tdm_to_bufs(uint32_t b)
{
    hw_tdm_in(buf_a[b & 1u].word, g_buf[BUF_HW_IN]);
    hw_tdm_in(buf_b[b & 1u].word, g_buf[BUF_HW_IN + AUDIO_SLOTS]);
}

/* The second line stays all zeros while its pin is an input. */
/* TRLC-LINKS: REQ-FW-123, REQ-FW-343, REQ-FW-368, REQ-FW-428 */
static void bufs_to_tdm(uint32_t which)
{
    static uint32_t before; /* the buffer of the block before */
    const uint32_t b = which & 1u, last = before & 1u;
    const uint32_t scale = line_scale(g_eng.output);
    const float *src = (const float *)g_buf + BUF_HW_OUT * DSP_BLOCK;
    line_out(&buf_a[b], &buf_a[last], src, scale);
    if (g_eng.pins & PINS_OUTPUTS_B)
        line_out(&buf_b[b], &buf_b[last], src + AUDIO_SLOTS * DSP_BLOCK, scale);
    before = b;
}

/* ---------------------------------------------------------------- USB audio (host I2S0) */

static uint32_t usb_tx[2][TDM_WORDS], usb_rx[2][TDM_WORDS];
static tcb tcb_ut[2], tcb_ur[2];
static uint32_t usb_on;

/* TRLC-LINKS: REQ-FW-123, REQ-FW-006 */
static void usb_start(void)
{
    /* both SPORTs slaved to the converter clocks, started right after SPORT1 so all three
     * run in the same frames; usb_block picks buffers by the DMA position anyway */
    set_field(SRU_CLK0, SRU_CLK0_SPORT2_CLK_I_SHIFT, 5u, AUDIO_PIN_SCLK - 1u);
    set_field(SRU_FS0, SRU_FS0_SPORT2_FS_I_SHIFT, 5u, AUDIO_PIN_FS - 1u);
    set_field(SRU_CLK0, SRU_CLK0_SPORT3_CLK_I_SHIFT, 5u, AUDIO_PIN_SCLK - 1u);
    set_field(SRU_FS0, SRU_FS0_SPORT3_FS_I_SHIFT, 5u, AUDIO_PIN_FS - 1u);
    pin_output(USB_PIN_TX, SRU_PIN_SRC_SPORT2_DA_O, SRU_PBEN_SRC_SPORT2_DA_PBEN_O);
    pin_input(USB_PIN_RX);
    set_field(SRU_DAT1, SRU_DAT1_SPORT3_DA_I_SHIFT, 6u, USB_PIN_RX - 1u);
    /* clocks for the host's word-select slave I2S0: bit clock = P17, word select from PCG A */
    pin_input(USB_MCLK_PIN);
    set_field(SRU_CLK4, SRU_CLK4_PCG_EXTA_I_SHIFT, 5u, USB_MCLK_PIN - 1u);
    REG(PCG_CTLA1) = PCG_CTL1_CLKxSOURCE | PCG_CTL1_FSxSOURCE | 2u;
    REG(PCG_CTLA0) = PCG_CTL0_ENFSx | PCG_CTL0_ENCLKx | USB_WS_DIV;
    pin_output(USB_PIN_BCLK, SRU_PIN_SRC_DAI_PB17_O, SRU_PBEN_SRC_HIGH);
    pin_output(USB_PIN_WS, SRU_PIN_SRC_PCG_FSA_O, SRU_PBEN_SRC_HIGH);

    tdm_chain(tcb_ut, usb_tx[0], usb_tx[1]);
    tdm_chain(tcb_ur, usb_rx[0], usb_rx[1]);
    tcb_ut[0].cp &= ~CP_PCI; /* no interrupts: SPORT1's block interrupt paces everything */
    tcb_ut[1].cp &= ~CP_PCI;
    tcb_ur[0].cp &= ~CP_PCI;
    tcb_ur[1].cp &= ~CP_PCI;
    REG(SP2CS0) = (1u << AUDIO_SLOTS) - 1u;
    REG(SP3CS0) = (1u << AUDIO_SLOTS) - 1u;
    REG(CPSP2A) = (uint32_t)&tcb_ut[0].ii & 0x7FFFFu;
    REG(CPSP3A) = (uint32_t)&tcb_ur[0].ii & 0x7FFFFu;
    REG(SPCTLN2) = REG(SPCTLN3) = SPCTLN_FSED;
    REG(SPCTL2) = ADSP_FIELD_VAL(SPCTL_SLEN, SPCTL_SLEN_SHIFT, 31u) | SPCTL_SDEN_A |
                  SPCTL_SCHEN_A | SPCTL_SPTRAN;
    (void)tx_filled(SPCTL2, SPCTL_DXS_A);
    REG(SPMCTL2) = SPMCTL_MCEA | ADSP_FIELD_VAL(SPMCTL_MFD, SPMCTL_MFD_SHIFT, USB_MFD) |
                   ADSP_FIELD_VAL(SPMCTL_NCH, SPMCTL_NCH_SHIFT, AUDIO_SLOTS - 1u);
    REG(SPCTL3) = ADSP_FIELD_VAL(SPCTL_SLEN, SPCTL_SLEN_SHIFT, 31u) | SPCTL_SDEN_A |
                  SPCTL_SCHEN_A;
    REG(SPMCTL3) = SPMCTL_MCEA | ADSP_FIELD_VAL(SPMCTL_MFD, SPMCTL_MFD_SHIFT, USB_MFD) |
                   ADSP_FIELD_VAL(SPMCTL_NCH, SPMCTL_NCH_SHIFT, AUDIO_SLOTS - 1u);
    usb_on = 1;
}

/* The buffer of a two-buffer chain the DMA is not in (0 or 1). */
/* TRLC-LINKS: REQ-FW-123, REQ-FW-006 */
static uint32_t idle_buf(uint32_t ii_reg, uint32_t (*b)[TDM_WORDS])
{
    /* index registers keep no upper address bits (HWR 3-4): the SDK helper */
    uint32_t a = dma_index_of(REG(ii_reg), b[0]);
    return a < TDM_WORDS ? 1u : 0u;
}

/* TRLC-LINKS: REQ-FW-123, REQ-FW-006 */
static void usb_in(void)
{
    hw_tdm_in(usb_rx[idle_buf(IISP3A, usb_rx)], g_buf[BUF_USB_IN]);
}

/* TRLC-LINKS: REQ-FW-123, REQ-FW-006 */
static void usb_out(void)
{
    /* with the spec 05 §3.3 alignment marker: bit 0 of slot 0 set, of the other slots clear */
    hw_tdm_out_usb(g_buf[BUF_USB_OUT], usb_tx[idle_buf(IISP2A, usb_tx)]);
}

/* ---------------------------------------------------------------- the place in the frame */

/* A word too much or too little shifts every later one by a slot: channels change places, and what follows a
 * wrong word can be near full scale, behind the guard and the volume. So every period looks whether the port has
 * missed a word (DERR) and whether the DMA is as many words ahead of the slot as it was after the start. The
 * manual does not say to which slot CHNL belongs while one ends (HWR 11-24, A-170), so no number is expected, and
 * a difference counts when three looks over most of a slot agree. */
#define SLOT_CYCLES (BOARD_CCLK_HZ / (48000u * AUDIO_SLOTS))
#define PORT_LOOKS  3u
#define PORT_STARTS 8u /* then the port stays silent until the host resets the DSP */
static uint32_t port_lead, port_moved, port_starts;

/* TRLC-LINKS: REQ-FW-435 */
static uint32_t tdm_lead(void)
{
    uint32_t slot, at;
    do {
        slot = REG(SPMCTL1) & SPMCTL_CHNL;
        at = REG(IISP1A);
    } while ((REG(SPMCTL1) & SPMCTL_CHNL) != slot);
    return (at - (slot >> SPMCTL_CHNL_SHIFT)) % AUDIO_SLOTS;
}

/* TRLC-LINKS: REQ-FW-435 */
static uint32_t tdm_missed(void) { return REG(SPCTL1) & (SPCTL_DERR_A | SPCTL_DERR_B); }

/* TRLC-LINKS: REQ-FW-435 */
static int tdm_in_place(void)
{
    uint32_t k, t;
    if (tdm_missed())
        return 0;
    for (k = 0; k < PORT_LOOKS; k++) {
        if (tdm_lead() == port_lead)
            return 1;
        t = hw_cycles();
        while (hw_cycles() - t < SLOT_CYCLES / PORT_LOOKS)
            ;
    }
    return 0;
}

/* The pins low at once, and the host is told. The port itself runs on until tdm_again, for its interrupts are the
 * engine's clock. */
/* TRLC-LINKS: REQ-FW-435 */
static void tdm_stop(void)
{
    uint32_t m[4];
    if (role == 2)
        tdm_pins(0);
    port_moved = 1;
    m[0] = PROTO_NONE;
    m[1] = FAULT_PORT;
    m[2] = port_starts;
    m[3] = g_eng.graph;
    (void)engine_report(MSG_NODE_FAULT, m, 4);
}

/* The port starts anew with the buffer whose turn it is, which is silent. Only right after the start of a period:
 * the next frame is then the one that would have come, and the hand-off between the DSPs keeps its place. After
 * the looks of tdm_in_place that is the next period. */
/* TRLC-LINKS: REQ-FW-435 */
static void tdm_again(void)
{
    if (port_starts >= PORT_STARTS || hw_cycles() - audio_t > SLOT_CYCLES / 2u)
        return;
    port_starts++;
    port_moved = 0;
    REG(SPMCTL1) = 0; /* clears the buffers and DERR (HWR tables A-84, A-86) */
    REG(SPCTL1) = 0;
    port_start(role == 2, audio_next & 1u);
}

/* The port has had silence for its first periods: from here on it carries sound. */
/* TRLC-LINKS: REQ-FW-435 */
static void tdm_open(void)
{
    port_lead = tdm_lead();
    if (role != 2)
        return;
    tdm_pins(1);
    if (port_starts > 0u)
        volume_again();
}

#ifdef PAD_START_CYCLES
/* Only in the image of renders/restarts.py: every eighth period the port goes off and on again, 64 times, each
 * PAD_START_CYCLES later in the frame than the last. The first after 0.1 s, when the graph plays. */
/* TRLC-LINKS: REQ-FW-434 */
static int pad_starts(void)
{
    static uint32_t periods __attribute__((section(".bss2"))), place __attribute__((section(".bss2")));
    uint32_t t;
    if (port_rest > 0u || role != 2 || place >= 64u || ++periods < 160u || periods % 8u != 0u)
        return 0;
    tdm_pins(0);
    t = hw_cycles();
    while (hw_cycles() - t < place * PAD_START_CYCLES)
        ;
    place++;
    REG(SPMCTL1) = 0;
    REG(SPCTL1) = 0;
    port_start(1u, audio_next & 1u);
    return 1;
}
#endif

/* Once a period, before its sound: whether the port may carry it. */
/* TRLC-LINKS: REQ-FW-435 */
static int tdm_watch(void)
{
#ifdef PAD_START_CYCLES
    if (pad_starts())
        return 0;
#endif
    if (!port_moved && (port_rest > 0u ? tdm_missed() != 0u : !tdm_in_place()))
        tdm_stop();
    if (port_moved) {
        tdm_again();
        return 0;
    }
    if (port_rest > 0u && --port_rest == 0u)
        tdm_open();
    return port_rest == 0u;
}

/* ---------------------------------------------------------------- DSP link (link port 0) */

/* One block: header {magic | sequence}, then LINK_CH channels of DSP_BLOCK floats. */
#define LP_MAGIC   0xA0D10000u
#define LP_WORDS   (1u + LINK_CH * DSP_BLOCK)
static uint32_t lp_buf[2][LP_WORDS];
static uint32_t lp_cur, lp_armed, lp_errors, lp_missed;

/* (Re)start a link DMA. The port stays enabled (LEN): clearing LEN flushes the words already
 * in its buffer (HWR 5-16), which loses words of a block that has started to arrive. Only
 * LDEN is toggled, which (re)loads the DMA parameters (HWR 5-19). */
/* TRLC-LINKS: REQ-FW-123, REQ-FW-056 */
static void lp_dma(uint32_t lctl, uint32_t ii, uint32_t im, uint32_t cnt, uint32_t *b, uint32_t n,
                   uint32_t dir)
{
    REG(lctl) = LCTL_LEN | dir;
    REG(ii) = (uint32_t)b;
    REG(im) = 1;
    REG(cnt) = n;
    REG(lctl) = LCTL_LEN | LCTL_LDEN | dir;
}

/* TRLC-LINKS: REQ-FW-123, REQ-FW-056 */
static void lp_arm(uint32_t *b, uint32_t tx)
{
    if (tx)
        lp_dma(LINK_TX_LCTL, LINK_TX_II, LINK_TX_IM, LINK_TX_C, b, LP_WORDS, LCTL_LTRAN);
    else
        lp_dma(LINK_RX_LCTL, LINK_RX_II, LINK_RX_IM, LINK_RX_C, b, LP_WORDS, 0);
    lp_armed = 1;
}

/* TRLC-LINKS: REQ-FW-123, REQ-FW-056 */
static int lp_done(uint32_t tx) { return REG(tx ? LINK_TX_C : LINK_RX_C) == 0; }

/* After a DSP was reset in the middle of a block the rest of it is still on its way, and no word of the
 * stream need begin where the receiver thinks. Both sides then start over at the head of a block: DSP 2, when a
 * block does not begin with its header, takes nothing for LP_OFF periods; DSP 1, whose transfer has then stood
 * for LP_STUCK periods, clears its port and offers a new block, which waits for DSP 2. */
#define LP_STUCK 4u
#define LP_OFF   8u
static uint32_t lp_stuck; /* periods the transfer has stood (DSP 1) */
static uint32_t lp_off;   /* periods left until the receiver starts again (DSP 2) */

/* The port of a direction off: its buffer is cleared (HWR 5-16). */
/* TRLC-LINKS: REQ-FW-233 */
static void lp_clear(uint32_t lctl)
{
    REG(lctl) = 0;
    lp_armed = 0;
}

/* The hand-off is paced by the audio interrupts on both sides, never by when a main loop
 * gets to it, so the audio does not depend on how many cycles either DSP spends:
 * - DSP 1 stages block n (lp_stage, after engine_block) and its audio interrupt starts the
 *   transfer at the start of period n + 1 (lp_isr_send);
 * - DSP 2 runs its periods half a block after DSP 1's (lp_sync, at start-up) and its audio
 *   interrupt takes the block that came in (lp_isr_take), far from both edges of the
 *   transfer.
 * A block not staged in time (DSP 1 overloaded) or whose previous transfer has not finished
 * (DSP 2 not taking) is dropped and counted (g_eng.link_dropped; DSP 2 sees the sequence gap
 * and counts it as missed). */
static volatile uint32_t lp_tx_ready; /* 1 + the staged buffer, 0 none */
static volatile uint32_t lp_tx_blk;   /* the block staged there */
static volatile uint32_t lp_tx_fly = 1u; /* buffer of the transfer in flight (or last) */
static uint32_t lp_tx_ok;             /* transfers done: after a few, the stream runs */

/* Block n's link outputs into the buffer no transfer is reading. A staged block the
 * interrupt has not sent yet (this block came late) is replaced: while a graph is built
 * both are silence, otherwise it is counted as dropped. */
/* TRLC-LINKS: REQ-FW-123, REQ-FW-056 */
static void lp_stage(uint32_t n)
{
    uint32_t *b;
    irq_off();
    if (lp_tx_ready) {
        lp_tx_ready = 0;
        if (g_eng.building != 1u && lp_tx_ok >= 4u)
            g_eng.link_dropped++;
    }
    irq_on();
    lp_cur = (lp_tx_fly ^ 1u) & 1u; /* never the buffer a transfer may still be reading */
    b = lp_buf[lp_cur];
    /* the link-out buffers are consecutive in g_buf: one copy */
    eng_copy((float *)(b + 1), g_buf[BUF_LINK_OUT], LINK_CH * DSP_BLOCK);
    irq_off();
    lp_tx_blk = n;
    lp_tx_ready = 1u + lp_cur;
    irq_on();
}

/* At the start of period p: one block goes out, numbered p, so DSP 2 sees a gap only when a
 * period sent nothing. Normally block p - 1; while a graph is built and nothing is staged
 * (a long set-up), the last buffer again (silence, fade_tail). */
/* TRLC-LINKS: REQ-FW-123, REQ-FW-056, REQ-FW-233 */
static void lp_isr_send(void)
{
    uint32_t r = lp_tx_ready, *b;
    lp_tx_ready = 0;
    if (lp_armed && !lp_done(1)) {
        lp_missed++; /* DSP 2 has not taken the last block */
        if (lp_tx_ok >= 4u)
            g_eng.link_dropped++;
        if (++lp_stuck == LP_STUCK)
            lp_clear(LINK_TX_LCTL); /* (once: the next block may wait as long as DSP 2 needs) */
        return; /* (period p sends nothing: DSP 2 sees the gap) */
    }
    if (lp_armed)
        lp_stuck = 0;
    if (r == 0) {
        if (g_eng.building != 1u || !lp_armed) {
            if (lp_tx_ok >= 4u)
                g_eng.link_dropped++; /* block p - 1 not staged in time */
            return;
        }
        r = 1u + lp_tx_fly;
    } else if (lp_tx_blk + 1u != audio_n && g_eng.building != 1u && lp_tx_ok >= 4u) {
        g_eng.link_dropped++; /* (an older block: this one comes late) */
    }
    if (lp_armed && lp_tx_ok < 4u)
        lp_tx_ok++;
    b = lp_buf[r - 1u];
    b[0] = LP_MAGIC | (audio_n & 0xFFFFu);
    lp_tx_fly = r - 1u;
    lp_arm(b, 1);
}

/* DSP 2 receives into two buffers in turn. At the start of every audio period the audio
 * interrupt takes the block that has come in (DSP 1 started its transfer about half a block
 * before, at the start of its own period, lp_sync) and re-arms the other buffer; the main
 * loop copies it to the link inputs. A block not complete at that point is missed (counted
 * once the stream runs): DSP 2 repeats the last link inputs once, and fades them out if more are missed.
 */
static volatile uint32_t lp_rx_cur;   /* buffer the receive DMA fills */
static volatile uint32_t lp_rx_ready; /* 1 + the buffer taken at the period start, 0 none */
static uint32_t lp_rx_on;             /* the receiver is armed (DSP 2) */
/* well-formed blocks taken (up to 2): from the second on, the stream runs */
static uint32_t lp_live;
/* blocks in a row that did not come; so many are bridged by the last one */
#define LP_REPEATS 1u
/* and so many without one at all: DSP 1 should have started by now */
#define LP_START 64u
static uint32_t lp_gone;
/* DSP 2: next sequence number expected */
static uint32_t lp_expect;

/* TRLC-LINKS: REQ-FW-123, REQ-FW-056 */
static void lp_rx_start(void)
{
    lp_rx_cur = 0;
    lp_rx_ready = 0;
    lp_arm(lp_buf[0], 0);
    lp_rx_on = 1;
}

/* TRLC-LINKS: REQ-FW-123, REQ-FW-056 */
static void lp_isr_take(void)
{
    if (!lp_rx_on)
        return;
    if (lp_off) {
        if (--lp_off == 0)
            lp_rx_start();
        return;
    }
    if (!lp_sync_isr)
        lp_sync_isr = hw_cycles();
    if (!lp_done(0)) {
        lp_rx_ready = 0;
        return;
    }
    lp_rx_ready = 1u + lp_rx_cur;
    lp_rx_cur ^= 1u;
    lp_arm(lp_buf[lp_rx_cur], 0);
}

/* A straight fade of the link inputs over the block. */
/* TRLC-LINKS: REQ-FW-229 */
static void lp_fade(float from, float to)
{
    uint32_t c, i;
    float step = (to - from) * (1.0f / (float)DSP_BLOCK);
    for (c = 0; c < LINK_CH; c++)
        for (i = 0; i < DSP_BLOCK; i++)
            g_buf[BUF_LINK_IN + c][i] *= from + step * (float)(i + 1u);
}

/* A block did not come. The last one is heard once more, then it fades: repeated for long it would be a
 * buzz, louder than what was played. */
/* TRLC-LINKS: REQ-FW-056, REQ-FW-229 */
static void lp_miss(void)
{
    lp_missed++;
    lp_gone++;
    if (lp_live >= 2u || lp_gone > LP_START)
        g_eng.link_missed++; /* (not while DSP 1 is still to start) */
    if (lp_gone == LP_REPEATS + 1u)
        lp_fade(1.0f, 0.0f);
    else if (lp_gone > LP_REPEATS)
        mem_zero(g_buf[BUF_LINK_IN], LINK_CH * DSP_BLOCK);
}

/* TRLC-LINKS: REQ-FW-123, REQ-FW-056, REQ-FW-229, REQ-FW-233 */
static void lp_take_block(void)
{
    uint32_t r, seq, *b;
    irq_off();
    r = lp_rx_ready;
    lp_rx_ready = 0;
    irq_on();
    if (r == 0) {
        lp_miss();
        return;
    }
    b = lp_buf[(r - 1u) & 1u];
    if ((b[0] & 0xFFFF0000u) != LP_MAGIC) {
        lp_errors++;
        irq_off();
        lp_clear(LINK_RX_LCTL);
        lp_rx_ready = 0;
        lp_off = LP_OFF;
        irq_on();
        lp_miss();
        return;
    }
    seq = b[0] & 0xFFFFu;
    if (lp_live >= 2u && lp_gone == 0u)
        g_eng.link_missed += (seq - lp_expect) & 0xFFFFu; /* (lp_miss counted those of a gap) */
    lp_expect = (seq + 1u) & 0xFFFFu;
    if (lp_live < 2u)
        lp_live++; /* (the first take may follow a block that waited for this start) */
    eng_copy(g_buf[BUF_LINK_IN], (const float *)(b + 1), LINK_CH * DSP_BLOCK);
    if (lp_gone > LP_REPEATS)
        lp_fade(0.0f, 1.0f);
    lp_gone = 0;
}

/* ---------------------------------------------------------------- host link */

/* OHL (open-helixlt-sdk docs/link-protocol.md) over the chained-DMA word mover; our messages
 * ride in OHL messages, one each (docs/dsp-protocol.md §1): host -> DSP type 0x0100, DSP -> host
 * type 0x8100. Flow control is OHL's: messages stay in the endpoint until the engine takes them,
 * a full endpoint stops acknowledging and the host resends. */
extern struct ohl g_ohl;

/* TRLC-LINKS: REQ-FW-010 */
static uint32_t link_rx_waiting(void) { return spi_dma_rx_pending(); }


/* Block-accurate message timing (docs/dsp-protocol.md §7). Every host message has an
 * arrival block A: the audio period whose start first saw the last word of the frame it came
 * in (arrival stamps, hw_spi_dma.h). It takes effect at the start of block A + K_PARAM, or
 * A + K_GRAPH for a graph activation (GRAPH_END), never at the time it happens to be parsed;
 * messages take effect in their order, each no earlier than the one before it. "At the start of
 * block n" is any time after block n - 1 and before block n:
 * host_service dispatches a message whose due block is the next one, and block_messages
 * dispatches, just before block n, those still waiting. Work whose effect is hidden until a
 * later due block is done as soon as the message is first in line: while a graph is being
 * built, its nodes and the messages that only change that graph. An effect that comes after its
 * due block (the build was not done, or audio preempted the dispatcher for too long) is counted:
 * graph_late, msg_late (LOAD words 9, 11); they must stay 0, the audio would then depend on
 * processing speed.
 *
 * K_GRAPH covers the build of the largest graph from GRAPH_BEGIN's arrival: its fade-out
 * (FADE_BLOCKS + fade_tail), the node set-up between audio blocks with the nodes' idle work,
 * and a margin of at least a quarter (docs/dsp-budget.md "Message timing"). */
#ifndef K_PARAM
#define K_PARAM 1u
#endif
#ifndef K_GRAPH
#define K_GRAPH 24u
#endif
/* so many blocks (0.5 s) may a GRAPH_END that is first in line wait for the sounds' set-up. The switch of
 * the largest sounds leaves a quarter of K_GRAPH to spare (dsp/tools/switch_check.py), and each sound of the
 * library alone needs 12 blocks at most (ADR-FW-SET-UP-LIMIT); without a limit a faulty one would hold every
 * message behind this one for good */
#define PREP_BLOCKS 750u
/* audio start: this many host-link words after the end of the HELLO frame (0.8 ms at
 * 20.4 MHz; the dispatch of HELLO comes well before) */
#define START_WORDS 512u

/* the oldest message for the sounds, once it is first in line */
static const message *pend;
static uint32_t pend_tried, pend_taken;
/* block at which the last gate took effect (graph activation, a graph cleared): messages
 * behind a gate are due no earlier */
static uint32_t gate_blk = FIRST_BLOCK;
/* nodes of the graph that is being built may have set-up work left (graph_prep_step) */
static uint32_t prep_left, prep_done = FIRST_BLOCK;

/* TRLC-LINKS: REQ-FW-055 */
static uint32_t msg_op(void) { return pend->w[0] >> 24; }

/* Messages whose effect is hidden until a later due block: they may be dispatched as soon as
 * they are first in line. */
/* TRLC-LINKS: REQ-FW-055 */
static int early_ok(uint32_t op)
{
    if (g_eng.building == 1u)
        return op == OP_NODE_ADD || op == OP_PARAM_SET || op == OP_PARAM_SET_MANY ||
               op == OP_BYPASS || op == OP_PATTERN_SET || op == OP_CHAIN_SET || op == OP_SEQ_NOTES ||
               op == OP_MIDI_ROUTE || op == OP_NODE_RESET;
    return 0;
}

/* Words of the messages that take effect at the start of one block (one message may be longer):
 * eight changes of a parameter. A crowd of them, as after a change of graph, is spread over the
 * blocks that follow, the same way however long the DSP takes, and does not hold the audio. */
#define BLOCK_MSG_WORDS 40u
static uint32_t given_blk, given;

/* A gate of long ago stays in the past: after 2^31 blocks (16 days) without a new graph it would count as one
 * that is still to come, and hold every message up. */
/* TRLC-LINKS: REQ-FW-055, REQ-FW-421 */
static void gate_ages(void)
{
    const uint32_t old = 1u << 30;
    if ((int32_t)(g_eng.blk - gate_blk) > (int32_t)old)
        gate_blk = g_eng.blk - old;
}

/* Whether the message in pend may be dispatched for block g_eng.blk; what is over the
 * allowance of the block is due, with all behind it, at the next. */
/* TRLC-LINKS: REQ-FW-055, REQ-FW-218 */
static int due_now(void)
{
    if ((int32_t)(g_eng.blk - pend->due) < 0)
        return 0;
    if (given_blk != g_eng.blk) {
        given_blk = g_eng.blk;
        given = 0;
    }
    if (given == 0u || given + pend->n <= BLOCK_MSG_WORDS)
        return 1;
    gate_blk = g_eng.blk + 1u;
    return 0;
}

/* Moves a message from the link into the queue (msgq.h, in DDR2), stamped with its due block;
 * 0 when there is none, or no room. The link's own inbound buffer (2048 words) then never fills
 * while messages wait, and flow control, which would make arrival depend on the DSP's timing,
 * does not slow the host. A full queue leaves messages in the link (counted in msg_late: their
 * stamps are late). */
/* TRLC-LINKS: REQ-FW-055 */
static int mq_fill(void)
{
    static message m;
    static uint32_t full;
    uint32_t a;
    if (!msgq_room()) {
        g_eng.msg_late += !full;
        full = 1u;
        return 0;
    }
    full = 0;
    /* (over-long messages are dropped there, LOAD word 5 counts them) */
    if (!link_recv(&g_ohl, m.w, &m.n))
        return 0;
    /* the message's last word is inbound word in_total - in_len - 1 */
    spi_dma_stamp(spi_dma_in_total() - g_ohl.in_len - 1u, &m.at, &a);
    m.due = a + (m.w[0] >> 24 == OP_GRAPH_END ? K_GRAPH : K_PARAM);
    msgq_put(&m);
    return 1;
}

/* The next message for the sounds into pend; 0 when there is none. */
/* TRLC-LINKS: REQ-FW-055 */
static int next_msg(void)
{
    if (pend)
        return 1;
    pend = msgq_first(LANE_PLAY);
    pend_tried = 0;
    pend_taken = g_eng.blk; /* (everything before it was done: for GRAPH_END, the build) */
    return pend != 0;
}

#if defined(PAD_MSG_CYCLES) || defined(PAD_CYCLES)
/* TRLC-LINKS: REQ-FW-055 */
static void pad_spin(uint32_t c)
{
    uint32_t t0 = hw_cycles();
    while (hw_cycles() - t0 < c)
        ;
}
#endif

/* DSP 2's periods start about half a block after DSP 1's (17 frames in the simulator, from
 * the end of the transfer). DSP 1 starts every link transfer from
 * its audio interrupt, so the end of a transfer is a fixed time after the start of one of
 * DSP 1's periods. DSP 2 arms its receiver, waits for the end of the second block that comes
 * in (the first may have waited for the receiver), and enables its converter port
 * LP_SYNC_CYCLES later, between two converter frame edges (the port starts on a frame). What
 * varies is DSP 1's interrupt entry and this polling loop, tens of cycles, against 3125
 * cycles to the nearest edge (9375 cycles a frame). Without DSP 1 (no block within
 * LP_SYNC_WAIT) DSP 2 starts unaligned and counts a miss. */
#define FRAME_CYCLES   ((uint32_t)(BOARD_CCLK_HZ / DSP_FS))
/* Measured in the simulator: enable times from 15.5 to 16.17 frames after the end of the
 * transfer all start the port on the same frame (DSP 2's periods then start 17.07 frames
 * after it); the frame edges lie outside that window, so the middle of it is used (3125
 * cycles from either edge). */
#ifndef LP_SYNC_CYCLES
#define LP_SYNC_CYCLES (FRAME_CYCLES * 31u / 2u + FRAME_CYCLES / 3u)
#endif
#define LP_SYNC_WAIT   (BOARD_CCLK_HZ / 100u) /* 10 ms */
uint32_t lp_sync_at, lp_sync_isr; /* (cycle stamps, read by the simulator checks) */

/* TRLC-LINKS: REQ-FW-123 */
static void lp_sync(void)
{
    uint32_t t0 = hw_cycles(), t = t0, k = 0;
    lp_rx_start();
    while (k < 2u) {
        if (lp_done(0)) {
            t = hw_cycles();
            k++;
            lp_rx_cur ^= 1u;
            lp_arm(lp_buf[lp_rx_cur], 0);
        } else if (hw_cycles() - t0 > LP_SYNC_WAIT) {
            g_eng.link_missed++; /* no DSP 1: start unaligned */
            return;
        }
    }
    while (hw_cycles() - t < LP_SYNC_CYCLES)
        ;
    lp_sync_at = t;
}

/* Start the converters for this DSP's role on a host-link word count, not when HELLO
 * happened to be parsed (DSP 1), or aligned to DSP 1's link blocks (DSP 2, lp_sync). */
/* TRLC-LINKS: REQ-FW-123, REQ-FW-342, REQ-FW-343 */
static void audio_go(uint32_t hello_at)
{
    uint32_t target = hello_at + START_WORDS;
    if ((int32_t)(spi_dma_produced() - target) >= 0)
        g_eng.msg_late++;
    while ((int32_t)(spi_dma_produced() - target) < 0)
        ;
    g_eng.link_gap_max = 0; /* (before HELLO the host may not have clocked the link at all) */
    if (g_eng.dsp == 1) {
        lp_tx_fly = 1u;
        role = 1;
        audio_start(0);
        if (g_eng.pins & PINS_USB)
            usb_start();
    } else {
        lp_sync();
        role = 2;
        audio_start(1);
    }
}

/* Dispatch the message in pend; 0 if it must wait (graph fade). */
/* TRLC-LINKS: REQ-FW-055, REQ-FW-053 */
static int dispatch(void)
{
    uint32_t op = msg_op(), was = g_eng.building, at = pend->at, late;
    int early = early_ok(op);
    uint32_t due = (int32_t)(gate_blk - pend->due) > 0 ? gate_blk : pend->due;
    late = role != 0 && (int32_t)(g_eng.blk - due) > 0;
#ifdef PAD_MSG_CYCLES
    pad_spin(PAD_MSG_CYCLES);
#endif
    if (!proto_rx(pend->w, pend->n)) {
        if (!pend_tried && late)
            g_eng.msg_late++; /* the fade-out started after its due block */
        pend_tried = 1;
        return 0; /* engine busy (graph fade): retry next time */
    }
    if (op == OP_GRAPH_END && was && !g_eng.building) { /* (not when it was refused) */
        uint32_t live[3];
        if (late)
            g_eng.graph_late++;
        live[0] = g_eng.blk;
        live[1] = late;
        /* blocks to spare: the build's (and its set-up's) margin against K; negative: late */
        live[2] = pend->due - ((int32_t)(prep_done - pend_taken) > 0 ? prep_done : pend_taken);
        engine_report(MSG_GRAPH_LIVE, live, 3);
        gate_blk = g_eng.blk;
    } else {
        if (late && !pend_tried && !(was == 1u && early_ok(op)))
            g_eng.msg_late++;
        if (op == OP_GRAPH_BEGIN && g_eng.building == 1u && was != 1u)
            gate_blk = g_eng.blk; /* cleared (after the fade-out) */
    }
    if (!early)
        given += pend->n;
    pend = 0;
    msgq_done(LANE_PLAY);
    if (g_eng.building == 1u) {
        graph_prep_dirty(); /* (the message may have given a node set-up work) */
        prep_left = 1;
    }
    if (g_eng.dsp != 0 && role == 0)
        audio_go(at);
    return 1;
}

/* A graph goes live only once its nodes' set-up (idle work) is done: graph_prep_step runs
 * it between audio blocks while the graph is built. When its time is over the graph goes on without
 * the sounds that are not ready. */
/* TRLC-LINKS: REQ-FW-054, REQ-FW-239, REQ-FW-423 */
static int end_waits(void)
{
    if (msg_op() != OP_GRAPH_END || g_eng.building != 1u || !prep_left)
        return 0;
    if (g_eng.blk - pend_taken <= PREP_BLOCKS)
        return 1;
    graph_prep_stop();
    prep_left = 0;
    prep_done = g_eng.blk;
    return 0;
}

/* Whether the first message for the sounds may be dispatched now. */
/* TRLC-LINKS: REQ-FW-055, REQ-FW-219 */
static int may_go(void)
{
    if (role != 0 && !early_ok(msg_op()) && !due_now())
        return 0; /* due at a later block (before the audio runs: at once) */
    if (msgq_waits(LANE_PLAY)) {
        gate_blk = g_eng.blk + 1u; /* the resources it may need first */
        return 0;
    }
    return !end_waits(); /* the set-up of the graph's nodes first */
}

/* The next resource message, between blocks only: a piece of a module takes too long for a
 * block. 0 when there is none, or it has to wait. */
/* TRLC-LINKS: REQ-FW-209, REQ-FW-219 */
static int resource_step(void)
{
    const message *m = msgq_first(LANE_RESOURCE);
    if (!m || msgq_waits(LANE_RESOURCE) || !proto_rx(m->w, m->n))
        return 0;
    msgq_done(LANE_RESOURCE);
    return 1;
}

/* Between audio blocks: poll the link, dispatch what is due by the next block (and what may
 * go early), queue reports. Bounded per pass: it returns, between two
 * frames, messages or steps, as soon as an audio block is due or after ~100K
 * cycles, so a due block waits at most for one frame, message or step (LOAD word 16). */
#define REPORT_WORDS 256u
#define REPORT_WAIT 30u /* blocks: 20 ms */
static uint32_t looked; /* when the work between blocks last looked for a due block */

/* Whether a block is due. The longest time between two looks is what a due block waits at most: LOAD
 * word 16. Not counted while nothing sounds, before the first graph and while one is built: the set-up
 * then takes long and holds nothing up. */
/* TRLC-LINKS: REQ-FW-217 */
static uint32_t block_due(void)
{
    uint32_t t = hw_cycles();
    if (g_eng.n_nodes != 0u && g_eng.building != 1u)
        g_eng.step_max = dm_umax(g_eng.step_max, t - looked);
    looked = t;
    return audio_pending;
}

/* Outbound: whole reports while the endpoint has room (else they wait in proto), at most REPORT_WORDS
 * a pass and none once a block is due: a backlog (the endpoint was full) is copied twice, word by word,
 * and would otherwise hold a due block. */
/* TRLC-LINKS: REQ-FW-010, REQ-FW-360 */
static void reports_out(void)
{
    static uint32_t out[REPORT_MAX];
    uint32_t n, words;
    for (words = 0; words < REPORT_WORDS && !block_due();) {
        n = proto_peek_len();
        if (n == 0 || n > REPORT_MAX || g_ohl.out_len + n + 1u > OHL_OUT_WORDS)
            break;
        n = proto_take(out, REPORT_MAX);
        if (n == 0)
            break;
        (void)ohl_send(&g_ohl, MSG_TYPE_OUT, out, n);
        words += n;
    }
}

/* Whether a report has waited so long that it goes before the host's work: on a full DSP the frames that
 * wait, the messages, the check of a module and the set-up of nodes take all the time there is, and the
 * reports, the notes of a sound among them, would wait for as long as that lasts. */
/* TRLC-LINKS: REQ-FW-010, REQ-FW-360 */
static int reports_are_late(void)
{
    static uint32_t none; /* the last block in which no report waited */
    if (proto_peek_len() == 0u)
        none = g_eng.blk;
    return g_eng.blk - none >= REPORT_WAIT;
}

/* TRLC-LINKS: REQ-FW-055, REQ-FW-010, REQ-FW-360 */
static void host_service(void)
{
    uint32_t t0 = hw_cycles();
    int more = spi_dma_poll(&g_ohl);
    if (reports_are_late())
        reports_out();
    while (more && !block_due())
        more = spi_dma_poll(&g_ohl);
    /* nothing waits in the link's own buffer */
    while (!block_due() && mq_fill())
        ;
    /* (dispatch fails while the engine is busy with a graph's fade: again next time) */
    while (!block_due() && hw_cycles() - t0 <= 100000u &&
           ((next_msg() && may_go() && dispatch()) || resource_step()))
        ;
    reports_out();
    /* the check of a module that arrives */
    while (!block_due() && hw_cycles() - t0 <= 100000u && proto_check_step())
        ;
    /* set-up of nodes that do not run yet (one idle hook per step) */
    while (prep_left && !block_due() && hw_cycles() - t0 <= 100000u) {
        prep_left = graph_prep_step();
        if (!prep_left)
            prep_done = g_eng.blk;
    }
}

/* Just before block g_eng.blk: the messages due by it that host_service did not get to
 * (it yields to audio). The set-up of a node is left to host_service, it does not hold the
 * block. What waits behind it is then late and counted (msg_late, graph_late). */
/* TRLC-LINKS: REQ-FW-055 */
static void block_messages(void)
{
    do {
        /* only as far as the next message for the sounds: what follows can wait for the pass */
        while (!next_msg() && mq_fill())
            ;
    } while (pend && msg_op() != OP_NODE_ADD && due_now() && may_go() && dispatch());
}

/* Size of the DDR2 part in 32-bit words, by address aliasing: a part of 2^m words ignores the
 * address bits above m, so a word written at offset 2^k (k >= m) lands on offset 0. Writes a
 * signature at offset 0 and at 2^16 .. 2^24 in that order, reads them back, then restores
 * every word (in reverse, so aliased cells end with their own old value). Runs before any
 * DDR2 code or data is used and with interrupts off; it is itself internal code. */
#define DDR2_BASE 0x00200000u
#define PROBE_K0  16u
#define PROBE_K1  24u
/* TRLC-LINKS: REQ-FW-057 */
static uint32_t ddr2_probe(void)
{
    volatile uint32_t *d = (volatile uint32_t *)DDR2_BASE;
    uint32_t keep[PROBE_K1 - PROBE_K0 + 2], k, words = 0;
    keep[0] = d[0];
    for (k = PROBE_K0; k <= PROBE_K1; k++)
        keep[k - PROBE_K0 + 1] = d[1u << k];
    d[0] = 0x5A5A0000u;
    for (k = PROBE_K0; k <= PROBE_K1; k++)
        d[1u << k] = 0x5A5A0000u | k;
    if (d[0] == 0x5A5A0000u) {
        words = 2u << PROBE_K1; /* no alias up to 2^24: at least 2^25 words (128 MiB) */
    } else {
        for (k = PROBE_K0; k <= PROBE_K1; k++)
            if (d[1u << k] != (0x5A5A0000u | k)) {
                words = 1u << k;
                break;
            }
        if (words == 0)
            words = 1u << PROBE_K1;
    }
    for (k = PROBE_K1 + 1u; k-- > PROBE_K0;)
        d[1u << k] = keep[k - PROBE_K0 + 1];
    d[0] = keep[0];
    return words;
}

/* Known-answer check of the link CRC (a mis-compiled CRC table once made every frame
 * invalid): CRC-32 of the 256 words i * 0x01010101 (every byte value, zlib/IEEE) is
 * 0xE166BB93. A failure is reported in HELLO word 5, bit 0 (the link may still work if
 * the host's table is wrong the same way). */
/* TRLC-LINKS: REQ-FW-057 */
static void link_selftest(void)
{
    static uint32_t w[256];
    uint32_t i;
    for (i = 0; i < 256u; i++)
        w[i] = i * 0x01010101u;
    if (ohl_crc32_words(w, 256u) != 0xE166BB93u)
        g_eng.selftest |= SELFTEST_CRC;
}

#define BLOCK_CYCLES ((uint32_t)((uint64_t)BOARD_CCLK_HZ * DSP_BLOCK / DSP_FS)) /* a period */
/* How far a turn that is due may reach into the next period. Without it a turn was left out whenever a step
 * of the host's work had held up its block, and a sound then waited longer than the 16 blocks it can count
 * on. The longest block and the longest step before it end within BLOCK_CYCLES - BLK_IDLE_CYCLES + IDLE_LATE,
 * and the turn holds the next block up for less time than such a step does (ADR-FW-BUDGET-WAIT). */
#define IDLE_LATE 12000u
static uint32_t reached; /* a turn has reached into the period that runs */

/* A turn of the nodes' slow set-up, if a call can be over `late` cycles after the start of the next period,
 * which is a block after `t_isr`: the nodes that have nothing to do and the first one that has. 1 if others
 * may follow. LOAD word 14 reports the longest turn, word 17 the longest wait of the next block for one. */
/* TRLC-LINKS: REQ-FW-227 */
static int idle_turn(uint32_t t_isr, uint32_t late)
{
    uint32_t t0 = hw_cycles(), state = 1u;
    const uint32_t latest = BLOCK_CYCLES - BLK_IDLE_CYCLES + late;
    while (state == 1u && hw_cycles() - t_isr <= latest)
        state = graph_idle();
    looked = hw_cycles();
    g_eng.idle_max = dm_umax(g_eng.idle_max, looked - t0);
    reached = t0 - t_isr <= latest && looked - t_isr > BLOCK_CYCLES;
    if (reached)
        g_eng.reach_max = dm_umax(g_eng.reach_max, looked - t_isr - BLOCK_CYCLES);
    return state == 2u;
}

/* More than the longest step of the host's work between two turns, a frame and its answers (7 000 measured). */
#define HOST_STEP 10000u

/* Whether a turn still fits that would not after a step of the host's work: it goes first, and the frame waits in
 * its buffer for that one call. */
/* TRLC-LINKS: REQ-FW-227 */
static int turn_first(uint32_t t_isr)
{
    uint32_t left = BLOCK_CYCLES - BLK_IDLE_CYCLES - (hw_cycles() - t_isr);
    return left <= HOST_STEP && !block_due();
}

/* ---------------------------------------------------------------- main */

/* The mark of a program of this project, "open-helixlt:", four characters to a word, the first in
 * the low byte. The update tool looks for it in an image (dsp/tools/own_mark.py). main reads it, so
 * that it stays in the image. */
static const volatile uint32_t own_mark[4] = {0x6E65706Fu, 0x6C65682Du, 0x746C7869u, 0x3Au};

/* TRLC-LINKS: REQ-FW-344, REQ-FW-124, REQ-FW-123, REQ-FW-055, REQ-FW-429 */
int main(void)
{
    uint32_t t0, busy, b, n, ddr2, loop_words, t_link, t_isr = 0, began = 0;

    (void)own_mark[0];
    known_state();
    pll_init();
    ready_init();
    pins_to_inputs();
    ddr2 = ddr2_probe();
    engine_init();
    mem_set_ext((uint32_t *)EXT_ARENA_BASE, EXT_ARENA_WORDS);
    mem_set_res((uint32_t *)RES_ARENA_BASE, RES_ARENA_WORDS);
    /* the loop arena ends with the part (board_dsp.h assumes 32 MiB, spec 03 gives no size) */
    loop_words = LOOP_ARENA_WORDS;
    if (DDR2_BASE + ddr2 < LOOP_ARENA_BASE + loop_words) {
        g_eng.selftest |= SELFTEST_DDR2_SMALL;
        loop_words = DDR2_BASE + ddr2 > LOOP_ARENA_BASE ? DDR2_BASE + ddr2 - LOOP_ARENA_BASE : 0u;
        if (loop_words == 0)
            g_eng.selftest |= SELFTEST_NO_LOOPER;
    }
    if (ddr2 < DDR2_NEEDED_WORDS)
        g_eng.selftest |= SELFTEST_DDR2_TOO_SMALL;
    g_eng.ddr2_mib = ddr2 >> 18;
    mem_set_loop((uint32_t *)LOOP_ARENA_BASE, loop_words);
    /* two silent blocks after a fade-out before the graph is cleared: every converter and
     * link buffer then holds silence for the build (engine.h fade_tail) */
    g_eng.fade_tail = 2u;
    g_eng.blk = g_eng.blocks = FIRST_BLOCK;
    link_selftest();
    msgq_init((uint32_t *)MSGQ_ARENA_BASE, MSGQ_ARENA_WORDS);
    ohl_init(&g_ohl);
    spi_dma_start(&g_ohl);
    __builtin_sysreg_bit_set(SYSREG_IMASK, LINK_IMASK);
    irq_on();
    ready_assert();

    t_link = hw_cycles();
    for (;;) {
        b = hw_cycles();
        if (b - t_link > g_eng.link_gap_max)
            g_eng.link_gap_max = b - t_link;
        t_link = b;
        looked = b;
        if (reached)
            reached = 0; /* the block is due: no step of the host's work on top */
        else if (turn_first(t_isr) && idle_turn(t_isr, 0u))
            continue;
        else
            host_service();
        if (!block_due()) {
            if (idle_turn(t_isr, 0u))
                continue;
            /* Wait for the next audio period or host-link buffer by polling two flags in
             * memory, not with IDLE: the host link interrupts once a frame buffer
             * (~0.4 ms), so an audio interrupt that came between the test and an IDLE would
             * hold the due block until the next one (seen: a block 108K cycles late, at a
             * cycle-dependent point). A frame is read as soon as it has come whole, for the host
             * waits for its acknowledgement; its arrival stamp comes from the DMA count. */
            if (!pend && !msgq_first(LANE_RESOURCE) && !prep_left && !link_rx_waiting()) {
                uint32_t seen = spi_dma_rx_done;
                while (!block_due() && spi_dma_rx_done == seen && !link_rx_waiting())
                    ;
            }
            continue;
        }
        t0 = hw_cycles();
        irq_off();
        audio_pending = 0;
        b = audio_done_buf;
        n = audio_n;
        t_isr = audio_t;
        irq_on();
        if ((int32_t)(n - g_eng.blk) > 0 && began) {
            /* periods the main loop was too busy to process (a long set-up while a graph
             * is built, which then sends silence): their messages and per-block state
             * still go block by block, so what follows does not depend on it */
            lp_expect += n - g_eng.blk; /* (DSP 2: the link blocks of those periods) */
            while (g_eng.blk != n) {
                block_messages();
                if (g_eng.building == 1u)
                    g_eng.skipped_build++;
                else
                    g_eng.skipped++;
                engine_skip_block();
                g_eng.blk++;
            }
        }
        g_eng.blk = n;
        if (role != 0)
            engine_host(g_ohl.last_count);
        block_messages();
#ifdef PAD_CYCLES
        pad_spin(PAD_CYCLES);
#endif
        if (role != 0 && !tdm_watch())
            tdm_silence(b);
        if (role == 1) {
            tdm_to_bufs(b);
            if (usb_on)
                usb_in();
            engine_block();
            lp_stage(n);
            if (usb_on)
                usb_out();
        } else if (role == 2) {
            lp_take_block();
            engine_block();
            if (port_rest == 0u && !port_moved)
                bufs_to_tdm(b);
        }
        busy = hw_cycles() - t0;
        g_eng.span_max = dm_umax(g_eng.span_max, hw_cycles() - t_isr);
        if (audio_n != n) {
            late_n = n;
            late_busy = busy;
            late_start = t0 - t_isr;
            /* the next period started before this block's outputs were out: they went late
             * (part of the old buffer was sent) */
            if (g_eng.building == 1u)
                g_eng.skipped_build++;
            else
                g_eng.skipped++;
        }
        /* On a full DSP the time that is left is enough for a turn or for the host's messages. So a turn
         * comes first after every other block, and else when the messages are done: neither can keep
         * the other waiting. */
        if (n & 1u)
            (void)idle_turn(t_isr, IDLE_LATE);
        g_eng.blk = n + 1u;
        began = 1u;
        gate_ages();
        engine_load(busy, BLOCK_CYCLES);
    }
    return 0;
}
