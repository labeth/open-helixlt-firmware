/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Chained-DMA host link (see hw_spi_dma.h). Derived from an earlier
 * link_dma.c of open-helixlt-sdk; see docs/third-party.md.
 *
 * Pins (spec 03 §1): MOSI DPI P01, MISO DPI P02, SCK DPI P03, SPIDS DPI P04, routed to the SPI
 * port by the boot. SPIB is routed to the same inputs through SRU2 (HWR Appendix A, DPI signal
 * routing): SRU2_INPUT0 SPIB_MOSI_I (24-20) = DPI_PB01_O (0x2), SRU2_INPUT1 SPIB_CLK_I (9-5)
 * = DPI_PB03_O (0x4), SPIB_DS_I (4-0) = DPI_PB04_O (0x5); the MISO pin buffer takes SPIB's
 * output: SRU2_PIN0 DPI_PB02_I (11-6) = SPIB_MISO_O (0x1C), SRU2_PBEN0 DPI_PBEN02_I (11-6)
 * = SPIBMISO_PBEN_O (0x11). SPI receives, SPIB transmits (HWR §16 "Full Duplex Operation":
 * one DMA channel per port and direction).
 *
 * DMA (HWR §16, TCB {CP, IC, IM, II} at increasing addresses; the chain pointer holds the
 * address of the TCB's LAST word, II, as for the SPORT chains, and bit 19 PCI):
 * SPI receives into a ring of SPI_DMA_RX_FRAMES frame buffers through a circular chain with
 * PCI set, so every completed buffer raises the SPI interrupt, which only counts it
 * (hw_spi_dma_isr.s); SPIB sends SPI_DMA_TX_FRAMES frames through a circular chain. Progress
 * is read from IISPI / IISPIB. Frames are found in the received word stream by the marker
 * and the CRC of OHL, whatever word the DMA started on.
 */
#include "board_dsp.h"
#include "hw_spi_dma.h"
#include "adsp2146x_dma.h"
#include "dmath.h"

#define REG(a) (*(volatile unsigned int *)(a))
#define N OHL_FRAME_WORDS
#define R (SPI_DMA_RX_FRAMES * N)
#define PCI (1u << 19)
/* Index registers do not keep a buffer's upper address bits (HWR 3-4: a buffer in block 2,
 * 0xC0000.., reads back as 0x40000..): every compare of IISPI / IISPIB with a buffer goes
 * through the SDK's dma_index_of (adsp2146x_dma.h). */

volatile struct spi_dma_stats spi_dma_stats;
volatile uint32_t spi_dma_rx_done;

static volatile uint32_t rx_ring[R];
static volatile uint32_t tx_frames[SPI_DMA_TX_FRAMES][N];
static volatile uint32_t rx_tcb[SPI_DMA_RX_FRAMES][4];
static volatile uint32_t tx_tcb[SPI_DMA_TX_FRAMES][4];

static uint32_t frame[N];   /* frame taken from the ring, words in DSP order */
static uint32_t rd;         /* ring position of the next frame start (candidate) */
static uint32_t consumed;   /* words consumed in total (mod 2^32) */
static uint32_t tx_next;    /* next transmit frame to refill */
static uint32_t rx_first;   /* ring buffer the receive chain started with */

/* Arrival stamps (hw_spi_dma.h): DMA word counts at the last SNAPS period starts, and the
 * stamps of accepted frames whose words are still in the link layer's inbound buffer. A frame
 * is polled at most a few periods after it arrived (the main loop polls at least once a
 * period), well inside SNAPS. */
#define SNAPS 32u
#define STAMPS 64u
static volatile uint32_t snap_words[SNAPS];
static volatile uint32_t snap_n = FIRST_BLOCK, snap_any;
static uint32_t st_in[STAMPS], st_word[STAMPS], st_blk[STAMPS];
static uint32_t st_head, st_len, in_total;

#define SPICTL_LINK (SPICTL_SPIEN | SPICTL_CLKPL | SPICTL_CPHASE | SPICTL_MSBF | \
                     ADSP_FIELD_VAL(SPICTL_WL, SPICTL_WL_SHIFT, 2) | \
                     ADSP_FIELD_VAL(SPICTL_TIMOD, SPICTL_TIMOD_SHIFT, 2))

/* TRLC-LINKS: REQ-FW-124 */
static void set_field(unsigned int reg, unsigned int shift, unsigned int width, unsigned int v)
{
    unsigned int m = ((1u << width) - 1u) << shift;
    REG(reg) = (REG(reg) & ~m) | ((v << shift) & m);
}

/* Word order on the wire (spec 03 §2.1: 16-bit host frames): the host sends bits 15..0 first, so a 32-bit
 * MSB-first word arrives with its halves exchanged. */
/* The host sends each word as two 16-bit halves, low half first. The SPI port may have
 * been enabled between the two halves of a host word (it is enabled while the host is
 * already clocking, with the select held over the frame); then every received word holds
 * the second half of one host word and the first half of the next, and a host word is
 * rebuilt from two received words. half selects that case, found from where the marker
 * is. */
static uint32_t half;

/* TRLC-LINKS: REQ-FW-010 */
static uint32_t word_at(uint32_t p, uint32_t h)
{
    uint32_t a = rx_ring[p], b;
    if (!h)
        return (a << 16) | (a >> 16);
    b = rx_ring[(p + 1u) & (R - 1u)];
    return (b & 0xFFFF0000u) | (a & 0xFFFFu);
}

/* TRLC-LINKS: REQ-FW-010 */
void spi_dma_start(struct ohl *o)
{
    uint32_t i;
    set_field(SRU2_INPUT0, 20, 5, 0x2);
    set_field(SRU2_INPUT1, 5, 5, 0x4);
    set_field(SRU2_INPUT1, 0, 5, 0x5);
    set_field(SRU2_PIN0, 6, 6, 0x1C);
    set_field(SRU2_PBEN0, 6, 6, 0x11);

    for (i = 0; i < SPI_DMA_TX_FRAMES; i++)
        ohl_next_frame(o, (uint32_t *)tx_frames[i]);
    for (i = 0; i < SPI_DMA_RX_FRAMES; i++) {
        rx_tcb[i][0] = ((uint32_t)&rx_tcb[(i + 1u) & (SPI_DMA_RX_FRAMES - 1u)][3] & 0x7FFFFu) | PCI;
        rx_tcb[i][1] = N;
        rx_tcb[i][2] = 1;
        rx_tcb[i][3] = (uint32_t)&rx_ring[i * N];
    }
    for (i = 0; i < SPI_DMA_TX_FRAMES; i++) {
        tx_tcb[i][0] = (uint32_t)&tx_tcb[(i + 1u) & (SPI_DMA_TX_FRAMES - 1u)][3] & 0x7FFFFu;
        tx_tcb[i][1] = N;
        tx_tcb[i][2] = 1;
        tx_tcb[i][3] = (uint32_t)&tx_frames[i][0];
    }
    spi_dma_rx_done = FIRST_BLOCK;
    in_total = consumed = FIRST_BLOCK * N;
    /* Receive: SPI slave, DMA, chained, interrupt per buffer (the boot left SPIDMAC on). */
    /* The chain starts when CP is written with the DMA enabled, or at once on enabling if
     * CP is nonzero: clear CP (and the count) while disabled so a stale pointer left by the
     * boot cannot start a chain through garbage TCBs. */
    REG(SPIDMAC) = 0;
    REG(CPSPI) = 0;
    REG(CSPI) = 0;
    REG(SPICTL) = 0;
    REG(SPICTL) = SPICTL_LINK;
    /* SPI chains take their first block from the registers, not from a TCB (HWR 3-35,
     * 16-26 "DMA Chaining"): buffer 0 goes into IISPI/IMSPI/CSPI and CP points to TCB 1.
     * Left as the boot left them, IISPI points into program memory. rx_first records the
     * buffer the chain started with (0 when the hardware behaves as documented). */
    REG(IISPI) = (uint32_t)&rx_ring[0];
    REG(IMSPI) = 1;
    REG(CSPI) = N;
    REG(SPIDMAC) = SPIDMAC_SPIDEN | SPIDMAC_SPIRCV | SPIDMAC_SPICHEN | SPIDMAC_INTEN;
    REG(CPSPI) = ((uint32_t)&rx_tcb[1][3] & 0x7FFFFu) | PCI;
    /* Transmit: SPIB slave, DMA, chained. */
    REG(SPIDMACB) = 0;
    REG(CPSPIB) = 0;
    REG(CSPIB) = 0;
    REG(SPICTLB) = 0;
    REG(SPICTLB) = SPICTL_LINK;
    REG(IISPIB) = (uint32_t)&tx_frames[0][0];
    REG(IMSPIB) = 1;
    REG(CSPIB) = N;
    REG(SPIDMACB) = SPIDMAC_SPIDEN | SPIDMAC_SPICHEN;
    REG(CPSPIB) = (uint32_t)&tx_tcb[1][3] & 0x7FFFFu;
    /* which receive buffer the chain started with (the TCB load takes ~26 cycles) */
    for (i = 0; i < 64u; i++)
        (void)REG(SPISTAT);
    rx_first = (dma_index_of(REG(IISPI), &rx_ring[0]) >> 8) & (SPI_DMA_RX_FRAMES - 1u);
    rd = rx_first * N;
    tx_next = (dma_index_of(REG(IISPIB), &tx_frames[0][0]) >> 8) & (SPI_DMA_TX_FRAMES - 1u);
}

/* Words the receive DMA has written in total (mod 2^32), from the buffer count and IISPI.
 * The count and the address are read until consistent (the interrupt may come between). */
/* TRLC-LINKS: REQ-FW-010 */
static uint32_t produced(void)
{
    uint32_t c, a, off;
    do {
        c = spi_dma_rx_done;
        a = REG(IISPI);
        KEEP_READ_ORDER();
    } while (c != spi_dma_rx_done);
    /* words past the start of buffer c % FRAMES; up to 2N when the next buffer has started
     * before its predecessor's interrupt was counted (interrupts masked) */
    off = dma_index_of(a, &rx_ring[0]);
    if (off > R)
        return c * N; /* before the first TCB load (IISPI not yet in the ring) */
    off = (off + R - ((c + rx_first) & (SPI_DMA_RX_FRAMES - 1u)) * N) & (R - 1u);
    if (off > 2u * N)
        off = 0;
    return c * N + off;
}

/* TRLC-LINKS: REQ-FW-010 */
uint32_t spi_dma_produced(void) { return produced(); }

/* TRLC-LINKS: REQ-FW-010 */
uint32_t spi_dma_in_total(void) { return in_total; }

/* TRLC-LINKS: REQ-FW-055 */
void spi_dma_snap(uint32_t n)
{
    snap_words[n & (SNAPS - 1u)] = produced();
    snap_n = n;
    snap_any = 1;
}

/* The first period whose snapshot covers stream word w - 1 (the frame's last word), or the
 * next one if none does yet. Before audio runs there are no periods: the
 * count as it begins. */
/* TRLC-LINKS: REQ-FW-055 */
static uint32_t arrival(uint32_t w)
{
    uint32_t n, k;
    if (!snap_any)
        return snap_n;
    /* (the audio interrupt may write a snapshot meanwhile: read the newest index first) */
    n = snap_n;
    if ((int32_t)(snap_words[n & (SNAPS - 1u)] - w) < 0)
        return n + 1u;
    for (k = 1; k < SNAPS - 1u; k++)
        if ((int32_t)(snap_words[(n - k) & (SNAPS - 1u)] - w) < 0)
            return n - k + 1u;
    return n - k + 1u; /* older than the snapshots kept: as early as known */
}

/* TRLC-LINKS: REQ-FW-055 */
void spi_dma_stamp(uint32_t p, uint32_t *word_end, uint32_t *blk)
{
    /* release the stamps of frames wholly before inbound word p */
    while (st_len > 1u && (int32_t)(st_in[st_head] - p) <= 0) {
        st_head = (st_head + 1u) & (STAMPS - 1u);
        st_len--;
    }
    if (st_len == 0u) {
        *word_end = 0;
        *blk = 0;
        return;
    }
    *word_end = st_word[st_head];
    *blk = st_blk[st_head];
}

/* TRLC-LINKS: REQ-FW-010 */
uint32_t spi_dma_rx_pending(void)
{
    return produced() - consumed >= N;
}

/* Goes n words on in the ring. */
/* TRLC-LINKS: REQ-FW-010 */
static void pass_words(uint32_t n)
{
    rd = (rd + n) & (R - 1u);
    consumed += n;
}

/* Finds the next frame that has come whole: 1 with rd and half at its marker, 0 when there is
 * none yet. */
/* TRLC-LINKS: REQ-FW-010 */
static int find_frame(void)
{
    uint32_t avail;
    /* one word more than a frame: a frame may start in the second half of a word */
    while ((avail = produced() - consumed) > N) {
        if (avail > R - N) {
            /* fell (nearly) a whole ring behind: the words at rd may be overwritten while
             * read; skip to the newest buffer boundary and resynchronise */
            spi_dma_stats.laps++;
            pass_words(avail - (avail & (N - 1u)));
        } else if (word_at(rd, half) == OHL_MARKER) {
            return 1;
        } else if (word_at(rd, half ^ 1u) == OHL_MARKER) {
            half ^= 1u;
            spi_dma_stats.halfsyncs++;
            return 1;
        } else {
            pass_words(1u);
            spi_dma_stats.resyncs++;
        }
    }
    return 0;
}

/* The stamp of the last frame, whose words (words of them) are the newest in the link's inbound
 * buffer. */
/* TRLC-LINKS: REQ-FW-055 */
static void put_stamp(uint32_t words)
{
    uint32_t k = (st_head + st_len) & (STAMPS - 1u);
    /* stream position after the frame's last word (one word more in the half-word phase: that
     * word's second half comes in the next received word) */
    uint32_t end = consumed + half;
    in_total += words;
    st_in[k] = in_total;
    st_word[k] = end;
    st_blk[k] = arrival(end);
    st_len++;
}

/* n words from ring position p on, in the DSP's order. */
/* TRLC-LINKS: REQ-FW-010, REQ-FW-217 */
static void copy_words(uint32_t *to, uint32_t p, uint32_t n)
{
    uint32_t a = rx_ring[p], b, i;
    if (half) {
        for (i = 0; i < n; i++, a = b) {
            b = rx_ring[(p + i + 1u) & (R - 1u)];
            to[i] = (b & 0xFFFF0000u) | (a & 0xFFFFu);
        }
    } else {
        for (i = 0; i < n; i++) {
            a = rx_ring[(p + i) & (R - 1u)];
            to[i] = (a << 16) | (a >> 16);
        }
    }
}

/* Copies what the frame at rd holds: its first words, as much payload as they say, and the check word. A
 * full DSP has no time to copy the rest of every frame. */
/* TRLC-LINKS: REQ-FW-010, REQ-FW-217 */
static void copy_frame(void)
{
    uint32_t len;
    copy_words(frame, rd, 3u);
    len = dm_umin(frame[2] & 0xFFFFu, OHL_MAX_PAYLOAD);
    copy_words(frame + 3, (rd + 3u) & (R - 1u), len);
    frame[N - 1u] = word_at((rd + N - 1u) & (R - 1u), half);
}

/* Hands the frame at rd to the link layer, which checks it. */
/* TRLC-LINKS: REQ-FW-010 */
static void take_frame(struct ohl *o)
{
    int r;
    if (st_len == STAMPS) {
        /* no stamp free: leave the frame unacknowledged, the host sends it again */
        spi_dma_stats.stamp_full++;
        pass_words(N);
        return;
    }
    copy_frame();
    r = ohl_on_frame(o, frame);
    if (r == OHL_RX_INVALID) {
        /* a marker inside a payload, or a torn frame: search on from the next word */
        pass_words(1u);
        spi_dma_stats.resyncs++;
        return;
    }
    pass_words(N);
    spi_dma_stats.frames_ok++;
    if (r > 0)
        put_stamp((uint32_t)r);
}

/* The frame that SPIB is sending. */
/* TRLC-LINKS: REQ-FW-010 */
static uint32_t tx_current(void)
{
    uint32_t cur = dma_index_of(REG(IISPIB), &tx_frames[0][0]) >> 8; /* N = 256 */
    return cur < SPI_DMA_TX_FRAMES ? cur : 0u;
}

/* TRLC-LINKS: REQ-FW-010 */
static uint32_t tx_waiting(void) { return tx_next != tx_current(); }

/* How many frames the link layer has room for, as it says itself in each frame. */
/* TRLC-LINKS: REQ-FW-226 */
static uint32_t rx_room(const struct ohl *o)
{
    uint32_t room = (OHL_IN_WORDS - o->in_len) / OHL_MAX_PAYLOAD;
    return room < o->max_window ? room : o->max_window;
}

/* An empty frame of the link's present epoch. */
/* TRLC-LINKS: REQ-FW-226 */
static int is_idle(const struct ohl *o, const uint32_t *f)
{
    return (f[2] & 0xFFFFu) == 0u && f[1] >> 24 == (OHL_KIND_DATA << 4 | o->epoch);
}

/* The empty frames that wait in the chain acknowledge what has come since they were filled: the
 * host hears of it up to two frames (0.8 ms) earlier. The one that follows the current frame may start
 * while it is written, so it stays as it is. */
/* TRLC-LINKS: REQ-FW-226 */
static void renew_acks(const struct ohl *o)
{
    uint32_t k, cur = tx_current();
    /* the current frame and those behind it that are filled: 1 to all of the chain */
    uint32_t filled = ((tx_next - cur - 1u) & (SPI_DMA_TX_FRAMES - 1u)) + 1u;
    for (k = 2; k < filled; k++) {
        uint32_t *f = (uint32_t *)tx_frames[(cur + k) & (SPI_DMA_TX_FRAMES - 1u)];
        if (is_idle(o, f))
            ohl_build(f, OHL_KIND_DATA, o->epoch, f[1] >> 16, o->rx_seq, rx_room(o), f[2] >> 16, 0, 0);
    }
}

/* Every frame before the one SPIB is sending has gone out: they are filled again in the order of the
 * chain. */
/* TRLC-LINKS: REQ-FW-010 */
static void fill_frame(struct ohl *o)
{
    ohl_next_frame(o, (uint32_t *)tx_frames[tx_next]);
    spi_dma_stats.tx_frames++;
    tx_next = (tx_next + 1u) & (SPI_DMA_TX_FRAMES - 1u);
}

/* TRLC-LINKS: REQ-FW-010, REQ-FW-217, REQ-FW-226 */
uint32_t spi_dma_poll(struct ohl *o)
{
    static uint32_t taken; /* the last call took a frame: one to fill comes first now */
    uint32_t seq = o->rx_seq;
    taken = find_frame() && !(taken && tx_waiting());
    if (taken)
        take_frame(o);
    else if (tx_waiting())
        fill_frame(o);
    if (o->rx_seq != seq)
        renew_acks(o);
    return tx_waiting() || find_frame();
}
