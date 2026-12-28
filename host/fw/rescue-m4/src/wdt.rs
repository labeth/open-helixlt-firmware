// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The two signs of the last reset, and the watchdog of the service (docs/rescue-image.md §3).
//!
//! The SDK's driver sets the time-out flag again when it starts the watchdog; here the flag is
//! a sign and must stay as it was cleared.
use lpc43xx_hal::pac;
use lpc43xx_hal::reg::{rd, wr};
use ohfw_rescue::policy;
use ohfw_rescue::start::{Signs, MARKER, MARKER_AT};

/// Longest time between two feeds. One transfer of the card with its recovery takes at most 2 s.
const TIMEOUT_US: u32 = 4_000_000;
// WWDT MOD (UM10503 Table 903)
const WDEN: u32 = 1 << 0;
const WDRESET: u32 = 1 << 1;
const WDTOF: u32 = 1 << 2;
const WDINT: u32 = 1 << 3;
const WDPROTECT: u32 = 1 << 4;
/// The bits of MOD that are not reserved.
const MOD_BITS: u32 = 0x1F;
const WINDOW_MAX: u32 = 0xFF_FFFF;

// TRLC-LINKS: REQ-FW-040
fn regs() -> &'static pac::wwdt::RegisterBlock {
    // SAFETY: fixed MMIO block; `clock` keeps its clock running.
    unsafe { &*pac::Wwdt::ptr() }
}

/// Let the watchdog's clock run: without it an access to its registers might not end. Called before
/// the first one.
// TRLC-LINKS: REQ-FW-040
pub fn clock() {
    // RUN alone (UM10503 rev. 1.7, p. 195), as after a reset
    let r = crate::hw::ccu1();
    wr(r.clk_m4_wwdt_cfg(), 1);
    // a few cycles; without the clock there is no way on either
    (0..1000).any(|_| rd(r.clk_m4_wwdt_stat()) & 1 != 0);
}

/// The watchdog's mode register, time-out flag in bit 2.
// TRLC-LINKS: REQ-FW-040
pub fn mode() -> u32 {
    rd(regs().mod_())
}

/// Longer than new values of MOD, TC and WINDOW take to reach the counter: three cycles of 12 MHz
/// (UM10503 §37.6). 10 us at the fastest core clock, 175 us at the slowest: the clock may not have been
/// measured yet.
// TRLC-LINKS: REQ-FW-045
fn settle() {
    cortex_m::asm::delay(2_100);
}

// TRLC-LINKS: REQ-FW-040
pub fn marker() -> [u32; 4] {
    let p = MARKER_AT as *const [u32; 4];
    // SAFETY: four aligned words of local SRAM that nothing else uses; any value is valid.
    unsafe { p.read_volatile() }
}

// TRLC-LINKS: REQ-FW-040
fn write_marker(m: [u32; 4]) {
    // SAFETY: as in `marker`.
    unsafe { (MARKER_AT as *mut [u32; 4]).write_volatile(m) };
    cortex_m::asm::dsb();
}

// TRLC-LINKS: REQ-FW-040
pub fn set_marker() {
    write_marker(MARKER);
}

// TRLC-LINKS: REQ-FW-040
pub fn signs() -> Signs {
    Signs::new(mode() & WDTOF != 0, &marker())
}

/// Time and counter, in counts of 3 MHz.
// TRLC-LINKS: REQ-FW-045
pub fn counts() -> [u32; 2] {
    [rd(regs().tc()), rd(regs().tv())]
}

/// Clear both signs, and wait until the flag reads as cleared. A write to MOD takes effect after three
/// cycles of the watchdog's 12 MHz clock (UM10503 §37.6), 51 of the core's; the manual does not say
/// when it can be read back. So: at least 64 core cycles, at most 64 times. It also says that a change
/// of MOD needs a feed (§37.7.1): one follows if the flag is still there after half of that.
// TRLC-LINKS: REQ-FW-040
pub fn clear_signs() {
    write_marker([0; 4]);
    wr(regs().mod_(), mode() & MOD_BITS & !(WDTOF | WDINT));
    for k in 0..64 {
        cortex_m::asm::delay(64);
        if mode() & WDTOF == 0 {
            break;
        }
        if k == 31 {
            feed();
        }
    }
}

/// Whether every access to the card ends in the watchdog's time.
// TRLC-LINKS: REQ-FW-044, REQ-FW-045
pub fn is_long() -> bool {
    policy::watchdog_is_long(rd(regs().tc()), rd(regs().window()))
}

/// Switch the watchdog and its reset on, whatever the loader left. It cannot be switched off again.
/// WDPROTECT locks the time alone (UM10503 Table 902): a protected time stays, as a write to it could
/// reset the chip, and if it is too short for the card nothing is written ([`is_long`]).
// TRLC-LINKS: REQ-FW-045
pub fn start() {
    let w = regs();
    wr(w.window(), WINDOW_MAX);
    if mode() & WDPROTECT == 0 {
        wr(w.tc(), lpc43xx_hal::wwdt::tc_for(TIMEOUT_US));
    }
    let keep = mode() & MOD_BITS & !(WDTOF | WDINT);
    wr(w.mod_(), keep | WDEN | WDRESET);
    // a feed before that would be judged by the loader's window and load its time
    settle();
    feed();
}

/// Feed, if the count is inside the window: the loader's window holds until [`start`]. No other access to
/// the block may come between the two writes.
// TRLC-LINKS: REQ-FW-045
pub fn feed() {
    let w = regs();
    if !policy::may_feed(rd(w.tv()), rd(w.window())) {
        return;
    }
    cortex_m::interrupt::free(|_| {
        wr(regs().feed(), 0xAA);
        wr(regs().feed(), 0x55);
    });
}
