// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The start of the vendor image from record 1 (docs/rescue-image.md §3). [`load`] stages it in
//! SDRAM and does every check while nothing of this program is overwritten; [`run`] cannot fail
//! any more: a copier in the staging area, with its own vectors and stack, puts the sections in
//! place, restores what the loader had left and enters the image.
use crate::hw::{ccu1, rgu, runs, CORE_RST, SDIO_RST};
use crate::{config, entry, wdt};
use helixlt_bsp::emmc_map::{self, crc32_update, Partition, PartitionHeader, SECTOR};
use helixlt_bsp::host::emmc::BoardEmmc;
use lpc43xx_hal::clocks::enable_branch;
use lpc43xx_hal::reg::{rd, wr};
use lpc43xx_hal::sdmmc::Bus;
use lpc43xx_hal::time;
use lpc43xx_hal::{pac, reset};
use ohfw_rescue::diag::{entry as at, Clock};
use ohfw_rescue::memtest::{self, Memory};
use ohfw_rescue::start::MARKER_AT;
use ohfw_rescue::vendor::{staging_area, Image, VendorError, COPIER_LEN, PIECE as CHECKED, SDRAM};

/// Sectors per transfer.
const PIECE: usize = 8;
const TRIES: usize = 3;

/// The vendor image, staged and checked.
pub struct Loaded {
    staging: u32,
    image: Image,
}

/// Branch clocks of the card, as they were.
struct CardClocks {
    ccu2: &'static pac::ccu2::RegisterBlock,
    was: [u32; 2],
}

impl CardClocks {
    // TRLC-LINKS: REQ-FW-040
    fn start() -> Option<Self> {
        // SAFETY: fixed MMIO block, always clocked.
        let ccu2 = unsafe { &*pac::Ccu2::ptr() };
        let was = [rd(ccu1().clk_m4_sdio_cfg()), rd(ccu2.clk_sdio_cfg())];
        card_clocks().then_some(Self { ccu2, was })
    }

    /// The controller back to its reset state, its clocks back to what they were.
    // TRLC-LINKS: REQ-FW-040
    fn restore(self) {
        wr(rgu().reset_ctrl0(), SDIO_RST);
        time::wait(10, || false);
        wr(ccu1().clk_m4_sdio_cfg(), self.was[0]);
        wr(self.ccu2.clk_sdio_cfg(), self.was[1]);
    }
}

/// Start the clocks of the card controller.
// TRLC-LINKS: REQ-FW-040
pub fn card_clocks() -> bool {
    // SAFETY: fixed MMIO block, always clocked.
    let ccu2 = unsafe { &*pac::Ccu2::ptr() };
    enable_branch(ccu1().clk_m4_sdio_cfg(), ccu1().clk_m4_sdio_stat())
        && enable_branch(ccu2.clk_sdio_cfg(), ccu2.clk_sdio_stat())
}

struct Sdram;

/// Feed the watchdog, which the loader may have left running, when a pass of the test begins and after
/// [`CHECKED`] bytes of it.
// TRLC-LINKS: REQ-FW-045
fn feed_at(addr: u32) {
    if addr.is_multiple_of(CHECKED as u32) {
        wdt::feed();
    }
}

impl Memory for Sdram {
    // TRLC-LINKS: REQ-FW-040
    fn read(&self, addr: u32) -> u32 {
        feed_at(addr);
        // SAFETY: `load` tests only SDRAM, whose controller it has found running, and this
        // program keeps nothing there.
        unsafe { (addr as *const u32).read_volatile() }
    }
    // TRLC-LINKS: REQ-FW-040
    fn write(&mut self, addr: u32, v: u32) {
        feed_at(addr);
        // SAFETY: as in `read`.
        unsafe { (addr as *mut u32).write_volatile(v) }
    }
}

/// A running clock for the card, and an SDRAM controller that is set up: an access without it would
/// never end. How fast the clocks are does not matter: the image gets them as the loader left them.
// TRLC-LINKS: REQ-FW-040
fn clocks_ok() -> bool {
    // SAFETY: fixed MMIO block, always clocked.
    let cgu = unsafe { &*pac::Cgu::ptr() };
    let has_card_clock = rd(cgu.base_sdio_clk()) & 1 == 0;
    if !has_card_clock || !runs(Clock::Emc) {
        return false;
    }
    // SAFETY: fixed MMIO block; its clock runs.
    let emc = unsafe { &*pac::Emc::ptr() };
    // CONTROL: enabled, not in low-power mode; DYNAMICCONFIG0 bit 19: buffers on, as in use
    rd(emc.control()) & 0b101 == 1 && rd(emc.dynamicconfig(0)) & 1 << 19 != 0
}

/// Read `lba..` in small pieces into `out` (whole sectors).
// TRLC-LINKS: REQ-FW-040
fn read(card: &mut BoardEmmc, lba: u32, out: &mut [u8]) -> bool {
    (lba..)
        .step_by(PIECE)
        .zip(out.chunks_mut(PIECE * SECTOR))
        .all(|(at, piece)| {
            (0..TRIES).any(|_| {
                wdt::feed();
                card.read(at, piece).is_ok()
            })
        })
}

/// [`read`], then after a new bring-up, then on the slow bus.
// TRLC-LINKS: REQ-FW-040
fn read_hard(card: &mut BoardEmmc, lba: u32, out: &mut [u8]) -> Result<(), VendorError> {
    let ok = read(card, lba, out)
        || [Bus::Fast, Bus::Slow].into_iter().any(|b| {
            wdt::feed();
            card.reinit(b).is_ok() && read(card, lba, out)
        });
    ok.then_some(()).ok_or(VendorError::Card)
}

/// Load record 1 into SDRAM and check everything.
// TRLC-LINKS: REQ-FW-040
pub fn load() -> Result<Loaded, VendorError> {
    let staging = config().ok_or(VendorError::NotPackaged)?.staging;
    crate::hw::take_core_clock();
    if !clocks_ok() {
        return Err(VendorError::Clock);
    }
    let clocks = CardClocks::start().ok_or(VendorError::Clock)?;
    let image = stage(staging);
    clocks.restore();
    Ok(Loaded {
        staging,
        image: image?,
    })
}

// TRLC-LINKS: REQ-FW-040
fn stage(staging: u32) -> Result<Image, VendorError> {
    let p: &Partition = emmc_map::partition(1).ok_or(VendorError::Card)?;
    let mut card = crate::card::bring_up().ok_or(VendorError::Card)?;
    let mut sector = [0; SECTOR];
    read_hard(&mut card, p.header, &mut sector)?;
    let h = PartitionHeader::parse(&sector);
    if !h.is_valid(p) {
        return Err(VendorError::StorageHeader);
    }
    let area = staging_area(staging, h.size).ok_or(VendorError::Room)?;
    if !memtest::passes(&mut Sdram, SDRAM.start, area.end) {
        return Err(VendorError::Memory);
    }
    // whole sectors are read, so up to one sector beyond the image
    let len = (h.size as usize).next_multiple_of(SECTOR);
    if area.start + COPIER_LEN + len as u32 > SDRAM.end {
        return Err(VendorError::Room);
    }
    // SAFETY: inside SDRAM (checked above), which this program uses for nothing else; the test
    // has written every word but those of the last sector, which `read_hard` writes.
    let buf = unsafe { core::slice::from_raw_parts_mut((staging + COPIER_LEN) as *mut u8, len) };
    read_hard(&mut card, p.data, buf)?;
    let data = buf.get(..h.size as usize).ok_or(VendorError::Room)?;
    let crc = data.chunks(CHECKED).fold(!0, |c, piece| {
        wdt::feed();
        crc32_update(c, piece)
    });
    if !crc != h.crc32 {
        return Err(VendorError::StorageCrc);
    }
    let image = Image::check_in_pieces(data, wdt::feed)?;
    image.fits(staging)?;
    Ok(image)
}

// Offsets in the copier's part of the staging area.
const VECTORS: u32 = 16;
const JOBS: u32 = 0x40;
const REGS: u32 = 0x100;
const SAVED: u32 = 0x200;
const CODE: u32 = 0x800;

// The copier. R0 = start of the staging area. Position-independent; the entry address is a
// literal of the staged copy, so that every register but R12 is as at our own entry.
core::arch::global_asm!(
    ".section .rodata.rescue_copier, \"a\"",
    ".align 2",
    ".global rescue_copier",
    ".global rescue_copier_fault",
    ".global rescue_copier_entry",
    ".global rescue_copier_end",
    "rescue_copier:",
    "mov r7, r0",
    "add r6, r7, #{jobs}",
    "ldr r5, [r6], #4",
    "1:",
    "cbz r5, 5f",
    "ldmia r6!, {{r1, r2, r3}}",
    "2:",
    "subs r3, #4",
    "blt 3f",
    "ldr r4, [r1], #4",
    "str r4, [r2], #4",
    "b 2b",
    "3:",
    "adds r3, #4",
    "beq 6f",
    "4:",
    "ldrb r4, [r1], #1",
    "strb r4, [r2], #1",
    "subs r3, #1",
    "bne 4b",
    "6:",
    "subs r5, #1",
    "b 1b",
    "5:",
    "dsb",
    "add r12, r7, #{regs}",
    "ldr r1, =0xE000ED08",
    "ldr r0, [r12, #{vtor}]",
    "str r0, [r1]",
    "dsb",
    "ldr r0, [r12, #{msp}]",
    "msr msp, r0",
    "ldr r0, [r12, #{psp}]",
    "msr psp, r0",
    "ldr r0, [r12, #{control}]",
    "msr control, r0",
    "isb",
    "ldr r0, [r12, #{basepri}]",
    "msr basepri, r0",
    "ldr r0, [r12, #{faultmask}]",
    "msr faultmask, r0",
    "ldr r0, [r12, #{primask}]",
    "msr primask, r0",
    "ldr lr, [r12, #{lr}]",
    "ldmia r12, {{r0-r11}}",
    "ldr.w pc, rescue_copier_entry",
    ".align 2",
    "rescue_copier_entry:",
    ".word 0",
    // A fault while copying: both signs away, then a reset of the core without the watchdog,
    // so that the next start is the service.
    "rescue_copier_fault:",
    "movs r0, #0",
    "ldr r1, ={marker}",
    "str r0, [r1]",
    "str r0, [r1, #4]",
    "ldr r1, ={wdmod}",
    "ldr r0, [r1]",
    "bic r0, #0xC",
    "str r0, [r1]",
    "dsb",
    // the write reaches the watchdog after three cycles of 12 MHz, and may need a feed to take effect
    // (UM10503 §37.6, §37.7.1); a feed outside the window (count above WINDOW) would reset the chip
    "mov r2, #700",
    "11:",
    "subs r2, #1",
    "bne 11b",
    "ldr r0, [r1, #0xC]",
    "ldr r2, [r1, #0x18]",
    "cmp r0, r2",
    "bhi 12f",
    "movs r0, #0xAA",
    "movs r2, #0x55",
    "str r0, [r1, #8]",
    "str r2, [r1, #8]",
    "12:",
    // until the flag reads as cleared, as in wdt::clear_signs
    "movs r3, #64",
    "8:",
    "movs r2, #32",
    "9:",
    "subs r2, #1",
    "bne 9b",
    "ldr r0, [r1]",
    "tst r0, #4",
    "beq 7f",
    "subs r3, #1",
    "bne 8b",
    "7:",
    "ldr r1, ={reset_ctrl0}",
    "movs r0, #{core_rst}",
    "str r0, [r1]",
    "10: b 10b",
    ".ltorg",
    "rescue_copier_end:",
    jobs = const JOBS,
    regs = const REGS,
    vtor = const 4 * at::VTOR,
    msp = const 4 * at::MSP,
    psp = const 4 * at::PSP,
    control = const 4 * at::CONTROL,
    basepri = const 4 * at::BASEPRI,
    faultmask = const 4 * at::FAULTMASK,
    primask = const 4 * at::PRIMASK,
    lr = const 4 * at::LR,
    marker = const MARKER_AT,
    wdmod = const 0x4008_0000u32,
    reset_ctrl0 = const 0x4005_3100u32,
    core_rst = const CORE_RST,
);

extern "C" {
    static rescue_copier: u8;
    static rescue_copier_fault: u8;
    static rescue_copier_entry: u8;
    static rescue_copier_end: u8;
}

/// Offset of a label from the start of the copier.
// TRLC-LINKS: REQ-FW-040
fn offset(label: *const u8) -> u32 {
    label as u32 - (&raw const rescue_copier) as u32
}

/// Start the loaded image.
// TRLC-LINKS: REQ-FW-040
pub fn run(l: &Loaded) -> ! {
    let base = l.staging;
    // SAFETY: every offset below lies in the first COPIER_LEN bytes of the staging area, which
    // is tested SDRAM outside every section and used by nothing else.
    let put = |offset: u32, v: u32| unsafe { ((base + offset) as *mut u32).write_volatile(v) };
    cortex_m::interrupt::disable();
    reset::hold_m0app(rgu());

    let code = base + CODE;
    // SAFETY: the copier with its literals (less than COPIER_LEN - CODE bytes, checked below).
    unsafe {
        core::ptr::copy_nonoverlapping(
            &raw const rescue_copier,
            code as *mut u8,
            offset(&raw const rescue_copier_end) as usize,
        );
    }
    put(CODE + offset(&raw const rescue_copier_entry), l.image.entry);
    let fault = code + offset(&raw const rescue_copier_fault) + 1;
    put(0, base + COPIER_LEN);
    for k in 1..VECTORS {
        put(4 * k, fault);
    }
    for k in 0..=at::DWT_CTRL {
        put(REGS + 4 * k as u32, entry::get(k));
    }
    for k in 0..at::HAND_OVER_WORDS {
        put(SAVED + 4 * k as u32, entry::get(at::HAND_OVER + k));
    }
    let mut n = 0;
    for job in l.image.jobs(base + COPIER_LEN, base + SAVED) {
        for (k, v) in (0..).zip(job) {
            put(JOBS + 4 + 12 * n + 4 * k, v);
        }
        n += 1;
    }
    put(JOBS, n);
    core_as_at_entry();
    wdt::feed();
    enter(base)
}

/// Interrupts off and not pending, and the core's registers that this program or its drivers
/// have changed back to what they were. MPU and FPU were not touched.
// TRLC-LINKS: REQ-FW-040
fn core_as_at_entry() {
    // SAFETY: interrupts are masked and nothing else runs; the values written are the ones
    // found at entry.
    unsafe {
        let nvic = &*cortex_m::peripheral::NVIC::PTR;
        for r in nvic.icer.iter().take(2) {
            r.write(u32::MAX);
        }
        for r in nvic.icpr.iter().take(2) {
            r.write(u32::MAX);
        }
        const PENDSTCLR: u32 = 1 << 25;
        const PENDSVCLR: u32 = 1 << 27;
        (*cortex_m::peripheral::SCB::PTR)
            .icsr
            .write(PENDSTCLR | PENDSVCLR);
        (*cortex_m::peripheral::DWT::PTR)
            .ctrl
            .write(entry::get(at::DWT_CTRL));
        (*cortex_m::peripheral::DCB::PTR)
            .demcr
            .write(entry::get(at::DEMCR));
    }
}

/// Vectors and stack of the copier, then the copier.
// TRLC-LINKS: REQ-FW-040
fn enter(base: u32) -> ! {
    // SAFETY: the area at `base` holds the copier's vectors, tables and code (`run`); nothing
    // of this program is used after the jump.
    unsafe {
        core::arch::asm!(
            "str r0, [{vtor}]",
            "dsb",
            "msr msp, {sp}",
            "isb",
            "bx {code}",
            in("r0") base,
            vtor = in(reg) 0xE000_ED08u32,
            sp = in(reg) base + COPIER_LEN,
            code = in(reg) base + CODE + 1,
            options(noreturn),
        )
    }
}
