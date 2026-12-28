// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The start of the image as both its ways share it: the watchdog from the first instructions, the count
//! of starts that did not finish, the board, and the reset that ends update mode (docs/failed-starts.md).
//!
//! A fault in what is shared leaves no way in, as update mode after a failed start needs it too. The files
//! are listed in that document, and a policy test asks for a run of all hanging images after a change.
use crate::pass::Clock;
use crate::{console, dsp, log};
use alloc::boxed::Box;
use core::sync::atomic::{AtomicBool, Ordering};
use helixlt_bsp::host::Board;
use lpc43xx_hal::pac;
use lpc43xx_hal::timer::MicroTimer;
use lpc43xx_hal::wwdt::Wwdt;
use ohfw_update::starts::{
    has_hung_at_registers, may_reach_registers, Do, Kept, Path, Watch, TRYING,
};

const HEAP_START: usize = 0x2820_0000;
const HEAP_SIZE: usize = 4 << 20;

/// The watchdog's time until a loop runs, µs, of the 5.59 s that it can count (UM10503 rev. 1.7 §37.7.2,
/// p. 1082). The entry below sets the same.
const START_US: u32 = 5_500_000;
/// Its time in a loop, µs: far above the longest pass.
pub const LOOP_US: u32 = 4_000_000;

// The header entry (memory.x), in local SRAM, before memory is touched. It starts the watchdog: the branch
// clock CLK_M4_WWDT runs (UM10503 rev. 1.7, p. 195), the time is set, the flag WDTOF stays for `begin`, and the
// first feed starts the counter with the interrupts off (p. 1079 to 1083). Mode and time reach the counter
// three cycles of its 12 MHz after the write (§37.6), and a feed before that starts nothing. At the slowest,
// 11.76 MHz (errata sheet, below 0 °C), that is 0.26 us, 53 cycles of a core at 204 MHz, its fastest: the loop
// lasts 200 turns of at least 2 cycles, 2 us. It needs registers only, no clock but the core's own. A watchdog
// whose time is protected (WDPROTECT) already runs and is only fed: a write to its time could reset the chip.
core::arch::global_asm!(
    ".section .tramp, \"ax\"",
    ".global ohfw_entry",
    ".thumb_func",
    "ohfw_entry:",
    "mrs r3, primask",
    "cpsid i",
    "ldr r0, =0x40051500",
    "movs r1, #1",
    "str r1, [r0]",
    "ldr r0, =0x40080000",
    "ldr r1, [r0]",
    "tst r1, #0x10",
    "bne 1f",
    "ldr r2, =16500000",
    "str r2, [r0, #4]",
    "and r1, r1, #4",
    "orr r1, r1, #3",
    "str r1, [r0]",
    "movs r2, #200",
    "2:",
    "subs r2, #1",
    "bne 2b",
    "1:",
    "movs r1, #0xAA",
    "str r1, [r0, #8]",
    "movs r1, #0x55",
    "str r1, [r0, #8]",
    "msr primask, r3",
    "ldr r0, =Reset",
    "bx r0",
    ".ltorg",
);

/// What a start has done; a test breaks it after one of these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Step {
    /// The first access to the backup registers.
    Registers = 1,
    Board,
    Display,
    Switches,
    Usb,
    Storage,
    Panel,
    App,
    Library,
    Inputs,
    /// A pass of the main loop.
    Loop,
}

static mut WDT: Option<Wwdt> = None;
static IS_RESCUE: AtomicBool = AtomicBool::new(false);

/// Start the watchdog again with a time of `us`.
// TRLC-LINKS: REQ-FW-381
pub fn watch(us: u32) {
    // SAFETY: main context only.
    unsafe { *(&raw mut WDT) = Some(Wwdt::start(us)) };
}

// TRLC-LINKS: REQ-FW-024
fn wdt() -> Option<&'static Wwdt> {
    // SAFETY: main context only.
    unsafe { (*(&raw const WDT)).as_ref() }
}

/// Feed the watchdog. Never called by an interrupt, or a start that hangs would go on for ever.
// TRLC-LINKS: REQ-FW-045, REQ-FW-381
pub fn feed() {
    if let Some(w) = wdt() {
        w.feed();
    }
}

// TRLC-LINKS: REQ-FW-024
pub fn counter() -> u32 {
    wdt().map_or(0, Wwdt::counter)
}

/// A step is done.
// TRLC-LINKS: REQ-FW-381
pub fn step(s: Step) {
    feed();
    #[cfg(feature = "sim-test-hooks")]
    hook::after(s);
    #[cfg(not(feature = "sim-test-hooks"))]
    let _ = s;
}

/// Simulator test builds only: a word at an address that the simulator keeps over a reset says after which
/// step a start hangs.
#[cfg(feature = "sim-test-hooks")]
mod hook {
    use super::{log, Ordering, Step, IS_RESCUE};
    const WORD: *const u32 = 0x4004_5000 as *const u32;
    const PANIC: u32 = 1 << 8;
    /// In update mode after a failed start too.
    const RESCUE_TOO: u32 = 1 << 9;
    const NO_INTERRUPTS: u32 = 1 << 10;
    /// The time of a loop goes by 4 times as fast for [`super::Follow`]: 15 s for a session, 7.5 s to finish.
    /// A simulated second of update mode takes a computer many.
    const FAST: u32 = 1 << 11;

    // TRLC-LINKS: REQ-FW-024
    pub fn speed() -> u64 {
        match word() & FAST {
            0 => 1,
            _ => 4,
        }
    }

    // TRLC-LINKS: REQ-FW-381, REQ-FW-382
    pub fn word() -> u32 {
        // SAFETY: a plain word in the simulator.
        unsafe { WORD.read_volatile() }
    }

    // TRLC-LINKS: REQ-FW-381, REQ-FW-382
    pub fn after(s: Step) {
        let w = word();
        let is_spared = IS_RESCUE.load(Ordering::Relaxed) && w & RESCUE_TOO == 0;
        if w & 0xFF != s as u32 || is_spared {
            return;
        }
        log!("test: this start hangs after {s:?}");
        crate::con_flush();
        if w & PANIC != 0 {
            panic!("on purpose");
        }
        if w & NO_INTERRUPTS != 0 {
            cortex_m::interrupt::disable();
        }
        loop {
            cortex_m::asm::wfi();
        }
    }
}

/// A test breaks this start.
#[cfg(feature = "semihosting-exit")]
// TRLC-LINKS: REQ-FW-381
pub fn is_test() -> bool {
    hook::word() & 0xFF != 0
}

/// The copy of the record in local SRAM and the word for [`TRYING`], at a fixed place (memory.x). Nothing sets it at the
/// start.
#[link_section = ".bank2.starts"]
static mut SRAM: core::mem::MaybeUninit<[u32; 6]> = core::mem::MaybeUninit::uninit();
/// REGFILE62 (UM10503 rev. 1.7 Table 872, p. 1068).
const REGISTERS: *mut u32 = 0x4004_10F8 as *mut u32;

// TRLC-LINKS: REQ-FW-382
fn sram(i: usize) -> *mut u32 {
    (&raw mut SRAM).cast::<u32>().wrapping_add(i)
}

/// The words in SRAM as they are found.
// TRLC-LINKS: REQ-FW-382
fn found() -> [u32; 6] {
    // SAFETY: words of our own, whatever they hold.
    core::array::from_fn(|i| unsafe { sram(i).read_volatile() })
}

/// The record; the registers only when no start has hung there.
// TRLC-LINKS: REQ-FW-382, REQ-FW-384
fn read(is_watchdog: bool) -> Kept {
    let found = found();
    let [a, b, c, d, e, _] = found;
    Kept {
        registers: read_registers(may_reach_registers(&found, is_watchdog)),
        sram: [a, b, c, d, e],
    }
}

// TRLC-LINKS: REQ-FW-382, REQ-FW-384
fn read_registers(is_open: bool) -> Option<[u32; 2]> {
    // SAFETY: a word of our own; two registers that only this module uses.
    unsafe {
        sram(5).write_volatile(TRYING);
        cortex_m::asm::dsb();
        if !is_open {
            return None;
        }
        let r = [REGISTERS.read_volatile(), REGISTERS.add(1).read_volatile()];
        step(Step::Registers);
        sram(5).write_volatile(0);
        Some(r)
    }
}

/// The copy in SRAM first: it holds the former contents of the registers.
// TRLC-LINKS: REQ-FW-382, REQ-FW-384
fn write(k: &Kept) {
    // SAFETY: as in `read`.
    unsafe {
        for (i, w) in k.sram.iter().enumerate() {
            sram(i).write_volatile(*w);
        }
        cortex_m::asm::dsb();
        for (i, w) in k.registers.iter().flatten().enumerate() {
            REGISTERS.add(i).write_volatile(*w);
        }
        cortex_m::asm::dsb();
    }
}

pub struct Begun {
    pub path: Path,
    /// The watchdog was the reason for this start.
    pub is_watchdog: bool,
}

/// Write this start down as not finished and choose its way.
// TRLC-LINKS: REQ-FW-381, REQ-FW-382, REQ-FW-386
pub fn begin() -> Begun {
    let is_watchdog = Wwdt::reset_was_watchdog();
    let is_explained = has_hung_at_registers(&found());
    let mut k = read(is_watchdog);
    let path = k.begin(is_watchdog && !is_explained);
    write(&k);
    Wwdt::clear_reset_flag();
    watch(START_US);
    IS_RESCUE.store(path != Path::Normal, Ordering::Relaxed);
    Begun { path, is_watchdog }
}

/// Memory, clocks, pins and the console.
// TRLC-LINKS: REQ-FW-024, REQ-FW-370, REQ-FW-382
pub fn up(begun: &Begun) -> &'static mut Board {
    // SAFETY: called once before any allocation; the region is SDRAM reserved by memory.x.
    unsafe { crate::HEAP.init(HEAP_START, HEAP_SIZE) };
    let board: &'static mut Board = Box::leak(Box::new(Board::take()));
    // after a reset by the watchdog the DSPs still play
    dsp::hold();
    console::install(board);
    log!("host firmware {} starting", env!("CARGO_PKG_VERSION"));
    // the mark by which the update tool of the SDK recognises programs of this project; the build
    // looks for it in the image
    log!("open-helixlt:own-program");
    if begun.is_watchdog {
        log!("reset by watchdog: the main loop stopped running");
    }
    step(Step::Board);
    board
}

/// The start has finished.
// TRLC-LINKS: REQ-FW-382, REQ-FW-384
pub fn finish() {
    let mut k = read(false);
    k.finish();
    write(&k);
    #[cfg(feature = "sim-test-hooks")]
    if let Some([a, b]) = k.registers {
        log!("test: registers {a:08x} {b:08x}");
    }
}

/// Reset the whole chip, with its watchdog, for the start of whatever image is there: CORE_RST of the reset
/// unit (UM10503 rev. 1.7 Tables 165, 166 and 168, p. 204, 206 and 210). SYSRESETREQ would leave the
/// watchdog running for an image that does not expect it (p. 203, 206).
// TRLC-LINKS: REQ-FW-385
pub fn reset() -> ! {
    finish();
    crate::con_flush();
    cortex_m::interrupt::disable();
    // SAFETY: the reset unit; nothing runs after it.
    unsafe {
        (*pac::Rgu::ptr())
            .reset_ctrl0()
            .write(|w| w.core_rst().set_bit())
    };
    // without an effect the watchdog does it, as nobody feeds it any more
    loop {
        cortex_m::asm::nop();
    }
}

/// The time since a loop began to run, and what follows for the start.
pub struct Follow {
    watch: Watch,
    clock: Clock,
    began: u64,
}

impl Follow {
    // TRLC-LINKS: REQ-FW-382, REQ-FW-383
    pub fn new(path: Path, timer: &'static MicroTimer) -> Self {
        let mut clock = Clock::new(timer);
        Follow {
            watch: Watch::new(path),
            began: clock.now(),
            clock,
        }
    }

    /// A pass of the loop: the seconds until the normal start is tried, if it is.
    // TRLC-LINKS: REQ-FW-382, REQ-FW-383
    pub fn pass(&mut self, has_session: bool) -> Option<u64> {
        let ms = (self.clock.now() - self.began) / 1000;
        #[cfg(feature = "sim-test-hooks")]
        let ms = ms * hook::speed();
        match self.watch.pass(ms, has_session) {
            Do::Nothing => {}
            Do::Finish => {
                finish();
                log!("the start has finished");
            }
            Do::Restart => {
                log!("no update session: normal start");
                reset();
            }
        }
        self.watch.left(ms)
    }
}
