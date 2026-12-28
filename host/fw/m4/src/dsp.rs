// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The start of the DSPs from eMMC record 2 (spec 03 §3, spec 09 §2.1), and the two run-time
//! links: the SDK's OHL link protocol (`helixlt_bsp::ohl`) carries the messages of the engine
//! (`ohfw_app::engine::wire`, `docs/dsp-protocol.md`), one in each OHL message.
//!
//! Each link has two halves (SDK `host::dsp::split_link`): the service interrupt moves frames
//! ([`service_isr`]), and the main loop does the rest (assembly, CRC, OHL, watchdog).
use crate::{log, storage};
use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::RefCell;
use core::mem::MaybeUninit;
use cortex_m::interrupt::{self, Mutex};
use helixlt_bsp::emmc_map::{partition, PartitionHeader, SECTOR};
use helixlt_bsp::host::dsp::{
    self, split_link, Attach, BootClock, Dsp, Event, LinkIsr, LinkMain, LinkShared, Tag3Order,
};
use lpc43xx_hal::gpdma::Gpdma;
use lpc43xx_hal::ssp;
use ohfw_app::engine::boot::{self, Piece};
use ohfw_app::engine::wire::{self, Msg};

/// OHL message types of the engine's messages (docs/dsp-protocol.md §1).
const TO_DSP: u16 = 0x0100;
const FROM_DSP: u16 = 0x8100;
/// Received frames processed for a link in one pass; the rest waits in the 8-frame ring, which
/// fills in 3.2 ms at 20.4 MHz.
const FRAMES: usize = 4;
/// Reports taken from a link in one pass, and kept for the application at most.
const REPORTS: usize = 16;
const MAX_KEPT: usize = 256;
/// Words of the longest report.
const REPORT_WORDS: usize = 256;
/// Partition magic of the engine's image, and the size of an empty one.
const RECORD_MAGIC: u32 = 0x5611_2603;
const EMPTY_RECORD: u32 = 64;

/// Frames of a link on their way without an answer: an answer takes about 7 ms, and a frame
/// 0.4 ms. The DSP takes no more than 8.
const KEPT_FRAMES: usize = 8;

/// Frames written ahead for the DMA. Every one makes an answer 0.4 ms older; with fewer, a pass
/// of the main loop that takes long lets frames go out twice.
const FRAMES_AHEAD: usize = 6;

/// The main loop's half of a link: endpoint buffers of 1280 words out, enough for the frames of
/// one pass, and 1024 in. Both live in local SRAM bank 2, built in place.
type Main = LinkMain<1280, 1024, { dsp::RX_FRAMES }, FRAMES_AHEAD, KEPT_FRAMES>;
type Shared = LinkShared<{ dsp::RX_FRAMES }, FRAMES_AHEAD>;
type Isr = LinkIsr<{ dsp::RX_FRAMES }, FRAMES_AHEAD>;
#[link_section = ".bank2"]
static mut MAIN_1: MaybeUninit<Main> = MaybeUninit::uninit();
#[link_section = ".bank2"]
static mut MAIN_2: MaybeUninit<Main> = MaybeUninit::uninit();
static SHARED_1: Shared = Shared::new();
static SHARED_2: Shared = Shared::new();

/// The interrupt's halves and the DMA.
struct Isrs(RefCell<Option<(Gpdma, [Isr; 2])>>);
// SAFETY: one core; every access is inside `interrupt::free`.
unsafe impl Send for Isrs {}
static ISRS: Mutex<Isrs> = Mutex::new(Isrs(RefCell::new(None)));

/// The interrupt's share: two frame copies, no CRC.
// TRLC-LINKS: REQ-FW-010, REQ-FW-052
// ENGMODEL-LINKS: IF-FW-DSP-LINK
pub fn service_isr() {
    interrupt::free(|cs| {
        if let Some((dma, isrs)) = ISRS.borrow(cs).0.borrow_mut().as_mut() {
            isrs.iter_mut().for_each(|l| l.service(dma));
        }
    });
}

/// A report of a DSP: its id and payload.
type Report = (u32, Vec<u32>);

/// Whether a DSP runs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Run {
    Up,
    /// It has just stopped.
    Stopped,
    /// The application knows that it has stopped; it has to be started again.
    Down,
}

struct Link {
    dsp: Dsp,
    link: &'static mut Main,
    reports: Vec<Report>,
    /// Reports dropped because too many waited.
    dropped: u32,
    dma_errors: u32,
    /// Reports are left in the link's buffer from the last pass.
    more: bool,
    run: Run,
    /// Changes of the link's state for the log.
    changes: Vec<Event>,
}

/// Both DSPs while they run.
pub struct Dsps {
    links: [Link; 2],
    image: Rc<Image>,
    /// A message on its way in or out.
    buf: Vec<u32>,
}

/// The stream words of the engine's image. They stay in memory for a DSP that stops.
pub type Image = Vec<u32>;

/// Bytes of the image read in one pass of the main loop.
const PIECE: usize = 16 * SECTOR;

/// The engine's image on its way from its partition.
pub struct Reader {
    /// The next sector.
    at: u32,
    image: boot::Image,
}

impl Reader {
    // TRLC-LINKS: REQ-FW-050, REQ-FW-378
    // ENGMODEL-LINKS: DO-FW-ENGINE-IMAGE
    pub fn open() -> Option<Reader> {
        let p = partition(2)?;
        let mut sec = [0u8; SECTOR];
        storage::read(p.header, &mut sec).ok()?;
        let h = PartitionHeader::parse(&sec);
        let fits = h.size > EMPTY_RECORD && h.size as usize <= p.capacity as usize * SECTOR;
        if h.magic != RECORD_MAGIC || !fits {
            log!("record 2: no engine image (size {})", h.size);
            return None;
        }
        Some(Reader {
            at: p.data,
            image: boot::Image::new(h.size as usize, h.crc32),
        })
    }

    /// Read a piece. `None` when it cannot be read.
    // TRLC-LINKS: REQ-FW-050, REQ-FW-303
    pub fn read(&mut self) -> Option<Piece> {
        let mut b = alloc::vec![0u8; PIECE.min(self.image.left().next_multiple_of(SECTOR))];
        storage::read(self.at, &mut b).ok()?;
        self.at += (b.len() / SECTOR) as u32;
        Some(self.image.take(&b))
    }
}

/// The DSPs by their numbers in the application.
const DSPS: [Dsp; 2] = [Dsp::One, Dsp::Two];

/// How long the interrupt may take to stop the DMA of a link, µs: two of its periods.
const DRAIN_US: u32 = 250;

/// The first start holds a DSP in reset for longer.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Reset {
    PowerOn,
    Again,
}

/// Hold both DSPs in reset.
// TRLC-LINKS: REQ-FW-050, REQ-FW-370
pub fn hold() {
    DSPS.into_iter().for_each(dsp::hold);
}

/// Hold one DSP in reset.
// TRLC-LINKS: REQ-FW-370
pub fn hold_one(dsp: usize) {
    dsp::hold(DSPS[dsp]);
}

/// Load the engine into a DSP whose link rests, and wait until it says that it runs, 2 s at
/// most. `between` is called about every ms meanwhile.
// TRLC-LINKS: REQ-FW-050, REQ-FW-052, REQ-FW-303
// ENGMODEL-LINKS: DO-FW-ENGINE-IMAGE
pub fn boot(
    clock: BootClock,
    (dsp, reset, image): (usize, Reset, &Image),
    between: &mut dyn FnMut(),
) -> Result<(), dsp::BootError> {
    let BootClock { timer, pclk } = clock;
    timer.wait_us(DRAIN_US);
    let image = dsp::BootImage {
        stream: image,
        cold: reset == Reset::PowerOn,
        tag3: Tag3Order::AsStored,
        app_ready_us: Some(2_000_000),
    };
    let one = dsp::OneDsp {
        dsp: DSPS[dsp],
        idle: between,
    };
    dsp::boot_one(clock, image, one)?;
    // A DSP listens ~95 µs after it says that it is ready (simulator); a clock before that
    // starts it 16 bits off.
    timer.wait_us(2_000);
    set_test_rate(DSPS[dsp], pclk);
    Ok(())
}

/// Another bit rate than spec 03 §2.1's, for tests of the link (OHFW_DSP_LINK_HZ at build).
// TRLC-LINKS: REQ-FW-010
fn set_test_rate(dsp: Dsp, pclk: u32) {
    let hz = option_env!("OHFW_DSP_LINK_HZ").and_then(|v| v.parse::<u32>().ok());
    let Some(hz) = hz else { return };
    let ssp = match dsp {
        Dsp::One => ssp::Ssp::ssp0(),
        Dsp::Two => ssp::Ssp::ssp1(),
    };
    ssp.configure(16, ssp::MODE_3, ssp::Rate::spec03(pclk, hz));
    log!("dsp link at {hz} Hz (diagnostic)");
}

impl Link {
    // TRLC-LINKS: REQ-FW-010
    fn new((dsp, link): (Dsp, &'static mut Main)) -> Self {
        Link {
            dsp,
            link,
            reports: Vec::new(),
            dropped: 0,
            dma_errors: 0,
            more: false,
            run: Run::Up,
            changes: Vec::new(),
        }
    }

    /// Process some of the frames that have come, one at least: the watchdog and the keepalive
    /// run in it. A protocol event ends the batch.
    // TRLC-LINKS: REQ-FW-010, REQ-FW-052
    fn process(&mut self, now_us: u32) {
        for n in 0..FRAMES {
            if n > 0 && self.link.pending() == 0 {
                break;
            }
            let e = self.link.process(now_us);
            if e != Event::None {
                return self.event(e);
            }
        }
    }

    /// The main loop's share.
    // TRLC-LINKS: REQ-FW-010, REQ-FW-052
    fn receive(&mut self, (now_us, buf): (u32, &mut [u32])) {
        if self.run == Run::Up {
            self.process(now_us);
        }
        if self.more {
            self.take(buf);
        }
    }

    // TRLC-LINKS: REQ-FW-010, REQ-FW-052
    // ENGMODEL-LINKS: TR-LINK-WATCHDOG, EVT-DSP-WATCHDOG, STATE-LINK-DEAD
    fn event(&mut self, e: Event) {
        match e {
            Event::Message => self.more = true,
            Event::DmaError => self.dma_errors += 1,
            Event::NeedsBoot | Event::Fault { .. } => {
                self.stop();
                self.changes.push(e);
            }
            _ => self.changes.push(e),
        }
    }

    /// The DSP has to be started again: until then its link rests, and it is held in reset. It would play what
    /// stands in its buffers, and drive its pins.
    // TRLC-LINKS: REQ-FW-052, REQ-FW-295, REQ-FW-370
    fn stop(&mut self) {
        self.link.stop();
        dsp::hold(self.dsp);
        self.run = Run::Stopped;
    }

    /// Take the reports out of the link's buffer.
    // TRLC-LINKS: REQ-FW-010
    // ENGMODEL-LINKS: DO-FW-LINK-MESSAGE
    fn take(&mut self, buf: &mut [u32]) {
        for _ in 0..REPORTS {
            let Some((ty, n)) = self.link.recv(buf) else {
                self.more = false;
                return;
            };
            let report = wire::unframe(buf, n);
            let Some((id, payload)) = report.filter(|_| ty == FROM_DSP) else {
                continue;
            };
            if self.reports.len() >= MAX_KEPT {
                self.dropped = self.dropped.wrapping_add(1);
                continue;
            }
            self.reports.push((id, payload.to_vec()));
        }
    }
}

impl Dsps {
    /// The links of two DSPs that have just been started.
    // TRLC-LINKS: REQ-FW-050, REQ-FW-051
    // ENGMODEL-LINKS: TR-LINK-START, STATE-LINK-UP
    pub fn new(now_us: u32, image: Rc<Image>) -> Self {
        let dma = Gpdma::new();
        let at = |dsp| Attach {
            dsp,
            dma: &dma,
            now_us,
        };
        // SAFETY: called once, after the first start; each place is used by its link alone.
        let ((i1, m1), (i2, m2)) = unsafe {
            (
                split_link(&SHARED_1, &mut *(&raw mut MAIN_1), at(Dsp::One)),
                split_link(&SHARED_2, &mut *(&raw mut MAIN_2), at(Dsp::Two)),
            )
        };
        interrupt::free(|cs| *ISRS.borrow(cs).0.borrow_mut() = Some((dma, [i1, i2])));
        Dsps {
            links: [Link::new((Dsp::One, m1)), Link::new((Dsp::Two, m2))],
            image,
            buf: alloc::vec![0; REPORT_WORDS],
        }
    }

    // TRLC-LINKS: REQ-FW-052
    pub fn image(&self) -> Rc<Image> {
        self.image.clone()
    }

    /// The main loop's share for both links.
    // TRLC-LINKS: REQ-FW-010
    pub fn receive(&mut self, now_us: u32) {
        for l in &mut self.links {
            l.receive((now_us, &mut self.buf));
        }
    }

    // TRLC-LINKS: REQ-FW-010
    pub fn take_reports(&mut self, dsp: usize) -> Vec<Report> {
        core::mem::take(&mut self.links[dsp].reports)
    }

    /// Hand a message to the link of a DSP; false when there is no room for it now.
    // TRLC-LINKS: REQ-FW-010
    // ENGMODEL-LINKS: IF-FW-DSP-LINK, DO-FW-LINK-MESSAGE
    pub fn send(&mut self, dsp: usize, m: &Msg) -> bool {
        let n = m.operands.len() as u32 & 0xFF_FFFF;
        let l = &mut self.links[dsp];
        let mut words: Vec<u32> = Vec::with_capacity(2 + m.operands.len());
        words.extend([(m.op as u32) << 24 | n, m.target]);
        words.extend_from_slice(&m.operands);
        l.run == Run::Up && l.link.send(TO_DSP, &words)
    }

    /// Whether a DSP has stopped: true once for each stop.
    // TRLC-LINKS: REQ-FW-052
    pub fn take_stop(&mut self, dsp: usize) -> bool {
        let l = &mut self.links[dsp];
        let new = l.run == Run::Stopped;
        if new {
            l.run = Run::Down;
        }
        new
    }

    /// Whether a DSP has to be started again.
    // TRLC-LINKS: REQ-FW-052
    pub fn is_down(&self, dsp: usize) -> bool {
        self.links[dsp].run == Run::Down
    }

    /// Give up a DSP whose link still answers.
    // TRLC-LINKS: REQ-FW-295
    pub fn give_up(&mut self, dsp: usize) {
        self.links[dsp].stop();
    }

    /// The link of a DSP that has been started again.
    // TRLC-LINKS: REQ-FW-052
    // ENGMODEL-LINKS: TR-LINK-START, STATE-LINK-UP
    pub fn restarted(&mut self, dsp: usize, now_us: u32) {
        let l = &mut self.links[dsp];
        l.link.restart_after_boot(now_us);
        l.run = Run::Up;
        l.reports.clear();
    }

    /// Changes of a link's state, with its counters when the DSP stopped.
    // TRLC-LINKS: REQ-FW-024, REQ-FW-052
    pub fn log_changes(&mut self, dsp: usize) {
        for e in core::mem::take(&mut self.links[dsp].changes) {
            log!("dsp {} link {e:?}", dsp + 1);
            if e == Event::NeedsBoot {
                self.log_link(dsp);
            }
        }
    }

    // TRLC-LINKS: REQ-FW-024, REQ-FW-010
    pub fn log_status(&self) {
        (0..2).for_each(|dsp| self.log_link(dsp));
    }

    // TRLC-LINKS: REQ-FW-024, REQ-FW-010
    fn log_link(&self, dsp: usize) {
        let l = &self.links[dsp];
        let (o, t) = (&l.link.ohl.stats, l.link.stats());
        log!(
            "dsp {} ohl rx={} invalid={} lost={} accepted={} dup={} retx={} tx={} repeats={} restarts={} | buffers={} overruns={} realigns={} tx_late={} rx_ring_full={} tx_repeats={} dma_errors={} rx_dropped={}",
            dsp + 1, o.frames_rx, o.invalid, o.lost, o.accepted, o.duplicates, o.retransmits,
            o.frames_tx, o.repeats, o.restarts, t.rx_buffers, t.rx_overruns, t.realigns,
            t.tx_late, t.rx_ring_full, t.tx_repeats, l.dma_errors, l.dropped,
        );
    }
}
