// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! 100 µs service interrupt (SysTick) for the two byte-paced UARTs whose 16-byte receive
//! FIFOs would overflow during a screen redraw: the panel link (a READY message is 17 bytes,
//! spec 06 §4.1; BSP `host::panel` asks for a poll at least every 100 µs while a message
//! arrives) and MIDI DIN (the BSP's UART interrupts fill and drain `host::midi::MidiPort`).
//!
//! The main loop reaches the panel link only inside a critical section.
use core::cell::RefCell;
use core::sync::atomic::{AtomicU32, Ordering};
use cortex_m::interrupt::{self, Mutex};
use cortex_m::peripheral::syst::SystClkSource;
use cortex_m_rt::exception;
use helixlt_bsp::host::midi::MidiPort;
use helixlt_bsp::host::panel::PanelLink;
use helixlt_bsp::panel_link::Message;
use lpc43xx_hal::timer::MicroTimer;

const QUEUE: usize = 32;

pub struct Svc {
    pub link: PanelLink,
    pub timer: MicroTimer,
    pub midi: MidiPort,
    q: [Option<Message>; QUEUE],
    head: usize,
    tail: usize,
    pub dropped: u32,
}

/// Single core: the state is only touched inside `interrupt::free`.
struct Cell(RefCell<Option<Svc>>);
// SAFETY: one core; every access is inside a critical section (interrupts disabled).
unsafe impl Send for Cell {}

static SVC: Mutex<Cell> = Mutex::new(Cell(RefCell::new(None)));

/// Panel messages taken per SysTick pass (work budget). The BSP's receive ring holds 128 bytes
/// (≤ 7 messages of 17 bytes), so this takes every complete message a pass can see; any left
/// over wait for the next pass, 100 µs later.
const PANEL_MSGS_PER_PASS: usize = 8;

/// A SysTick pass may take at most this long (half the 100 µs period): longer passes are
/// counted ([`TICK_OVER`]) and reported by the main loop as `DEADLINE`, so a handler that
/// grows into its period is seen long before it starves the main loop.
pub const TICK_BUDGET_US: u32 = 50;
/// Longest SysTick pass since the last status line (µs), and passes over [`TICK_BUDGET_US`].
pub static TICK_MAX_US: AtomicU32 = AtomicU32::new(0);
pub static TICK_OVER: AtomicU32 = AtomicU32::new(0);

impl Svc {
    /// The service state over the panel link, its timer and the MIDI DIN port.
    // TRLC-LINKS: REQ-FW-060, REQ-FW-061, REQ-FW-062, REQ-FW-078
    pub fn new(link: PanelLink, timer: MicroTimer, midi: MidiPort) -> Self {
        Svc {
            link,
            timer,
            midi,
            q: [None; QUEUE],
            head: 0,
            tail: 0,
            dropped: 0,
        }
    }

    // TRLC-LINKS: REQ-FW-060, REQ-FW-061, REQ-FW-062
    // ENGMODEL-LINKS: IF-FW-PANEL-LINK, DO-FW-PANEL-MESSAGE
    fn service(&mut self) {
        for _ in 0..PANEL_MSGS_PER_PASS {
            let Some(m) = self.link.poll(&self.timer) else {
                break;
            };
            let next = (self.head + 1) % QUEUE;
            if next == self.tail {
                self.dropped += 1;
            } else {
                self.q[self.head] = Some(m);
                self.head = next;
            }
        }
        // the panel and MIDI TX queues drain from the BSP's USART0/UART1 interrupts
        // (helixlt-bsp `uart-irq`, default), so only received panel messages are taken here
    }
}

/// Install the service and start SysTick at 10 kHz (core clock `hz`).
// TRLC-LINKS: REQ-FW-010, REQ-FW-060, REQ-FW-061, REQ-FW-062, REQ-FW-078
pub fn start(svc: Svc, mut syst: cortex_m::peripheral::SYST, hz: u32) {
    interrupt::free(|cs| {
        *SVC.borrow(cs).0.borrow_mut() = Some(svc);
    });
    syst.set_clock_source(SystClkSource::Core);
    syst.set_reload(hz / 10_000 - 1);
    syst.clear_current();
    syst.enable_interrupt();
    syst.enable_counter();
}

/// Run `f` on the service state with interrupts off.
// TRLC-LINKS: REQ-FW-064, REQ-FW-067, REQ-FW-078
pub fn with<R>(f: impl FnOnce(&mut Svc) -> R) -> Option<R> {
    interrupt::free(|cs| SVC.borrow(cs).0.borrow_mut().as_mut().map(f))
}

/// Next received panel message.
// TRLC-LINKS: REQ-FW-060, REQ-FW-061, REQ-FW-062
pub fn next_message() -> Option<Message> {
    with(|s| {
        if s.tail == s.head {
            return None;
        }
        let m = s.q[s.tail].take();
        s.tail = (s.tail + 1) % QUEUE;
        m
    })
    .flatten()
}

/// Simulator test builds only: a SysTick that never returns, to check that a starved main loop
/// ends in a clean watchdog reset (tests/sim/starvation.txt).
#[cfg(feature = "sim-test-hooks")]
pub static STARVE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

#[exception]
// TRLC-LINKS: REQ-FW-010, REQ-FW-060, REQ-FW-061, REQ-FW-062
fn SysTick() {
    #[cfg(feature = "sim-test-hooks")]
    while STARVE.load(Ordering::Relaxed) {
        // a bus access per turn (TIMER0 TC, read-only), as a real handler doing work would make
        // SAFETY: a volatile read of a fixed, always-readable MMIO register; no side effect.
        let _ = unsafe { core::ptr::read_volatile(0x4008_4008 as *const u32) };
    }
    let t = interrupt::free(|cs| {
        SVC.borrow(cs).0.borrow_mut().as_mut().map(|s| {
            let t0 = s.timer.now_us();
            s.service();
            (t0, s.timer.now_us())
        })
    });
    if let Some((t0, now)) = t {
        let _ = now;
        crate::dsp::service_isr();
        let t1 = interrupt::free(|cs| SVC.borrow(cs).0.borrow().as_ref().map(|s| s.timer.now_us()))
            .unwrap_or(now);
        let dt = t1.wrapping_sub(t0);
        TICK_MAX_US.fetch_max(dt, Ordering::Relaxed);
        if dt > TICK_BUDGET_US {
            TICK_OVER.fetch_add(1, Ordering::Relaxed);
        }
    }
}
