// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Update mode (spec 08 §7.1): entered when footswitches 6 + 12 are held at power-on or the
//! start-up check fails (spec 09 §2.1). The M0 enumerates the message pipe alone
//! (`usb_mode::UPDATE`) and relays each bulk transfer; this side runs the pipe and the update
//! service (`ohfw_update`) on the eMMC under `WritePolicy::FirmwarePartitions`, whose BSP
//! partition writer enforces the §7.8 order (twin rule, header zeroed first, data in order, header
//! last after a CRC readback and the image checks of a host copy). Nothing else runs: no DSP, no
//! panel, no drive-region claim.
use crate::display::{splash, FB};
use crate::start;
use core::cell::RefCell;
use helixlt_bsp::emmc_map::{self, PartitionHeader, PartitionWrite, WritePolicy};
use helixlt_bsp::host::emmc::BoardEmmc;
use lpc43xx_hal::lcd::Lcd;
use lpc43xx_hal::mailbox::{Dir as MbDir, Mailbox};
use ohfw_proto::mbox::{self, shared};
use ohfw_proto::pipelink::{Msg, PAYLOAD_MAX};
use ohfw_update::link::{Link, ToM0};
use ohfw_update::pipe::Device;
use ohfw_update::sector::{PartitionDevice, SectorStore};
use ohfw_update::startup::{self, Failure, Mode};
use ohfw_update::store::{CopyState, Partition, StoreError};
use ohfw_update::supervise::{Clock, M0Watch};

const SECTOR: usize = 512;
/// Tries of a header read.
const TRIES: usize = 3;
/// Longest wait for the reply of cmd 10 to leave before the reset, ms.
const END_REPLY_MS: u32 = 2000;

/// What must hold for the watchdog to be fed in update mode.
struct Guard {
    clock: Clock,
    m0: M0Watch,
    m0_lost: bool,
}

static mut GUARD: Option<Guard> = None;

/// Feed the watchdog if the M0 runs. Called by the update loop and between the transfers of the
/// long eMMC operations, so a hung update service, and an M0 that faulted or hangs, resets the
/// unit; it starts again in update mode if a partition was left invalid. Returns the time, ms.
// TRLC-LINKS: REQ-FW-045
fn feed() -> u32 {
    // SAFETY: set once in `run` before any use; main context only, never held over a call.
    let Some(g) = (unsafe { (*(&raw mut GUARD)).as_mut() }) else {
        // the start-up rule reads the headers before update mode runs
        start::feed();
        return 0;
    };
    let now = g.clock.at(cortex_m::peripheral::DWT::cycle_count());
    // SAFETY: both images leave the top 4 KiB of AHB SRAM to the mailbox.
    let beat = unsafe { Mailbox::at_base() }.heartbeat();
    let fault = crate::m0::fault();
    if !g.m0_lost && !g.m0.alive(now, beat, fault.is_some()) {
        g.m0_lost = true;
        crate::log!("update: the m0 stopped ({:x?}), reset follows", fault);
    }
    if !g.m0_lost {
        start::feed();
    }
    now
}

/// The BSP's partition writer as an [`ohfw_update::sector::PartitionDevice`].
pub struct EmmcDev {
    pub emmc: &'static RefCell<BoardEmmc>,
    w: Option<(u32, PartitionWrite)>,
}

impl EmmcDev {
    // TRLC-LINKS: REQ-FW-041
    pub fn new(emmc: &'static RefCell<BoardEmmc>) -> Self {
        EmmcDev { emmc, w: None }
    }

    // TRLC-LINKS: REQ-FW-042, REQ-FW-044
    fn writer(&mut self, record: u32) -> Result<&mut PartitionWrite, StoreError> {
        match self.w.as_mut() {
            Some((r, w)) if *r == record => Ok(w),
            _ => Err(StoreError::Refused),
        }
    }
}

// TRLC-LINKS: REQ-FW-044
fn bsp_part(record: u32) -> Option<&'static emmc_map::Partition> {
    u8::try_from(record).ok().and_then(emmc_map::partition)
}

impl PartitionDevice for EmmcDev {
    // TRLC-LINKS: REQ-FW-044
    // ENGMODEL-LINKS: DO-FW-PARTITION
    fn partition(&self, record: u32) -> Option<Partition> {
        bsp_part(record).map(|p| Partition {
            record,
            header_lba: u64::from(p.header),
            capacity: u64::from(p.capacity),
        })
    }

    // TRLC-LINKS: REQ-FW-040, REQ-FW-041
    // ENGMODEL-LINKS: DO-FW-PARTITION
    fn header(&mut self, record: u32) -> Result<[u8; 16], StoreError> {
        let p = bsp_part(record).ok_or(StoreError::Read)?;
        let mut sec = [0u8; SECTOR];
        let mut emmc = self.emmc.borrow_mut();
        let ok = (0..TRIES).any(|_| {
            feed();
            emmc.read(p.header, &mut sec).is_ok()
        });
        let h = sec.first_chunk().filter(|_| ok);
        h.copied().ok_or(StoreError::Read)
    }

    // TRLC-LINKS: REQ-FW-043
    fn look_again(&mut self) {
        self.emmc.borrow_mut().look_again();
    }

    // TRLC-LINKS: REQ-FW-043
    fn copy_state(&mut self, record: u32) -> CopyState {
        u8::try_from(record).map_or(CopyState::Invalid, |r| self.emmc.borrow_mut().copy_state(r))
    }

    // TRLC-LINKS: REQ-FW-044
    fn addressing_proven(&mut self) -> bool {
        self.emmc.borrow_mut().addressing_proven()
    }

    // TRLC-LINKS: REQ-FW-042, REQ-FW-044
    // ENGMODEL-LINKS: DO-FW-PARTITION
    fn open(&mut self, record: u32) -> Result<(), StoreError> {
        self.w = None;
        let r = u8::try_from(record).map_err(|_| StoreError::Refused)?;
        let w = self
            .emmc
            .borrow_mut()
            .open_partition(r)
            .map_err(|_| StoreError::Refused)?;
        self.w = Some((record, w));
        Ok(())
    }

    // TRLC-LINKS: REQ-FW-042, REQ-FW-044
    fn data(&mut self, record: u32, offset: u64, bytes: &[u8]) -> Result<(), StoreError> {
        let emmc = self.emmc;
        let w = self.writer(record)?;
        emmc.borrow_mut()
            .write_partition_data(w, offset, bytes)
            .map_err(|_| StoreError::Write)
    }

    // TRLC-LINKS: REQ-FW-041
    fn read_data(&mut self, record: u32, offset: u64, buf: &mut [u8]) -> Result<(), StoreError> {
        let p = bsp_part(record).ok_or(StoreError::Read)?;
        let mut emmc = self.emmc.borrow_mut();
        let mut at = offset;
        let mut left = buf;
        while !left.is_empty() {
            feed();
            let lba = u32::try_from(at / SECTOR as u64)
                .ok()
                .and_then(|s| p.data.checked_add(s))
                .ok_or(StoreError::Read)?;
            let within = (at % SECTOR as u64) as usize;
            let whole = left.len() / SECTOR * SECTOR;
            let n = if within == 0 && whole > 0 {
                let b = left.get_mut(..whole).ok_or(StoreError::Read)?;
                emmc.read(lba, b).map_err(|_| StoreError::Read)?;
                whole
            } else {
                let mut sec = [0u8; SECTOR];
                emmc.read(lba, &mut sec).map_err(|_| StoreError::Read)?;
                let src = sec.get(within..).unwrap_or_default();
                for (d, s) in left.iter_mut().zip(src) {
                    *d = *s;
                }
                src.len().min(left.len())
            };
            at = at.saturating_add(n as u64);
            left = left.get_mut(n..).unwrap_or_default();
        }
        Ok(())
    }

    // TRLC-LINKS: REQ-FW-042, REQ-FW-045
    // ENGMODEL-LINKS: DO-FW-PARTITION
    fn finish(&mut self, record: u32, header: &[u8; 16]) -> Result<(), StoreError> {
        let emmc = self.emmc;
        let r = emmc
            .borrow_mut()
            .finish_partition(self.writer(record)?, &PartitionHeader::parse(header));
        self.w = None;
        r.map_err(|_| StoreError::Verify)
    }
}

/// Footswitches 6 and 12 (host switches 37 and 43, bits 5 and 11 of the raw scan).
// TRLC-LINKS: REQ-FW-040
// ENGMODEL-LINKS: EVT-FORCED-START
pub fn fs6_fs12(scan: u16) -> bool {
    const BOTH: u16 = (1 << 5) | (1 << 11);
    scan & BOTH == BOTH
}

/// The start-up mode rule on the eMMC (`ohfw_update::startup`).
// TRLC-LINKS: REQ-FW-040
pub fn mode(emmc: &'static RefCell<BoardEmmc>, forced: bool) -> Mode {
    let mut st = SectorStore::new(EmmcDev::new(emmc));
    startup::mode(&mut st, forced)
}

/// The mailbox and the shared IN buffer.
struct M0Port<'a>(&'a Mailbox);

impl ToM0 for M0Port<'_> {
    // TRLC-LINKS: REQ-FW-041
    // ENGMODEL-LINKS: IF-FW-MAILBOX
    fn send(&mut self, m: &Msg) -> bool {
        let p = &mut [0; PAYLOAD_MAX];
        self.0.send(MbDir::M4ToM0, m.ty, m.payload(p)).is_ok()
    }
    // TRLC-LINKS: REQ-FW-041
    fn put_in(&mut self, t: &[u8]) {
        let n = t.len().min(shared::PIPE_MAX);
        // SAFETY: the M0 reads PIPE_TX only after PIPE_TX and until PIPE_TX_DONE; `Link` calls
        // this only when the buffer is not with the M0.
        unsafe { core::ptr::copy_nonoverlapping(t.as_ptr(), shared::PIPE_TX as *mut u8, n) };
    }
}

/// What the service runs on.
pub struct Service<'a> {
    pub mb: &'a Mailbox,
    pub emmc: &'static RefCell<BoardEmmc>,
    pub m4_hz: u32,
}

/// Serve the update service until the session's cmd 10, then reset the chip. `each` is told in every
/// pass whether a session has begun.
// TRLC-LINKS: REQ-FW-041, REQ-FW-044, REQ-FW-045
// ENGMODEL-LINKS: IF-FW-UPDATE-PROTOCOL, FLOW-FW-UPDATE, STATE-UPD-IDLE
pub fn run(s: &Service, mut each: impl FnMut(bool)) -> ! {
    let (mb, emmc) = (s.mb, s.emmc);
    start_idle_tick(s.m4_hz);
    {
        let mut e = emmc.borrow_mut();
        e.set_policy(WritePolicy::FirmwarePartitions);
        e.set_between(|| {
            feed();
        });
    }
    let guard = Guard {
        clock: Clock::new(s.m4_hz),
        m0: M0Watch::default(),
        m0_lost: false,
    };
    // SAFETY: single-threaded; set once before the loop.
    unsafe { *(&raw mut GUARD) = Some(guard) };
    start::watch(start::LOOP_US);
    let mut store = SectorStore::new(EmmcDev::new(emmc));
    let mut link = Link::new(Device::new());
    let mut mode_sent = false;
    let mut end_at = None;
    loop {
        let now = feed();
        link.dev.set_time(now);
        if !mode_sent {
            let mode = [mbox::usb_mode::UPDATE];
            mode_sent = mb.send(MbDir::M4ToM0, mbox::USB_MODE, &mode).is_ok();
        }
        take_mailbox(mb, &mut link, &mut store);
        link.pump(&mut M0Port(mb));
        if link.dev.reset {
            let since = *end_at.get_or_insert(now);
            if link.reset_ready() || now.wrapping_sub(since) >= END_REPLY_MS {
                crate::log!("update: session ended, reset");
                start::reset();
            }
        }
        each(link.dev.has_session);
        // sleep only with the console sent, until the next event: the M0's SEV after each
        // mailbox message (spec 02 §6) or the 10 ms tick. A WFI ignored the SEV, and with no
        // interrupt enabled it never returned (the watchdog then reset the unit).
        if console_idle() {
            cortex_m::asm::wfe();
        }
    }
}

/// The failure on the display and the console, then halted until the power is turned off: a start that
/// got here has finished, and the watchdog is fed.
// TRLC-LINKS: REQ-FW-046, REQ-FW-382
// ENGMODEL-LINKS: STATE-UPD-FAILED, TR-UPD-CUT-FAILED
pub fn failed(lcd: &Lcd, f: Failure, m4_hz: u32) -> ! {
    let line = match f {
        Failure::NoStorage => "Update mode failed: storage unreadable",
        Failure::NoUsb => "Update mode failed: no USB core",
    };
    crate::log!("{line}, halted");
    splash(1, line);
    lcd.swap(FB[1]);
    crate::con_flush();
    start::finish();
    start_idle_tick(m4_hz);
    loop {
        feed();
        cortex_m::asm::wfi();
    }
}

/// Every waiting mailbox message from the M0.
// TRLC-LINKS: REQ-FW-041
// ENGMODEL-LINKS: IF-FW-MAILBOX, IF-FW-UPDATE-PROTOCOL, DO-FW-UPDATE-REQUEST
fn take_mailbox(mb: &Mailbox, link: &mut Link, store: &mut SectorStore<EmmcDev>) {
    let mut buf = [0u8; 64];
    while let Ok(Some((ty, n))) = mb.recv(MbDir::M0ToM4, &mut buf) {
        let p = buf.get(..n).unwrap_or(&buf);
        if ty == mbox::USB_STATE {
            crate::log!("usb state {}", p.first().copied().unwrap_or(0));
        }
        let rx: &[u8] = if ty == mbox::PIPE_RX {
            // SAFETY: the M0 writes PIPE_RX only after PIPE_RX_DONE, which `Link` sends when it
            // has read the buffer (`Link::pump`).
            unsafe { core::slice::from_raw_parts(shared::PIPE_RX as *const u8, shared::PIPE_MAX) }
        } else {
            &[]
        };
        link.message(store, (ty, p), rx);
    }
}

/// A 10 ms SysTick as the idle wake-up, so the watchdog is fed while no host traffic comes.
/// The SysTick handler does nothing here: the service it runs in normal operation is never
/// started in update mode.
// TRLC-LINKS: REQ-FW-041
fn start_idle_tick(m4_hz: u32) {
    // SAFETY: update mode never returns to the normal start that owns the core peripherals.
    let mut p = unsafe { cortex_m::Peripherals::steal() };
    // the cycle counter is the update loop's clock
    p.DCB.enable_trace();
    p.DWT.enable_cycle_counter();
    let mut syst = p.SYST;
    syst.set_clock_source(cortex_m::peripheral::syst::SystClkSource::Core);
    syst.set_reload(m4_hz / 100 - 1);
    syst.clear_current();
    syst.enable_interrupt();
    syst.enable_counter();
}

/// Send queued console text; whether all of it is out.
// TRLC-LINKS: REQ-FW-024, REQ-FW-041
fn console_idle() -> bool {
    match crate::console::con() {
        Some(c) => {
            c.drain();
            c.is_empty()
        }
        None => true,
    }
}
