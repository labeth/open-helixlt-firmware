// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Register work of the service's start and end (docs/rescue-image.md §3 steps 2 to 5).
use crate::{entry, wdt};
use helixlt_bsp::host::gpio;
use helixlt_bsp::pins::{self, PinAssign};
use lpc43xx_hal::clocks::enable_branch;
use lpc43xx_hal::reg::{rd, rd_abs, rmw, wr};
use lpc43xx_hal::time::{self, CORE_HZ};
use lpc43xx_hal::{pac, reset, scu};
use ohfw_rescue::clock;
use ohfw_rescue::diag::{self, Clock, SNAPSHOT};
use ohfw_rescue::link::{self, Link};

/// RGU RESET_CTRL0 bits (UM10503 Table 168); they clear themselves.
pub const CORE_RST: u32 = 1 << 0;
const USB0_RST: u32 = 1 << 17;
pub const SDIO_RST: u32 = 1 << 20;

/// The M0 program, copied to AHB SRAM before every start of the M0.
static M0_IMAGE: [u8; include_bytes!(concat!(env!("OUT_DIR"), "/m0.bin")).len()] =
    *include_bytes!(concat!(env!("OUT_DIR"), "/m0.bin"));
const M0_BASE: u32 = 0x2000_0000;

// TRLC-LINKS: REQ-FW-040
pub fn ccu1() -> &'static pac::ccu1::RegisterBlock {
    // SAFETY: fixed MMIO block, always clocked.
    unsafe { &*pac::Ccu1::ptr() }
}

// TRLC-LINKS: REQ-FW-040
pub fn rgu() -> &'static pac::rgu::RegisterBlock {
    // SAFETY: as above.
    unsafe { &*pac::Rgu::ptr() }
}

/// Measure the clock that base clock control register value `base` selects.
// TRLC-LINKS: REQ-FW-045
fn measure(base: u32) -> Option<u32> {
    // SAFETY: fixed MMIO block, always clocked.
    let monitor = unsafe { &*pac::Cgu::ptr() }.freq_mon();
    wr(monitor, clock::start(base >> 24));
    // 43 us: more than ten times over at the fastest core clock, longer at a slower one
    let mut end = (0..100_000).map(|_| rd(monitor));
    end.find(|v| v & clock::MEASURE == 0)
        .and_then(clock::frequency)
}

/// The core clock in Hz.
#[derive(Clone, Copy)]
pub struct CoreClock {
    pub hz: u32,
    pub is_measured: bool,
}

/// Measure the core clock and set every time limit by it. Without a measurement the 204 MHz of spec 02
/// §3 are taken, the fastest there is: every wait is then as long as asked, or longer.
// TRLC-LINKS: REQ-FW-045
pub fn take_core_clock() -> CoreClock {
    // SAFETY: fixed MMIO block, always clocked.
    let base = rd(unsafe { &*pac::Cgu::ptr() }.base_m4_clk());
    let measured = measure(base);
    let hz = measured.unwrap_or(CORE_HZ);
    time::set_core_hz(hz);
    CoreClock {
        hz,
        is_measured: measured.is_some(),
    }
}

/// The card controller's clock for its divider. Without a measurement the fastest there is, so that the
/// card is never clocked too fast.
// TRLC-LINKS: REQ-FW-040
pub fn card_hz() -> u32 {
    // SAFETY: fixed MMIO block, always clocked.
    let base = rd(unsafe { &*pac::Cgu::ptr() }.base_sdio_clk());
    measure(base).unwrap_or(CORE_HZ)
}

/// Hold the M0, which the loader may have left running: from here on its memory and ours are used, and
/// the card is ours alone. What it was is kept for the diagnostics.
// TRLC-LINKS: REQ-FW-040, REQ-FW-045
pub fn take_m0() {
    entry::put(diag::entry::RESETS, rd(rgu().reset_active_status1()));
    reset::hold_m0app(rgu());
}

/// Whether the clock runs that a register block needs. Without it an access would fault or
/// stall.
// TRLC-LINKS: REQ-FW-040, REQ-FW-041
pub fn runs(c: Clock) -> bool {
    let r = ccu1();
    let on = |v: u32| v & 1 != 0;
    match c {
        Clock::Always => true,
        Clock::Creg => on(rd(r.clk_m4_creg_stat())),
        Clock::Scu => on(rd(r.clk_m4_scu_stat())),
        Clock::Gpio => on(rd(r.clk_m4_gpio_stat())),
        Clock::Emc => on(rd(r.clk_m4_emc_stat())),
        Clock::Spifi => on(rd(r.clk_m4_spifi_stat())) && on(rd(r.clk_spifi_stat())),
    }
}

/// A register of [`diag::SNAPSHOT`] or of the boot pins; 0 while its clock is off.
// TRLC-LINKS: REQ-FW-041
pub fn read(clock: Clock, addr: u32) -> u32 {
    if !runs(clock) {
        return 0;
    }
    // SAFETY: a documented register without read side effects, and its clock runs.
    unsafe { rd_abs(addr as usize) }
}

/// Copy the registers as the loader left them into the entry block. The clock comes first: a
/// block without it is left out, as an access could stop the core.
// TRLC-LINKS: REQ-FW-041
pub fn snapshot() {
    let mut at = diag::entry::SNAPSHOT;
    let mut clocks = 0;
    for b in &SNAPSHOT {
        if runs(b.clock) {
            clocks |= b.clock.bit();
            for k in 0..b.words {
                entry::put(at + k as usize, read(b.clock, b.base + 4 * k));
            }
        }
        at += b.words as usize;
    }
    entry::put(diag::entry::CLOCKS, clocks);
}

/// Make the flash interface and the OTP controller read-only for this core. Everything else
/// keeps the default map.
// TRLC-LINKS: REQ-FW-044
pub fn protect() {
    const REGIONS: [u32; 2] = [0x4000_3000, 0x4004_5000];
    // execute never, read-only, device memory, 4 KiB, enabled
    const RASR: u32 = 1 << 28 | 0b101 << 24 | 1 << 16 | 11 << 1 | 1;
    // default map for the rest, on in fault handlers too
    const CTRL: u32 = 1 << 2 | 1 << 1 | 1;
    // SAFETY: the only user of the MPU; the regions take away writes this program never does.
    unsafe {
        let mpu = &*cortex_m::peripheral::MPU::PTR;
        mpu.ctrl.write(0);
        for (n, base) in (0..).zip(REGIONS) {
            mpu.rnr.write(n);
            mpu.rbar.write(base);
            mpu.rasr.write(RASR);
        }
        mpu.ctrl.write(CTRL);
    }
    cortex_m::asm::dsb();
    cortex_m::asm::isb();
    // SAFETY: as above.
    let is_on = unsafe {
        let mpu = &*cortex_m::peripheral::MPU::PTR;
        (0..).zip(REGIONS).all(|(n, base)| {
            mpu.rnr.write(n);
            mpu.rbar.read() & !0x1F == base && mpu.rasr.read() == RASR
        }) && mpu.ctrl.read() == CTRL
    };
    entry::put(diag::entry::PROTECTED, u32::from(is_on));
}

/// Interrupts that the loader left enabled or pending have no handler here: all off and forgotten,
/// the system timer and PendSV too. And a wait for an event is a plain one: with the loader's
/// SLEEPDEEP it would stop the clocks, with SLEEPONEXIT the end of the first interrupt would sleep.
/// SEVONPEND lets the M0's event end it ([`take_m0_event`]).
/// To be done before interrupts are allowed.
// TRLC-LINKS: REQ-FW-040, REQ-FW-045
fn quiet() {
    const SEVONPEND: u32 = 1 << 4;
    const PENDSTCLR: u32 = 1 << 25;
    const PENDSVCLR: u32 = 1 << 27;
    // SAFETY: interrupts are masked, and none is in use yet.
    unsafe {
        (*cortex_m::peripheral::SYST::PTR).csr.write(0);
        let nvic = &*cortex_m::peripheral::NVIC::PTR;
        for r in nvic.icer.iter().take(2) {
            r.write(u32::MAX);
        }
        for r in nvic.icpr.iter().take(2) {
            r.write(u32::MAX);
        }
        let scb = &*cortex_m::peripheral::SCB::PTR;
        scb.icsr.write(PENDSTCLR | PENDSVCLR);
        entry::put(diag::entry::SCR, scb.scr.read());
        scb.scr.write(SEVONPEND);
    }
    cortex_m::asm::dsb();
    cortex_m::asm::isb();
}

/// Pins: resets of DSPs and panel held, select lines of the footswitches driven, their sense
/// lines read. No other pin is touched. False if a clock for that does not start.
// TRLC-LINKS: REQ-FW-040
pub fn pins() -> bool {
    let r = ccu1();
    let on = enable_branch(r.clk_m4_scu_cfg(), r.clk_m4_scu_stat())
        && enable_branch(r.clk_m4_gpio_cfg(), r.clk_m4_gpio_stat())
        && enable_branch(r.clk_m4_timer0_cfg(), r.clk_m4_timer0_stat());
    if !on {
        return false;
    }
    let low = [
        pins::DSP1_RESET_N,
        pins::DSP2_RESET_N,
        pins::PANEL_RESET_N,
        pins::SW_SEL0,
        pins::SW_SEL1,
        pins::SW_SEL2,
    ];
    for p in &low {
        gpio(p).into_output(false);
        function(p);
    }
    for p in &[pins::SW_SENSE_A, pins::SW_SENSE_B] {
        gpio(p).into_input();
        function(p);
    }
    true
}

// TRLC-LINKS: REQ-FW-040
fn function(p: &PinAssign) {
    // SAFETY: fixed MMIO block; its clock was started by `pins`.
    let scu_regs = unsafe { &*pac::Scu::ptr() };
    scu::configure(scu_regs, scu::Pin::new(p.group, p.pin), p.scu);
}

/// The time base: an interrupt every `cycles` of the core clock.
// TRLC-LINKS: REQ-FW-040
pub fn start_tick(cycles: u32) {
    quiet();
    // SAFETY: the only user of SysTick; its handler only counts.
    unsafe {
        let t = &*cortex_m::peripheral::SYST::PTR;
        t.rvr.write(cycles - 1);
        t.cvr.write(0);
        t.csr.write(0b111);
        cortex_m::interrupt::enable();
    }
}

/// SEV of the M0 reaches this core as interrupt 1, latched in CREG (UM10503 Table 106) and not enabled
/// here; becoming pending, it ends a wait. Forget the last one, before looking for what it announced.
// TRLC-LINKS: REQ-FW-041
pub fn take_m0_event() {
    // SAFETY: fixed MMIO block; CREG is clocked from reset on.
    let creg = unsafe { &*pac::Creg::ptr() };
    reset::m4_clear_m0_event(creg);
    cortex_m::asm::dsb();
    // SAFETY: clears the pending bit of interrupt 1 alone, which no handler uses.
    unsafe { (*cortex_m::peripheral::NVIC::PTR).icpr[0].write(1 << 1) };
}

// TRLC-LINKS: REQ-FW-041
pub fn shared() -> &'static Link {
    // SAFETY: the shared words are atomics at an aligned address that both programs leave free
    // (memory.x); every bit pattern is valid.
    unsafe { &*(link::ADDR as *const Link) }
}

/// Start the M0 from its clean image, with USB0 reset and a new generation.
// TRLC-LINKS: REQ-FW-041, REQ-FW-045
pub fn start_m0(core_hz: u32) {
    reset::hold_m0app(rgu());
    wr(rgu().reset_ctrl0(), USB0_RST);
    // SAFETY: the M0 is held, so nothing else uses its memory; the image fits it (checked at
    // packaging) and does not overlap it.
    unsafe {
        core::ptr::copy_nonoverlapping(M0_IMAGE.as_ptr(), M0_BASE as *mut u8, M0_IMAGE.len());
    }
    shared().reset(core_hz);
    cortex_m::asm::dsb();
    // SAFETY: fixed MMIO block; CREG is clocked from reset on.
    let creg = unsafe { &*pac::Creg::ptr() };
    reset::set_m0app_memmap(creg, M0_BASE);
    reset::release_m0app(rgu());
}

/// Step 5: the only way out of the service. `marker`: record 0 still holds an image that knows
/// it. The M0 is held before USB is touched from here, and USB only if it was started.
// TRLC-LINKS: REQ-FW-040
pub fn leave(marker: bool) -> ! {
    cortex_m::interrupt::disable();
    reset::hold_m0app(rgu());
    if rd(ccu1().clk_m4_usb0_stat()) & 1 != 0 {
        // SAFETY: fixed MMIO block; its clock runs.
        let usb = unsafe { &*pac::Usb0::ptr() };
        rmw(usb.usbcmd_d(), 1, 0);
    }
    if marker {
        wdt::set_marker();
    }
    reset::chip_reset()
}
