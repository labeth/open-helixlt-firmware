// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Rescue image, Cortex-M4 (docs/rescue-image.md): starts the vendor firmware of record 1 after
//! a reset through the watchdog, and otherwise serves updates and read-only diagnostics over
//! USB. The decisions are in `ohfw_rescue`; this program adds the register access.
#![no_std]
#![no_main]

extern crate alloc;

mod card;
mod diagnostics;
mod entry;
mod hw;
mod vendor;
mod wdt;

use alloc::vec::Vec;
use card::Card;
use core::sync::atomic::{AtomicU32, Ordering};
use cortex_m_rt::exception;
use diagnostics::{Found, State};
use embedded_alloc::LlffHeap as Heap;
use helixlt_bsp::host::switches::HostSwitches;
use lpc43xx_hal::reset;
use lpc43xx_hal::timer::MicroTimer;
use ohfw_rescue::config::{self, Config};
use ohfw_rescue::diag::{entry as at, Op, Status};
use ohfw_rescue::exit::{Action, Supervisor, Tick};
use ohfw_rescue::link::{self, TRANSFER_MAX};
use ohfw_rescue::server::{Server, Unit, HEAP_AT};
use ohfw_rescue::start::{on_fault, step1, OnFault, Phase, Signs, Start, StartHw};
use ohfw_rescue::vendor::VendorError;
use ohfw_update::sector::SectorStore;
use ohfw_update::Service;

#[global_allocator]
static HEAP: Heap = Heap::empty();

/// Filled in at packaging (`ohfw_rescue::config`); found by its symbol.
#[no_mangle]
#[used]
static RESCUE_CONFIG: [u8; config::LEN] = [0; config::LEN];

/// [`Phase`], for the fault handlers. Zero is the start.
static PHASE: AtomicU32 = AtomicU32::new(Phase::Start as u32);

const TICK_MS: u32 = 10;
/// Milliseconds of the service. It stands still while interrupts are masked, and then the
/// watchdog is not fed any more.
static NOW: AtomicU32 = AtomicU32::new(0);

// TRLC-LINKS: REQ-FW-041
fn now() -> u32 {
    NOW.load(Ordering::Relaxed)
}

// TRLC-LINKS: REQ-FW-040
fn config() -> Option<Config> {
    // SAFETY: a plain read; volatile because packaging changes the bytes behind the compiler.
    Config::parse(&unsafe { (&raw const RESCUE_CONFIG).read_volatile() })
}

/// Every fault and panic ends here.
// TRLC-LINKS: REQ-FW-040, REQ-FW-045
fn failed() -> ! {
    cortex_m::interrupt::disable();
    let phase = if PHASE.load(Ordering::Relaxed) == Phase::Start as u32 {
        Phase::Start
    } else {
        Phase::Service
    };
    match on_fault(phase) {
        OnFault::MarkerWatchdogReset => {
            wdt::set_marker();
            reset::chip_reset()
        }
        OnFault::ClearSignsCoreReset => {
            wdt::clear_signs();
            lpc43xx_hal::reg::wr(hw::rgu().reset_ctrl0(), hw::CORE_RST);
            loop {
                cortex_m::asm::nop();
            }
        }
    }
}

// TRLC-LINKS: REQ-FW-045
#[exception]
unsafe fn HardFault(_: &cortex_m_rt::ExceptionFrame) -> ! {
    failed()
}

// TRLC-LINKS: REQ-FW-045
#[exception]
unsafe fn DefaultHandler(_: i16) {
    failed()
}

// TRLC-LINKS: REQ-FW-045
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    failed()
}

// TRLC-LINKS: REQ-FW-040
#[exception]
fn SysTick() {
    NOW.store(
        NOW.load(Ordering::Relaxed).wrapping_add(TICK_MS),
        Ordering::Relaxed,
    );
}

/// Step 1 on the unit.
#[derive(Default)]
struct Start1 {
    loaded: Option<vendor::Loaded>,
}

impl StartHw for Start1 {
    // TRLC-LINKS: REQ-FW-040
    fn signs(&mut self) -> Signs {
        wdt::signs()
    }
    // TRLC-LINKS: REQ-FW-040
    fn clear_signs(&mut self) -> Signs {
        wdt::clear_signs();
        wdt::signs()
    }
    // TRLC-LINKS: REQ-FW-040
    fn load_vendor(&mut self) -> Result<(), VendorError> {
        self.loaded = Some(vendor::load()?);
        Ok(())
    }
}

// TRLC-LINKS: REQ-FW-040
// ENGMODEL-LINKS: EVT-FORCED-START
#[cortex_m_rt::entry]
fn main() -> ! {
    entry::clear();
    hw::take_m0();
    entry::interrupts();
    wdt::clock();
    entry::put(at::WDMOD, wdt::mode());
    for (k, w) in (at::WDTC..).zip(wdt::counts()) {
        entry::put(k, w);
    }
    for (k, w) in (at::MARKER..).zip(wdt::marker()) {
        entry::put(k, w);
    }
    let signs = wdt::signs();
    let mut start = Start1::default();
    let no_vendor = match (step1(&mut start), &start.loaded) {
        (Start::Vendor, Some(l)) => vendor::run(l),
        (Start::Service(why), _) => why,
        (Start::Vendor, None) => None,
    };
    wdt::start();
    PHASE.store(Phase::Service as u32, Ordering::Relaxed);
    serve(Found { signs, no_vendor })
}

/// The unit around the server: the card, the shared buffers and the diagnostics.
struct Board {
    store: SectorStore<Card>,
    state: State,
}

impl Unit for Board {
    type Store = SectorStore<Card>;

    // TRLC-LINKS: REQ-FW-041
    fn begin(&mut self) {
        self.store.dev.begin();
    }

    // TRLC-LINKS: REQ-FW-041
    fn store(&mut self) -> &mut Self::Store {
        &mut self.store
    }

    // TRLC-LINKS: REQ-FW-041
    fn take(&mut self, to: &mut [u8]) {
        let n = to.len().min(TRANSFER_MAX);
        // SAFETY: the receive buffer is TRANSFER_MAX bytes of shared SRAM that belongs to this
        // core until the packet is released (ohfw_rescue::link).
        unsafe { core::ptr::copy_nonoverlapping(link::RX as *const u8, to.as_mut_ptr(), n) }
    }

    // TRLC-LINKS: REQ-FW-041
    fn put(&mut self, transfer: &[u8]) {
        let n = transfer.len().min(TRANSFER_MAX);
        // SAFETY: as in `take`; the send buffer is this core's while the slot is free.
        unsafe { core::ptr::copy_nonoverlapping(transfer.as_ptr(), link::TX as *mut u8, n) }
    }

    // TRLC-LINKS: REQ-FW-041
    fn answer(&mut self, op: Op, service: &mut Service, out: &mut Vec<u8>) -> Status {
        self.state.answer(op, (service, &mut self.store), out)
    }
}

/// Steps 2 to 7: the service, until the unit leaves for the vendor firmware.
// TRLC-LINKS: REQ-FW-040, REQ-FW-041, REQ-FW-045
// ENGMODEL-LINKS: IF-FW-UPDATE-PROTOCOL, FLOW-FW-UPDATE, STATE-UPD-IDLE
fn serve(found: Found) -> ! {
    let clock = hw::take_core_clock();
    hw::protect();
    hw::snapshot();
    // SAFETY: called once, before the first allocation; the range is outside every section and
    // the marker (memory.x).
    unsafe { HEAP.init(HEAP_AT.start, HEAP_AT.end - HEAP_AT.start) };
    let timer = hw::pins().then(|| MicroTimer::timer0(clock.hz));
    hw::start_tick(clock.hz / 1000 * TICK_MS);
    hw::start_m0(clock.hz);

    let link = hw::shared();
    let mut supervisor = Supervisor::new(found.no_vendor.is_none());
    let mut server = Server::new();
    let mut board = Board {
        store: SectorStore::new(Card::default()),
        state: State {
            found,
            clock,
            now: 0,
            m0_starts: 1,
        },
    };
    let mut scanned = 0;
    loop {
        wdt::feed();
        hw::take_m0_event();
        let now = now();
        board.state.now = now;
        server.turn(link, &mut board, now);
        if server.ended(link, now) {
            hw::leave(board.store.dev.marker_wanted());
        }
        let switches = timer
            .as_ref()
            .filter(|_| now != scanned)
            .map(HostSwitches::scan);
        scanned = now;
        let action = supervisor.tick(&Tick {
            now,
            accepted: server.accepted(),
            transfers: server.transfers(),
            switches,
            beat: link.heartbeat(),
            stay: server.dev.service.must_stay(),
        });
        match action {
            Action::Stay => {}
            Action::Exit(_) => hw::leave(board.store.dev.marker_wanted()),
            Action::RestartM0 => {
                hw::start_m0(clock.hz);
                board.state.m0_starts = board.state.m0_starts.saturating_add(1);
            }
        }
        // the tick and the M0's event end the wait
        cortex_m::asm::wfe();
    }
}
