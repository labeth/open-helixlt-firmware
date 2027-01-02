/* Vendored from open-helixlt-sdk templates/dsp/ohl/ohl.c
 * (docs/third-party.md). Do not edit here; update from the SDK, without
 * its links to requirements. */
/* ENGMODEL-OWNER-UNIT: FU-SDK-TEMPLATES
 * OHL endpoint, DSP side (see ohl.h; docs/link-protocol.md §2–§5). SPDX-License-Identifier: GPL-3.0-or-later */
#include "ohl.h"

#define B8(x) ((x) & 0xFFu)
/* Signed 8-bit difference without int8_t (word-addressed targets have no 8-bit types). */
#define D8(a, b) ((int32_t)((B8((a) - (b)) ^ 0x80u)) - 0x80)

/* CRC-32 table (reflected polynomial 0xEDB88320), constant so that it needs no start-up
 * code and can live in any memory. */
static const uint32_t crc_table[256] = {
    0x00000000u, 0x77073096u, 0xEE0E612Cu, 0x990951BAu,
    0x076DC419u, 0x706AF48Fu, 0xE963A535u, 0x9E6495A3u,
    0x0EDB8832u, 0x79DCB8A4u, 0xE0D5E91Eu, 0x97D2D988u,
    0x09B64C2Bu, 0x7EB17CBDu, 0xE7B82D07u, 0x90BF1D91u,
    0x1DB71064u, 0x6AB020F2u, 0xF3B97148u, 0x84BE41DEu,
    0x1ADAD47Du, 0x6DDDE4EBu, 0xF4D4B551u, 0x83D385C7u,
    0x136C9856u, 0x646BA8C0u, 0xFD62F97Au, 0x8A65C9ECu,
    0x14015C4Fu, 0x63066CD9u, 0xFA0F3D63u, 0x8D080DF5u,
    0x3B6E20C8u, 0x4C69105Eu, 0xD56041E4u, 0xA2677172u,
    0x3C03E4D1u, 0x4B04D447u, 0xD20D85FDu, 0xA50AB56Bu,
    0x35B5A8FAu, 0x42B2986Cu, 0xDBBBC9D6u, 0xACBCF940u,
    0x32D86CE3u, 0x45DF5C75u, 0xDCD60DCFu, 0xABD13D59u,
    0x26D930ACu, 0x51DE003Au, 0xC8D75180u, 0xBFD06116u,
    0x21B4F4B5u, 0x56B3C423u, 0xCFBA9599u, 0xB8BDA50Fu,
    0x2802B89Eu, 0x5F058808u, 0xC60CD9B2u, 0xB10BE924u,
    0x2F6F7C87u, 0x58684C11u, 0xC1611DABu, 0xB6662D3Du,
    0x76DC4190u, 0x01DB7106u, 0x98D220BCu, 0xEFD5102Au,
    0x71B18589u, 0x06B6B51Fu, 0x9FBFE4A5u, 0xE8B8D433u,
    0x7807C9A2u, 0x0F00F934u, 0x9609A88Eu, 0xE10E9818u,
    0x7F6A0DBBu, 0x086D3D2Du, 0x91646C97u, 0xE6635C01u,
    0x6B6B51F4u, 0x1C6C6162u, 0x856530D8u, 0xF262004Eu,
    0x6C0695EDu, 0x1B01A57Bu, 0x8208F4C1u, 0xF50FC457u,
    0x65B0D9C6u, 0x12B7E950u, 0x8BBEB8EAu, 0xFCB9887Cu,
    0x62DD1DDFu, 0x15DA2D49u, 0x8CD37CF3u, 0xFBD44C65u,
    0x4DB26158u, 0x3AB551CEu, 0xA3BC0074u, 0xD4BB30E2u,
    0x4ADFA541u, 0x3DD895D7u, 0xA4D1C46Du, 0xD3D6F4FBu,
    0x4369E96Au, 0x346ED9FCu, 0xAD678846u, 0xDA60B8D0u,
    0x44042D73u, 0x33031DE5u, 0xAA0A4C5Fu, 0xDD0D7CC9u,
    0x5005713Cu, 0x270241AAu, 0xBE0B1010u, 0xC90C2086u,
    0x5768B525u, 0x206F85B3u, 0xB966D409u, 0xCE61E49Fu,
    0x5EDEF90Eu, 0x29D9C998u, 0xB0D09822u, 0xC7D7A8B4u,
    0x59B33D17u, 0x2EB40D81u, 0xB7BD5C3Bu, 0xC0BA6CADu,
    0xEDB88320u, 0x9ABFB3B6u, 0x03B6E20Cu, 0x74B1D29Au,
    0xEAD54739u, 0x9DD277AFu, 0x04DB2615u, 0x73DC1683u,
    0xE3630B12u, 0x94643B84u, 0x0D6D6A3Eu, 0x7A6A5AA8u,
    0xE40ECF0Bu, 0x9309FF9Du, 0x0A00AE27u, 0x7D079EB1u,
    0xF00F9344u, 0x8708A3D2u, 0x1E01F268u, 0x6906C2FEu,
    0xF762575Du, 0x806567CBu, 0x196C3671u, 0x6E6B06E7u,
    0xFED41B76u, 0x89D32BE0u, 0x10DA7A5Au, 0x67DD4ACCu,
    0xF9B9DF6Fu, 0x8EBEEFF9u, 0x17B7BE43u, 0x60B08ED5u,
    0xD6D6A3E8u, 0xA1D1937Eu, 0x38D8C2C4u, 0x4FDFF252u,
    0xD1BB67F1u, 0xA6BC5767u, 0x3FB506DDu, 0x48B2364Bu,
    0xD80D2BDAu, 0xAF0A1B4Cu, 0x36034AF6u, 0x41047A60u,
    0xDF60EFC3u, 0xA867DF55u, 0x316E8EEFu, 0x4669BE79u,
    0xCB61B38Cu, 0xBC66831Au, 0x256FD2A0u, 0x5268E236u,
    0xCC0C7795u, 0xBB0B4703u, 0x220216B9u, 0x5505262Fu,
    0xC5BA3BBEu, 0xB2BD0B28u, 0x2BB45A92u, 0x5CB36A04u,
    0xC2D7FFA7u, 0xB5D0CF31u, 0x2CD99E8Bu, 0x5BDEAE1Du,
    0x9B64C2B0u, 0xEC63F226u, 0x756AA39Cu, 0x026D930Au,
    0x9C0906A9u, 0xEB0E363Fu, 0x72076785u, 0x05005713u,
    0x95BF4A82u, 0xE2B87A14u, 0x7BB12BAEu, 0x0CB61B38u,
    0x92D28E9Bu, 0xE5D5BE0Du, 0x7CDCEFB7u, 0x0BDBDF21u,
    0x86D3D2D4u, 0xF1D4E242u, 0x68DDB3F8u, 0x1FDA836Eu,
    0x81BE16CDu, 0xF6B9265Bu, 0x6FB077E1u, 0x18B74777u,
    0x88085AE6u, 0xFF0F6A70u, 0x66063BCAu, 0x11010B5Cu,
    0x8F659EFFu, 0xF862AE69u, 0x616BFFD3u, 0x166CCF45u,
    0xA00AE278u, 0xD70DD2EEu, 0x4E048354u, 0x3903B3C2u,
    0xA7672661u, 0xD06016F7u, 0x4969474Du, 0x3E6E77DBu,
    0xAED16A4Au, 0xD9D65ADCu, 0x40DF0B66u, 0x37D83BF0u,
    0xA9BCAE53u, 0xDEBB9EC5u, 0x47B2CF7Fu, 0x30B5FFE9u,
    0xBDBDF21Cu, 0xCABAC28Au, 0x53B39330u, 0x24B4A3A6u,
    0xBAD03605u, 0xCDD70693u, 0x54DE5729u, 0x23D967BFu,
    0xB3667A2Eu, 0xC4614AB8u, 0x5D681B02u, 0x2A6F2B94u,
    0xB40BBE37u, 0xC30C8EA1u, 0x5A05DF1Bu, 0x2D02EF8Du
};

/* CRC-32 (zlib/IEEE) of words, each as 4 little-endian bytes: 4 table lookups per word. */
uint32_t ohl_crc32_words(const uint32_t *w, uint32_t n)
{
    uint32_t c = 0xFFFFFFFFu, i, x;
    for (i = 0; i < n; i++) {
        x = w[i];
        c = crc_table[(c ^ x) & 0xFFu] ^ (c >> 8);
        c = crc_table[(c ^ (x >> 8)) & 0xFFu] ^ (c >> 8);
        c = crc_table[(c ^ (x >> 16)) & 0xFFu] ^ (c >> 8);
        c = crc_table[(c ^ (x >> 24)) & 0xFFu] ^ (c >> 8);
    }
    return ~c;
}

void ohl_build(uint32_t *f, uint32_t kind, uint32_t epoch, uint32_t seq, uint32_t ack,
               uint32_t window, uint32_t count, const uint32_t *payload, uint32_t len)
{
    uint32_t i;
    f[0] = OHL_MARKER;
    f[1] = ((kind & 0xFu) << 28) | ((epoch & 0xFu) << 24) | (B8(seq) << 16) | (B8(ack) << 8) |
           B8(window);
    f[2] = ((count & 0xFFFFu) << 16) | len;
    for (i = 0; i < len; i++)
        f[3u + i] = payload[i];
    f[OHL_FRAME_WORDS - 1u] = ohl_crc32_words(f, 3u + len);
}

int ohl_valid(const uint32_t *f)
{
    uint32_t len;
    if (f[0] != OHL_MARKER)
        return 0;
    len = f[2] & 0xFFFFu;
    if (len > OHL_MAX_PAYLOAD)
        return 0;
    return ohl_crc32_words(f, 3u + len) == f[OHL_FRAME_WORDS - 1u];
}

static void reset_counters(struct ohl *o)
{
    o->next_seq = 1;
    o->acked = 0;
    o->resend_on = 0;
    o->stall = 0;
    o->peer_window = 1;
    o->rx_seq = 0;
    o->have_count = 0;
    o->out_len = 0;
    o->in_len = 0;
    o->waits = 0;
    o->broken = 0;
}

void ohl_init(struct ohl *o)
{
    uint32_t i;
    o->epoch = 0;
    o->restart_pending = 0;
    o->tx_count = 0;
    o->max_window = 8;
    o->fresh = 0;
    o->out_head = 0;
    o->in_head = 0;
    for (i = 0; i < OHL_RETAIN; i++)
        o->ret_seq[i] = 0x100; /* never a seq */
    o->stats.frames_rx = o->stats.invalid = o->stats.lost = o->stats.accepted = 0;
    o->stats.duplicates = o->stats.retransmits = o->stats.frames_tx = 0;
    o->stats.repeats = o->stats.restarts = 0;
    reset_counters(o);
}

static uint32_t outstanding(const struct ohl *o) { return B8(o->next_seq - 1u - o->acked); }

static uint32_t window(const struct ohl *o)
{
    uint32_t w = (OHL_IN_WORDS - o->in_len) / OHL_MAX_PAYLOAD;
    return w < o->max_window ? w : o->max_window;
}

int ohl_send(struct ohl *o, uint32_t type, const uint32_t *payload, uint32_t n)
{
    uint32_t i;
    if (n > OHL_MAX_MESSAGE || o->out_len + n + 1u > OHL_OUT_WORDS)
        return 0;
    o->out[(o->out_head + o->out_len++) % OHL_OUT_WORDS] = (type << 16) | n;
    for (i = 0; i < n; i++)
        o->out[(o->out_head + o->out_len++) % OHL_OUT_WORDS] = payload[i];
    return 1;
}

/* Copies n words out of the inbound ring, from place `at` on (at < OHL_IN_WORDS): two straight copies. */
static void ring_out(uint32_t *to, const uint32_t *ring, uint32_t at, uint32_t n)
{
    uint32_t i, first = OHL_IN_WORDS - at;
    if (first > n)
        first = n;
    for (i = 0; i < first; i++)
        to[i] = ring[at + i];
    for (; i < n; i++)
        to[i] = ring[i - first];
}

/* The same into the ring. */
static void ring_in(uint32_t *ring, uint32_t at, const uint32_t *from, uint32_t n)
{
    uint32_t i, first = OHL_IN_WORDS - at;
    if (first > n)
        first = n;
    for (i = 0; i < first; i++)
        ring[at + i] = from[i];
    for (; i < n; i++)
        ring[i - first] = from[i];
}

int ohl_recv(struct ohl *o, uint32_t *type, uint32_t *buf, uint32_t cap, uint32_t *n)
{
    uint32_t h, t, len;
    for (;;) {
        if (o->in_len == 0)
            return 0;
        h = o->in[o->in_head];
        t = h >> 16;
        len = h & 0xFFFFu;
        if (o->in_len < len + 1u || len >= OHL_IN_WORDS) /* (the ring never holds more) */
            return 0;
        ring_out(buf, o->in, (o->in_head + 1u) % OHL_IN_WORDS, len < cap ? len : cap);
        o->in_head = (o->in_head + len + 1u) % OHL_IN_WORDS;
        o->in_len -= len + 1u;
        if (t != 0) {
            *type = t;
            *n = len;
            return 1;
        }
    }
}

/* A payload frame: accepted if it is the next one and fits. */
static int accept(struct ohl *o, uint32_t seq, const uint32_t *payload, uint32_t len)
{
    if (seq != B8(o->rx_seq + 1u)) {
        o->stats.duplicates++;
        return 0;
    }
    if (OHL_IN_WORDS - o->in_len < len)
        return 0; /* no room: not acknowledged, the peer resends */
    ring_in(o->in, (o->in_head + o->in_len) % OHL_IN_WORDS, payload, len);
    o->in_len += len;
    o->rx_seq = seq;
    o->stats.accepted++;
    return (int)len;
}

/* Whether the next message can never be whole (docs/link-protocol.md §4). */
static uint32_t is_broken(struct ohl *o)
{
    const uint32_t n = o->in_len > 0u ? o->in[o->in_head] & 0xFFFFu : 0u;
    if (n > OHL_LONGEST)
        return 1;
    if (o->in_len == 0u || o->in_len > n) {
        o->waits = 0;
        return 0;
    }
    return ++o->waits > OHL_MESSAGE_FRAMES;
}

int ohl_on_frame(struct ohl *o, const uint32_t *f)
{
    uint32_t kind, epoch, seq, ack, win, count, len, adv, gap;
    int got = 0;
    if (!ohl_valid(f)) {
        o->stats.invalid++;
        return OHL_RX_INVALID;
    }
    kind = f[1] >> 28;
    epoch = (f[1] >> 24) & 0xFu;
    seq = B8(f[1] >> 16);
    ack = B8(f[1] >> 8);
    win = B8(f[1]);
    count = f[2] >> 16;
    len = f[2] & 0xFFFFu;
    if (len > OHL_MAX_PAYLOAD) /* (ohl_valid takes no longer one) */
        len = OHL_MAX_PAYLOAD;
    /* Count not ahead of the last one: a peer transmit buffer sent again (up to ring size - 1
     * frames old). Ignored entirely, before any epoch handling (docs §3). */
    if (o->have_count && !o->restart_pending && ((count - o->last_count - 1u) & 0xFFFFu) >= 0x8000u) {
        o->stats.repeats++;
        return OHL_RX_REPEAT;
    }
    o->stats.frames_rx++;
    if (o->restart_pending) {
        if (epoch != o->epoch)
            return OHL_RX_OK;
        o->restart_pending = 0;
    } else if (epoch != o->epoch) {
        /* New epoch: adopt and reset. Restart frames of the epoch already adopted are the
         * initiator still waiting for an answer: they change nothing (docs §5). */
        o->epoch = epoch;
        reset_counters(o);
        o->stats.restarts++;
        o->last_count = count;
        o->have_count = 1;
        o->fresh++;
        return OHL_RX_RESTARTED;
    }
    if (o->have_count) {
        gap = (count - o->last_count - 1u) & 0xFFFFu;
        if (gap < 0x8000u)
            o->stats.lost += gap;
    }
    o->last_count = count;
    o->have_count = 1;
    o->fresh++;
    if (kind == OHL_KIND_RESTART)
        return 0;
    adv = B8(ack - o->acked);
    if (adv != 0 && adv <= outstanding(o)) {
        o->acked = ack;
        o->stall = 0;
        if (o->resend_on && D8(o->resend, o->acked) <= 0)
            o->resend_on = 0;
    } else if (outstanding(o) > 0) {
        o->stall++;
    }
    o->peer_window = win;
    if (kind == OHL_KIND_DATA && len > 0u)
        got = accept(o, seq, f + 3, len);
    o->broken |= is_broken(o);
    return o->broken ? OHL_RX_VIOLATION : got;
}

static void header(struct ohl *o, uint32_t *f, uint32_t kind, uint32_t seq,
                   const uint32_t *payload, uint32_t len)
{
    ohl_build(f, kind, o->epoch, seq, o->rx_seq, window(o), o->tx_count, payload, len);
    o->tx_count = (o->tx_count + 1u) & 0xFFFFu;
    o->stats.frames_tx++;
}

void ohl_next_frame(struct ohl *o, uint32_t *f)
{
    uint32_t s, slot, n, i;
    if (o->restart_pending) {
        header(o, f, OHL_KIND_RESTART, 0, 0, 0);
        return;
    }
    if (o->broken) {
        const uint32_t detail[2] = {OHL_FAULT_STREAM, 0};
        ohl_fault_frame(o, f, detail, 2);
        return;
    }
    if (outstanding(o) > 0 && o->stall > OHL_RETX_FRAMES && !o->resend_on) {
        o->resend = B8(o->acked + 1u);
        o->resend_on = 1;
        o->stall = 0;
    }
    if (o->resend_on) {
        s = o->resend;
        slot = s % OHL_RETAIN;
        o->resend = B8(s + 1u);
        if (o->resend == o->next_seq)
            o->resend_on = 0;
        if (o->ret_seq[slot] == s) {
            o->stats.retransmits++;
            header(o, f, OHL_KIND_DATA, s, o->ret_data[slot], o->ret_len[slot]);
            return;
        }
    }
    if (o->out_len > 0 && outstanding(o) < OHL_RETAIN &&
        B8(o->next_seq - o->acked) <= o->peer_window) {
        n = o->out_len < OHL_MAX_PAYLOAD ? o->out_len : OHL_MAX_PAYLOAD;
        s = o->next_seq;
        slot = s % OHL_RETAIN;
        o->ret_seq[slot] = s;
        o->ret_len[slot] = n;
        for (i = 0; i < n; i++)
            o->ret_data[slot][i] = o->out[(o->out_head + i) % OHL_OUT_WORDS];
        o->out_head = (o->out_head + n) % OHL_OUT_WORDS;
        o->out_len -= n;
        o->next_seq = B8(s + 1u);
        header(o, f, OHL_KIND_DATA, s, o->ret_data[slot], n);
        return;
    }
    header(o, f, OHL_KIND_DATA, B8(o->next_seq - 1u), 0, 0);
}

void ohl_fault_frame(struct ohl *o, uint32_t *f, const uint32_t *detail, uint32_t n)
{
    if (n > OHL_MAX_PAYLOAD)
        n = OHL_MAX_PAYLOAD;
    header(o, f, OHL_KIND_FAULT, B8(o->next_seq - 1u), detail, n);
}

void ohl_rx_init(struct ohl_rx *r)
{
    r->have = 0;
    r->prev = 0;
    r->odd = 0;
    r->resyncs = 0;
    r->frames_valid = 0;
}

int ohl_rx_push(struct ohl_rx *r, struct ohl *o, uint32_t raw)
{
    /* Host halves arrive in the order lo(0) hi(0) lo(1) hi(1) ...; the port puts the first
     * received half in bits 31..16. Even phase: raw(k) = lo(k) << 16 | hi(k). Odd phase:
     * raw(k) = hi(k) << 16 | lo(k + 1), so link word k = (raw(k) & 0xFFFF0000) |
     * (raw(k - 1) & 0xFFFF). */
    uint32_t even = (raw << 16) | (raw >> 16);
    uint32_t odd = (raw & 0xFFFF0000u) | (r->prev & 0xFFFFu);
    uint32_t w;
    int done = 0;
    r->prev = raw;
    if (r->have == 0u) {
        if (even == OHL_MARKER)
            r->odd = 0;
        else if (odd == OHL_MARKER)
            r->odd = 1;
        else
            return 0;
    }
    w = r->odd ? odd : even;
    r->frame[r->have++] = w;
    if (r->have == OHL_FRAME_WORDS) {
        r->have = 0;
        if (ohl_valid(r->frame)) {
            r->frames_valid++;
            ohl_on_frame(o, r->frame);
            done = 1;
        } else {
            r->resyncs++;
        }
    }
    return done;
}

uint32_t ohl_rx_push_n(struct ohl_rx *r, struct ohl *o, const volatile uint32_t *raw, uint32_t n)
{
    uint32_t i = 0, frames = 0, k, take, odd, prev;
    while (i < n) {
        if (r->have == 0u) {
            /* Searching: one word at a time. */
            frames += (uint32_t)ohl_rx_push(r, o, raw[i]);
            i++;
            continue;
        }
        /* Locked: copy the rest of the frame in one loop. */
        take = OHL_FRAME_WORDS - r->have;
        if (take > n - i)
            take = n - i;
        odd = r->odd;
        prev = r->prev;
        for (k = 0; k < take; k++) {
            uint32_t w = raw[i + k];
            r->frame[r->have + k] =
                odd ? ((w & 0xFFFF0000u) | (prev & 0xFFFFu)) : ((w << 16) | (w >> 16));
            prev = w;
        }
        r->prev = prev;
        r->have += take;
        i += take;
        if (r->have == OHL_FRAME_WORDS) {
            r->have = 0;
            if (ohl_valid(r->frame)) {
                r->frames_valid++;
                ohl_on_frame(o, r->frame);
                frames++;
            } else {
                r->resyncs++;
            }
        }
    }
    return frames;
}
