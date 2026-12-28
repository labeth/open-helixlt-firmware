// ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
//! A host stand-in for a DSP-only board: what the host firmware does for the DSPs, at the
//! level of SPI frames and GPIOs, without an Arm core.
//!
//! Per DSP: reset and chip select, the SPI-slave boot of spec 03 §3.2/§3.3 (both DSPs in
//! parallel, which the spec's sequential order allows a host to shorten), the ready line, then
//! the interim frame layer (SDK template; to be replaced by OHL) at 20.4 MHz with sequence/credit flow control (helixlt-bsp
//! `dsp_link::LinkState`), carrying our protocol's messages from a timed script; every
//! DSP -> host message is logged with its time.

use board::cosim::{CallIn, Chip, Io, Port, PortKind, Request, Response, Signal, SignalIn};
use dsp_proto as p;
use helixlt_bsp::dsp_link as dl;
use helixlt_bsp::ohl::{self, Endpoint, Rx, FRAME_WORDS};

/// Host -> DSP: a 32-bit word goes out as two 16-bit halves, bits 15..0 first.
// TRLC-LINKS: REQ-FW-010
const fn host_tx_halves(w: u32) -> [u16; 2] {
    [w as u16, (w >> 16) as u16]
}

/// DSP -> host: the first half received is bits 31..16.
// TRLC-LINKS: REQ-FW-010
const fn host_rx_word(first: u16, second: u16) -> u32 {
    ((first as u32) << 16) | second as u32
}

/// OHL message types of our layer (docs/dsp-protocol.md §1).
const MSG_IN: u16 = 0x0100;
const MSG_OUT: u16 = 0x8100;
/// Words the endpoint holds in each direction.
const EP_WORDS: usize = 4096;
type Ep = Endpoint<EP_WORDS, EP_WORDS>;
use sim_core::signal::SpiMode;
use sim_core::Ps;
use std::collections::VecDeque;

const PS_PER_US: Ps = 1_000_000;
/// How long the reset of a DSP is low.
const RESET_LOW: Ps = 2_000 * PS_PER_US;

// TRLC-LINKS: REQ-FW-050, REQ-FW-010
pub fn spi_port(d: usize) -> Port {
    Port::new(PortKind::Spi, d as u32)
}
// TRLC-LINKS: REQ-FW-050
pub fn reset_port(d: usize) -> Port {
    Port::pin(10 + d as u32)
}
// TRLC-LINKS: REQ-FW-050
pub fn cs_port(d: usize) -> Port {
    Port::pin(20 + d as u32)
}
// TRLC-LINKS: REQ-FW-050
pub fn ready_port(d: usize) -> Port {
    Port::pin(30 + d as u32)
}

#[derive(Clone, Debug, PartialEq)]
enum Phase {
    /// Reset low until the time.
    Reset(Ps),
    /// Reset released, chip select goes low at the time.
    Select(Ps),
    /// Sending boot frames.
    Boot,
    /// Waiting for the ready line.
    WaitReady,
    Link,
}

#[derive(Clone)]
struct Dsp {
    phase: Phase,
    /// Boot frames with a wait (µs) before each frame: those left to send, and all of them.
    boot: VecDeque<(u32, u16)>,
    image: VecDeque<(u32, u16)>,
    /// When the host starts the DSP again.
    restarts: VecDeque<Ps>,
    next: Ps,
    ready: bool,
    /// The ready line was seen high after reset (it may read low while the DSP boots).
    seen_high: bool,
    /// The host endpoint (shared by clones of the stand-in: the board clones chips only to box them).
    ohl: std::sync::Arc<std::sync::Mutex<Ep>>,
    /// Halves of the frame being sent and the halves received.
    tx: Vec<u16>,
    tx_pos: usize,
    rx: Vec<u16>,
    /// Messages to send, in two lanes as in the engine (engine/msgq.h).
    lanes: Lanes,
    /// Link fault injection: extra 16-bit exchanges outside any frame, pending now and
    /// queued for later (not before, count). One extra half moves every later host word by
    /// half a received word (the case the DSP's half-word resync handles).
    pad: u32,
    slips: VecDeque<(Ps, u32)>,
    /// From when until when the program of the host stands still and its hardware sends the last frame again.
    stands: Option<(Ps, Ps)>,
    last_count: Option<u32>,
    /// frames that start with the marker but fail the frame check (torn or corrupt): the BSP
    /// host counts them as invalid
    torn: u32,
    /// times a frame started elsewhere than right after the previous one, the first frame
    /// included (it must start with the host's first exchange): the DSP's stream shifted,
    /// and a host that keeps its frame alignment, as the BSP does (receive slots from its
    /// first exchange on), counts invalid frames until it realigns
    shifts: u32,
    locked: bool,
    /// halfword offset of the first valid frame from the host's first exchange (a host
    /// whose receive slots start with its first exchange, as the BSP's do, expects 0)
    first_k: Option<usize>,
    count_at: Option<Ps>,
    acks: AckTimes,
    pub count_gap: Ps,
    pub boot_done_at: Option<Ps>,
    pub ready_at: Option<Ps>,
}

/// A message to send, not before a time. `order` counts the messages of both lanes.
#[derive(Clone, Debug)]
struct Waiting {
    at: Ps,
    order: usize,
    words: Vec<u32>,
}

/// How long the DSP takes to acknowledge a frame: from its first half on the link to the last half of
/// the frame that acknowledges it.
#[derive(Clone, Debug, Default)]
struct AckTimes {
    /// The frame to send next, if it needs an acknowledgement.
    next: Option<u8>,
    /// Sequence number and start of the frames that wait for it.
    waiting: VecDeque<(u8, Ps)>,
    total: Ps,
    count: u32,
    longest: Ps,
}

impl AckTimes {
    /// The frame to send next; one without words is not acknowledged.
    // TRLC-LINKS: REQ-FW-226
    fn prepared(&mut self, f: &[u32; FRAME_WORDS]) {
        let seq = (f[1] >> 16) as u8;
        let again = self.waiting.iter().any(|w| w.0 == seq);
        let data = f[2] & 0xFFFF != 0 && f[1] >> 28 == 0;
        self.next = Some(seq).filter(|_| data && !again);
    }

    /// The first half of that frame goes out.
    // TRLC-LINKS: REQ-FW-226
    fn started(&mut self, at: Ps) {
        self.waiting.extend(self.next.take().map(|seq| (seq, at)));
    }

    // TRLC-LINKS: REQ-FW-226
    fn acknowledged(&mut self, f: &[u32; FRAME_WORDS], at: Ps) {
        let ack = (f[1] >> 8) as u8;
        let reached = |w: &mut (u8, Ps)| ack.wrapping_sub(w.0) < 0x80;
        while let Some((_, start)) = self.waiting.pop_front_if(reached) {
            let time = at - start;
            self.longest = self.longest.max(time);
            self.total += time;
            self.count += 1;
        }
    }
}

/// The messages to send to a DSP: those for the sounds, and those that bring or free a resource.
/// The first pass the second, but for the ones that may need a resource, and a resource message
/// waits for every earlier one (docs/dsp-protocol.md section 7).
#[derive(Clone, Debug, Default)]
struct Lanes {
    play: VecDeque<Waiting>,
    resource: VecDeque<Waiting>,
    count: usize,
}

impl Lanes {
    // TRLC-LINKS: REQ-FW-219
    fn put(&mut self, at: Ps, words: Vec<u32>) {
        let op = words.first().map_or(0, |w| w >> 24);
        let lane = if (p::OP_RES_BEGIN..=p::OP_RES_FREE).contains(&op) {
            &mut self.resource
        } else {
            &mut self.play
        };
        let order = self.count;
        lane.push_back(Waiting { at, order, words });
        self.count += 1;
    }

    /// The next message whose time has come and that fits in `room` words. A resource message
    /// goes only when the endpoint is `empty`: what comes meanwhile then waits for one at most.
    // TRLC-LINKS: REQ-FW-219
    fn take(&mut self, now: Ps, room: usize, empty: bool) -> Option<Vec<u32>> {
        let place = |w: &Waiting| (w.at, w.order);
        let (play, resource) = (self.play.front(), self.resource.front());
        let before = |a: &Waiting, b: Option<&Waiting>| b.is_none_or(|b| place(a) < place(b));
        let ready = |w: &&Waiting| w.at <= now && w.words.len() < room;
        let needs = |w: &Waiting| matches!(w.words[0] >> 24, p::OP_GRAPH_BEGIN | p::OP_NODE_ADD);
        let may_play = play
            .filter(ready)
            .is_some_and(|w| !needs(w) || before(w, resource));
        if may_play {
            return self.play.pop_front().map(|w| w.words);
        }
        let next = resource.filter(ready);
        if !empty || !next.is_some_and(|w| before(w, play)) {
            return None;
        }
        self.resource.pop_front().map(|w| w.words)
    }

    // TRLC-LINKS: REQ-FW-010
    fn len(&self) -> usize {
        self.play.len() + self.resource.len()
    }
}

/// One logged DSP -> host message.
#[derive(Clone, Debug)]
// ENGMODEL-LINKS: DO-FW-LINK-MESSAGE
pub struct Logged {
    pub at: Ps,
    pub dsp: usize,
    pub words: Vec<u32>,
}

/// Script pseudo-message: slip the link (see `HostStub::send`).
pub const LINK_SLIP: u32 = 0x5117_0000;
/// The same: the program of the host stands still.
pub const HOST_STANDS: u32 = 0x5117_0001;
/// The same: the host resets the DSP and boots it again.
pub const DSP_RESTART: u32 = 0x5117_0002;

#[derive(Clone)]
// ENGMODEL-LINKS: IF-FW-DSP-LINK
pub struct HostStub {
    now: Ps,
    dsps: Vec<Dsp>,
    /// SPI frame period at boot (17 MHz) and run time (20.4 MHz) for 16 bits (spec 03 §2.1).
    boot_period: Ps,
    run_period: Ps,
    pub log: Vec<Logged>,
    pub notes: Vec<String>,
    /// Earliest time the link starts (its first frame), whatever the boot took: a fixed
    /// start puts every later frame boundary, and so every message's arrival, at the same
    /// simulated time for any engine image (see `set_link_start`).
    link_start: Ps,
}

const MODE3: SpiMode = SpiMode {
    cpol: true,
    cpha: true,
    lsb_first: false,
    hz: 20_400_000,
};

/// One boot word as its two frames, the first after a wait of `wait` µs.
// TRLC-LINKS: REQ-FW-050
fn push_boot_word(v: &mut VecDeque<(u32, u16)>, w: u32, wait: u32) {
    let f = dl::boot_frames(w);
    v.push_back((wait, f[0]));
    v.push_back((0, f[1]));
}

/// The header (after a wait of `wait` µs) and payload of the boot block at `i`: (tag, count,
/// index after the block).
// TRLC-LINKS: REQ-FW-050
fn boot_block(
    v: &mut VecDeque<(u32, u16)>,
    stream: &[u32],
    (i, wait): (usize, u32),
) -> Result<(u8, u32, usize), String> {
    if i + 3 > stream.len() {
        return Err("boot stream ends inside a header".into());
    }
    let tag = (stream[i] & 0xFF) as u8;
    let count = stream[i + 1];
    push_boot_word(v, stream[i], wait);
    push_boot_word(v, stream[i + 1], 0);
    push_boot_word(v, stream[i + 2], 0);
    let i = i + 3;
    let n = dl::payload_words(tag, count).ok_or(format!("bad tag {tag:#x}"))? as usize;
    if i + n > stream.len() {
        return Err("boot stream ends inside a payload".into());
    }
    // Our toolchain's streams need no tag 0x3 half rotation (helixlt-bsp Tag3Order).
    for &p in &stream[i..i + n] {
        push_boot_word(v, p, 0);
    }
    Ok((tag, count, i + n))
}

/// The boot frames of a stream (stream words, spec 03 §3.2), with zero-fill waits.
// TRLC-LINKS: REQ-FW-050
// ENGMODEL-LINKS: DO-FW-ENGINE-IMAGE
fn boot_frames(stream: &[u32]) -> Result<VecDeque<(u32, u16)>, String> {
    let mut v = VecDeque::new();
    if stream.len() < dl::KERNEL_WORDS {
        return Err("boot stream shorter than the kernel".into());
    }
    for &k in &stream[..dl::KERNEL_WORDS] {
        push_boot_word(&mut v, k, 0);
    }
    let mut i = dl::KERNEL_WORDS;
    // 10 ms after the kernel (spec 03 §3.3 step 3.3)
    let mut wait = 10_000;
    loop {
        let (tag, count, next) = boot_block(&mut v, stream, (i, wait))?;
        i = next;
        wait = dl::zero_fill_wait_us(tag, count);
        if tag == 0 {
            break;
        }
    }
    Ok(v)
}

/// Halfwords of one frame from the DSP.
const RX_FRAME: usize = 2 * FRAME_WORDS;

/// The frame whose words start at halfword `k` of `rx`.
// TRLC-LINKS: REQ-FW-010
fn frame_at(rx: &[u16], k: usize) -> [u32; FRAME_WORDS] {
    let mut f = [0u32; FRAME_WORDS];
    for (i, w) in f.iter_mut().enumerate() {
        *w = host_rx_word(rx[k + 2 * i], rx[k + 2 * i + 1]);
    }
    f
}

/// A marker in the halfwords before `end` (skipped over) starts a frame that failed the check.
// TRLC-LINKS: REQ-FW-010
fn marker_in(rx: &[u16], end: usize) -> bool {
    (0..end.min(rx.len().saturating_sub(1))).any(|j| host_rx_word(rx[j], rx[j + 1]) == ohl::MARKER)
}

/// `DSP_RENDER_BAD`: a note about a bad frame, while there are fewer than `max` notes.
// TRLC-LINKS: REQ-FW-010
fn note_bad(notes: &mut Vec<String>, max: usize, note: impl FnOnce() -> String) {
    if std::env::var("DSP_RENDER_BAD").is_ok() && notes.len() < max {
        notes.push(note());
    }
}

impl Dsp {
    /// The state of the host for a DSP that is in reset until `until`: everything as at the first start, but
    /// what is still to be sent.
    // TRLC-LINKS: REQ-FW-010, REQ-FW-434
    fn restart(&mut self, until: Ps) {
        self.restarts.pop_front();
        self.phase = Phase::Reset(until);
        self.next = until;
        self.boot = self.image.clone();
        (self.ready, self.seen_high, self.locked) = (false, false, false);
        *self.ohl.lock().unwrap() = Ep::new();
        self.tx.clear();
        self.rx.clear();
        self.tx_pos = 0;
        self.acks = AckTimes::default();
        (self.last_count, self.count_at) = (None, None);
    }

    /// The DSP's frames need not start with the host's (a DMA-driven DSP sends its frames
    /// back to back from wherever its chain started): the first marker at 16-bit
    /// granularity that starts a frame passing the CRC check, as the BSP host finds it.
    // TRLC-LINKS: REQ-FW-010
    fn find_frame(&self) -> Option<usize> {
        (0..=self.rx.len() - RX_FRAME).find(|&k| {
            host_rx_word(self.rx[k], self.rx[k + 1]) == ohl::MARKER
                && ohl::parse(&frame_at(&self.rx, k)).is_some()
        })
    }

    /// No frame in two frames' worth: keep only the last frame's worth.
    // TRLC-LINKS: REQ-FW-010
    fn drop_unframed(&mut self) {
        if self.rx.len() < 2 * RX_FRAME {
            return;
        }
        let keep = self.rx.len() - RX_FRAME;
        if marker_in(&self.rx, keep) {
            self.torn += 1;
        }
        self.rx.drain(..keep);
    }

    /// The host watchdog follows `count` progress (OHL §5): track the longest time with no
    /// new count. Progress = a newer count (16-bit, forward by less than half the range): a
    /// chain that re-sends its old frames cycles through old counts, which is no progress.
    // TRLC-LINKS: REQ-FW-052
    fn count_progress(&mut self, count: u32, at: Ps) {
        let newer = self.last_count.is_none_or(|l| {
            let d = count.wrapping_sub(l) & 0xFFFF;
            d != 0 && d < 0x8000
        });
        if !newer {
            return;
        }
        if let Some(t) = self.count_at {
            self.count_gap = self.count_gap.max(at.saturating_sub(t));
        }
        self.last_count = Some(count);
        self.count_at = Some(at);
    }

    /// Pending link slips due at `at` (only between frames).
    // TRLC-LINKS: REQ-FW-010
    fn take_slips(&mut self, at: Ps) {
        while let Some(&(t, n)) = self.slips.front() {
            if t > at {
                break;
            }
            self.pad += n;
            self.slips.pop_front();
        }
    }

    /// The next halfword to send: a pad exchange between frames, or the frame's next half.
    // TRLC-LINKS: REQ-FW-010
    fn next_half(&mut self, at: Ps) -> u16 {
        if self.tx_pos == 0 {
            self.take_slips(at);
        }
        if self.tx_pos == 0 && self.pad > 0 {
            self.pad -= 1;
            0
        } else {
            self.acks.started(at);
            self.tx_pos += 1;
            self.tx[self.tx_pos - 1]
        }
    }
}

impl HostStub {
    // TRLC-LINKS: REQ-FW-050, REQ-FW-010
    pub fn new(streams: &[Vec<u32>]) -> Result<HostStub, String> {
        let mut dsps = Vec::new();
        for s in streams {
            let image = boot_frames(s)?;
            dsps.push(Dsp {
                phase: Phase::Reset(RESET_LOW),
                boot: image.clone(),
                image,
                restarts: VecDeque::new(),
                next: 0,
                ready: false,
                seen_high: false,
                ohl: std::sync::Arc::new(std::sync::Mutex::new(Ep::new())),
                tx: Vec::new(),
                tx_pos: 0,
                rx: Vec::new(),
                lanes: Lanes::default(),
                pad: 0,
                slips: VecDeque::new(),
                stands: None,
                last_count: None,
                torn: 0,
                shifts: 0,
                locked: false,
                first_k: None,
                count_at: None,
                acks: AckTimes::default(),
                count_gap: 0,
                boot_done_at: None,
                ready_at: None,
            });
        }
        Ok(HostStub {
            now: 0,
            dsps,
            boot_period: 16 * 1_000_000 / 17, // ps per 16 bits at 17 MHz
            run_period: 16 * 1_000_000 * 10 / 204, // at 20.4 MHz
            log: Vec::new(),
            notes: Vec::new(),
            link_start: 0,
        })
    }

    /// Queue a message for DSP `d` (0-based) to be sent at or after `at`. A message
    /// `[LINK_SLIP, n]` is not sent: it slips the link by n halves at the first frame
    /// boundary at or after `at`. `[HOST_STANDS, ms]` stops the program of the host for so long.
    /// `[DSP_RESTART]` resets the DSP at `at` and boots it again.
    // TRLC-LINKS: REQ-FW-010, REQ-FW-055
    // ENGMODEL-LINKS: DO-FW-LINK-MESSAGE
    pub fn send(&mut self, d: usize, at: Ps, words: Vec<u32>) {
        if words.len() == 2 && words[0] == LINK_SLIP {
            self.dsps[d].slips.push_back((at, words[1]));
            return;
        }
        if words.len() == 2 && words[0] == HOST_STANDS {
            let long = Ps::from(words[1]) * 1_000 * PS_PER_US;
            self.dsps[d].stands = Some((at, at + long));
            return;
        }
        if words == [DSP_RESTART] {
            self.dsps[d].restarts.push_back(at);
            return;
        }
        self.dsps[d].lanes.put(at, words);
    }

    /// The link's first frame goes out at `at` (absolute), or 1 ms after the ready line if
    /// that is later. The host sends frames back to back from then on, so frame boundaries,
    /// and with them the arrival of every message, are fixed in simulated time: the
    /// converter frames run from time 0, so the host's timing is the same in samples for
    /// every engine image and processing cost (docs/dsp-protocol.md §7).
    // TRLC-LINKS: REQ-FW-055
    pub fn set_link_start(&mut self, at: Ps) {
        self.link_start = at;
    }
    /// When the link started for DSP `d` (its first frame), if it has.
    // TRLC-LINKS: REQ-FW-055
    pub fn link_started(&self, d: usize) -> Option<Ps> {
        self.dsps[d]
            .ready_at
            .map(|r| (r + 1_000 * PS_PER_US).max(self.link_start))
    }

    /// Extra 16-bit exchanges before the first frame of DSP `d` (start-up alignment).
    // TRLC-LINKS: REQ-FW-010
    pub fn set_pad(&mut self, d: usize, halves: u32) {
        self.dsps[d].pad = halves;
    }

    // TRLC-LINKS: REQ-FW-050
    pub fn linked(&self, d: usize) -> bool {
        self.dsps[d].phase == Phase::Link
    }
    // TRLC-LINKS: REQ-FW-050
    pub fn ready_at(&self, d: usize) -> Option<Ps> {
        self.dsps[d].ready_at
    }
    /// Times DSP `d`'s frame stream shifted (realigns of a host that keeps its alignment).
    // TRLC-LINKS: REQ-FW-010
    pub fn shifts(&self, d: usize) -> u32 {
        self.dsps[d].shifts
    }
    /// Offset (halfwords) of DSP `d`'s first valid frame from the host's first exchange.
    // TRLC-LINKS: REQ-FW-010
    pub fn first_offset(&self, d: usize) -> Option<usize> {
        self.dsps[d].first_k
    }
    /// Frames from DSP `d` that started with the marker but failed the frame check.
    // TRLC-LINKS: REQ-FW-010
    pub fn torn(&self, d: usize) -> u32 {
        self.dsps[d].torn
    }
    /// OHL (invalid, lost) frames seen from DSP `d`.
    // TRLC-LINKS: REQ-FW-010
    pub fn link_errors(&self, d: usize) -> (u32, u32) {
        let st = &self.dsps[d].ohl.lock().unwrap().stats;
        (st.invalid, st.lost)
    }
    // TRLC-LINKS: REQ-FW-010
    pub fn pending(&self, d: usize) -> usize {
        self.dsps[d].lanes.len()
    }
    /// Longest time between two DSP frames with different `count` (the host watchdog's view).
    // TRLC-LINKS: REQ-FW-052
    pub fn count_gap(&self, d: usize) -> Ps {
        self.dsps[d].count_gap
    }
    /// Mean and longest time until DSP `d` acknowledged a frame.
    // TRLC-LINKS: REQ-FW-226
    pub fn ack_times(&self, d: usize) -> (Ps, Ps) {
        let acks = &self.dsps[d].acks;
        (acks.total / Ps::from(acks.count.max(1)), acks.longest)
    }
    // TRLC-LINKS: REQ-FW-010
    pub fn resent(&self, d: usize) -> u32 {
        self.dsps[d].ohl.lock().unwrap().stats.retransmits
    }
    /// OHL counters of the host side of link `d`: (frames received, accepted, duplicates,
    /// repeats).
    // TRLC-LINKS: REQ-FW-010
    pub fn link_state(&self, d: usize) -> (u32, u32, u32, u32) {
        let st = &self.dsps[d].ohl.lock().unwrap().stats;
        (st.frames_rx, st.accepted, st.duplicates, st.repeats)
    }

    // TRLC-LINKS: REQ-FW-010
    fn next_frame(&mut self, d: usize) {
        let x = &mut self.dsps[d];
        x.tx_pos = 0;
        let is_now = |(from, to): (Ps, Ps)| (from..to).contains(&self.now);
        if x.stands.is_some_and(is_now) {
            return; // (the last frame goes out again)
        }
        let mut ep = x.ohl.lock().unwrap();
        // queued messages whose time has come, one OHL message each, while the endpoint has room
        while let Some(m) = x
            .lanes
            .take(self.now, ep.send_room(), ep.send_room() == EP_WORDS)
        {
            ep.send(MSG_IN, &m);
        }
        let mut f = [0u32; FRAME_WORDS];
        ep.next_frame(&mut f);
        drop(ep);
        x.acks.prepared(&f);
        x.tx = f.iter().flat_map(|&w| host_tx_halves(w)).collect();
    }

    // TRLC-LINKS: REQ-FW-010
    fn frame_received(&mut self, d: usize, at: Ps) {
        let x = &mut self.dsps[d];
        let Some(k) = x.find_frame() else {
            x.drop_unframed();
            return;
        };
        if marker_in(&x.rx, k) {
            x.torn += 1;
        }
        if k != 0 {
            x.shifts += 1;
            note_bad(&mut self.notes, 8, || {
                format!(
                    "DSP {} frame stream shifted by {} halfwords at {} ps",
                    d + 1,
                    k,
                    at
                )
            });
        }
        if !x.locked {
            x.first_k = Some(k);
        }
        x.locked = true;
        let f = frame_at(&x.rx, k);
        x.count_progress(f[2] >> 16, at);
        x.acks.acknowledged(&f, at);
        x.rx.drain(..k + RX_FRAME);
        self.deliver(d, &f, at);
    }

    /// A valid frame from DSP `d` to the host endpoint, and the messages it completed.
    // TRLC-LINKS: REQ-FW-010
    fn deliver(&mut self, d: usize, f: &[u32; FRAME_WORDS], at: Ps) {
        let ohl = self.dsps[d].ohl.clone();
        let mut ep = ohl.lock().unwrap();
        if matches!(ep.on_frame(f), Rx::Invalid) {
            note_bad(&mut self.notes, 4, || {
                format!("DSP {} invalid frame: {:08x} {:08x}", d + 1, f[0], f[1])
            });
        }
        let mut buf = vec![0u32; ohl::MAX_MESSAGE];
        while let Some((ty, len)) = ep.recv(&mut buf) {
            self.received(d, at, (ty, &buf[..len]));
        }
    }

    /// One OHL message from DSP `d`: ours are logged, faults noted.
    // TRLC-LINKS: REQ-FW-010
    fn received(&mut self, d: usize, at: Ps, (ty, words): (u16, &[u32])) {
        if ty == MSG_OUT {
            self.log.push(Logged {
                at,
                dsp: d,
                words: words.to_vec(),
            });
        } else if ty == 0x8004 {
            self.notes.push(format!(
                "DSP {} fault message {:x?}",
                d + 1,
                &words[..words.len().min(4)]
            ));
        }
    }

    // TRLC-LINKS: REQ-FW-050, REQ-FW-010
    fn step(&mut self, d: usize, io: &mut Io<'_>) {
        let at = self.dsps[d].next;
        if self.dsps[d].restarts.front().is_some_and(|t| *t <= at) {
            self.dsps[d].restart(at + RESET_LOW);
            io.drive(cs_port(d), at, Some(true));
            io.drive(reset_port(d), at, Some(false));
            return;
        }
        match self.dsps[d].phase.clone() {
            Phase::Reset(until) => self.step_reset(d, (at, until), io),
            Phase::Select(_) => {
                io.drive(cs_port(d), at, Some(false));
                self.dsps[d].phase = Phase::Boot;
                self.dsps[d].next = at + 2 * PS_PER_US;
            }
            Phase::Boot => self.step_boot(d, at, io),
            Phase::WaitReady => self.step_wait_ready(d, at),
            Phase::Link => self.step_link(d, at, io),
        }
    }

    // TRLC-LINKS: REQ-FW-050
    fn step_reset(&mut self, d: usize, (at, until): (Ps, Ps), io: &mut Io<'_>) {
        if at == 0 {
            io.drive(cs_port(d), 0, Some(true));
            io.drive(reset_port(d), 0, Some(false));
            self.dsps[d].next = until;
        } else {
            io.drive(reset_port(d), at, Some(true));
            self.dsps[d].phase = Phase::Select(at + 10_000 * PS_PER_US);
            self.dsps[d].next = at + 10_000 * PS_PER_US;
        }
    }

    // TRLC-LINKS: REQ-FW-050
    fn step_boot(&mut self, d: usize, at: Ps, io: &mut Io<'_>) {
        let (wait, fr) = self.dsps[d].boot.pop_front().unwrap();
        let _ = wait;
        io.call(
            spi_port(d),
            at,
            &Request::SpiExchange {
                mosi: fr as u32,
                bits: 16,
                mode: SpiMode {
                    hz: 17_000_000,
                    ..MODE3
                },
            },
        );
        let nxt = match self.dsps[d].boot.front() {
            Some((w, _)) => at + self.boot_period + *w as Ps * PS_PER_US,
            None => {
                self.dsps[d].phase = Phase::WaitReady;
                self.dsps[d].boot_done_at = Some(at);
                at + 50 * PS_PER_US
            }
        };
        self.dsps[d].next = nxt;
    }

    // TRLC-LINKS: REQ-FW-050
    fn step_wait_ready(&mut self, d: usize, at: Ps) {
        // the application's high-then-low, as the BSP host waits for it
        // (helixlt-bsp wait_application_ready): the line may read low from the boot
        // before the application drives it
        if self.dsps[d].ready && self.dsps[d].seen_high {
            self.dsps[d].phase = Phase::Link;
            self.dsps[d].ready_at = Some(at);
            self.next_frame(d);
            // 1 ms before the first frame: lets the DSP settle after its PLL change
            // (docs/open-questions.md "Ready line at start-up");
            // no earlier than the fixed link start
            self.dsps[d].next = (at + 1_000 * PS_PER_US).max(self.link_start);
        } else {
            self.dsps[d].next = at + 100 * PS_PER_US;
        }
    }

    // TRLC-LINKS: REQ-FW-010
    fn step_link(&mut self, d: usize, at: Ps, io: &mut Io<'_>) {
        let h = self.dsps[d].next_half(at);
        let r = io.call(
            spi_port(d),
            at,
            &Request::SpiExchange {
                mosi: h as u32,
                bits: 16,
                mode: MODE3,
            },
        );
        let w = match r {
            Response::Word(w) => w as u16,
            _ => 0xFFFF,
        };
        let x = &mut self.dsps[d];
        x.rx.push(w);
        if x.rx.len() >= RX_FRAME {
            self.frame_received(d, at);
        }
        if self.dsps[d].tx_pos == RX_FRAME {
            self.next_frame(d);
        }
        self.dsps[d].next = at + self.run_period;
    }

    /// The ready lines: low = ready; a driven high level after reset release means the
    /// application owns the line.
    // TRLC-LINKS: REQ-FW-050
    fn on_signal(&mut self, port: Port, sig: &Signal) {
        let Some(d) = (0..self.dsps.len()).find(|&d| port == ready_port(d)) else {
            return;
        };
        let low = matches!(sig, Signal::Level(Some(false)) | Signal::Weak(false));
        let high = matches!(sig, Signal::Level(Some(true)) | Signal::Weak(true));
        let x = &mut self.dsps[d];
        x.ready = low;
        if high && !matches!(x.phase, Phase::Reset(_)) {
            x.seen_high = true;
        }
    }
}

impl Chip for HostStub {
    // TRLC-LINKS: REQ-FW-050, REQ-FW-010
    fn name(&self) -> &str {
        "hoststub"
    }
    // TRLC-LINKS: REQ-FW-050, REQ-FW-010
    fn now(&self) -> Ps {
        self.now
    }
    // TRLC-LINKS: REQ-FW-050, REQ-FW-010
    fn run(&mut self, until: Ps, io: &mut Io<'_>) {
        while let Some((d, t)) = self
            .dsps
            .iter()
            .enumerate()
            .map(|(i, x)| (i, x.next))
            .min_by_key(|&(_, t)| t)
        {
            if t > until {
                break;
            }
            self.now = t;
            self.step(d, io);
        }
        self.now = until;
    }
    // TRLC-LINKS: REQ-FW-050, REQ-FW-010
    fn next_event(&self) -> Option<Ps> {
        self.dsps.iter().map(|x| x.next).min()
    }
    // TRLC-LINKS: REQ-FW-050, REQ-FW-010
    fn input(&mut self, SignalIn { port, sig, .. }: SignalIn<'_>, _io: &mut Io<'_>) {
        self.on_signal(port, sig)
    }
    // TRLC-LINKS: REQ-FW-050, REQ-FW-010
    fn port_by_name(&self, _name: &str) -> Option<Port> {
        None
    }
    board::impl_chip_any!();
}

/// Host end of the I2S0 USB-audio link (spec 05 §3) for tests: answers every DSP -> host
/// frame with the same samples (a USB loopback: what the DSP records comes back as playback),
/// the spec 05 §3.3 slot-0 marker cleared.
#[derive(Clone)]
// ENGMODEL-LINKS: IF-FW-USB-AUDIO, DO-FW-USB-STREAM
pub struct UsbLoop {
    now: Ps,
    pub frames: u64,
    pub marked: u64,
}

impl UsbLoop {
    // TRLC-LINKS: REQ-FW-006
    pub fn new() -> UsbLoop {
        UsbLoop {
            now: 0,
            frames: 0,
            marked: 0,
        }
    }
}

impl Chip for UsbLoop {
    // TRLC-LINKS: REQ-FW-006
    fn name(&self) -> &str {
        "usbloop"
    }
    // TRLC-LINKS: REQ-FW-006
    fn now(&self) -> Ps {
        self.now
    }
    // TRLC-LINKS: REQ-FW-006
    fn run(&mut self, until: Ps, _io: &mut Io<'_>) {
        self.now = until;
    }
    // TRLC-LINKS: REQ-FW-006
    fn next_event(&self) -> Option<Ps> {
        None
    }
    // TRLC-LINKS: REQ-FW-006
    fn input(&mut self, SignalIn { port, sig, .. }: SignalIn<'_>, _io: &mut Io<'_>) {
        self.on_signal(port, sig)
    }
    // TRLC-LINKS: REQ-FW-006
    fn call(&mut self, CallIn { req, .. }: CallIn<'_>, _io: &mut Io<'_>) -> Response {
        self.on_request(req)
    }
    board::impl_chip_any!();
}

impl UsbLoop {
    /// No signals: the loop has no pins.
    // TRLC-LINKS: REQ-FW-006
    fn on_signal(&mut self, _port: Port, _sig: &Signal) {}

    /// A DSP -> host frame, answered with the same samples, the slot-0 marker cleared.
    // TRLC-LINKS: REQ-FW-006
    fn on_request(&mut self, req: &Request) -> Response {
        let Request::AudioFrame(f) = req else {
            return Response::None;
        };
        self.frames += 1;
        if f.slots.first().is_some_and(|w| w & 1 == 1) {
            self.marked += 1;
        }
        let mut h = f.clone();
        for w in h.slots.iter_mut() {
            *w &= !1;
        }
        Response::Audio(h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The operations in the order in which they go out, one resource message at a time.
    // TRLC-LINKS: REQ-FW-219
    fn sent(ops: &[u32], ends: &[bool]) -> Vec<u32> {
        let mut lanes = Lanes::default();
        for op in ops {
            lanes.put(0, vec![op << 24, 0, 0]);
        }
        let next = |empty: &bool| Some(lanes.take(0, 100, *empty)?[0] >> 24);
        ends.iter().filter_map(next).collect()
    }

    #[test]
    // TRLC-LINKS: REQ-FW-219
    fn a_note_passes_a_module_and_a_graph_does_not() {
        let (begin, data, graph) = (p::OP_RES_BEGIN, p::OP_RES_DATA, p::OP_GRAPH_BEGIN);
        let note = p::OP_NOTE_ON;
        assert_eq!(sent(&[begin, data, note], &[true; 3]), [note, begin, data]);
        let all = [begin, data, graph, note];
        assert_eq!(sent(&all, &[true; 4]), all);
        // while the endpoint holds a piece, only what is for the sounds goes out
        assert_eq!(sent(&[note, begin, data], &[false; 3]), [note]);
        // what was sent before the module acts before it
        assert_eq!(sent(&[note, begin], &[true; 2]), [note, begin]);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-010
    fn a_message_waits_for_its_time_and_for_room() {
        let mut lanes = Lanes::default();
        lanes.put(5, vec![p::OP_NOTE_ON << 24, 0, 0]);
        assert!(lanes.take(4, 100, true).is_none());
        assert!(lanes.take(5, 3, true).is_none());
        assert_eq!(lanes.len(), 1);
        assert!(lanes.take(5, 4, true).is_some());
    }
}
