// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The eMMC: its windows as `ohfw_store::BlockDev`, the drive-region claim at start, the
//! application's store and the library's files.
//!
//! Every access goes through `BoardEmmc::{read,write}_window` with one of the BSP's named
//! windows, and the write policy is set to exactly that window for the duration of the write:
//! no code path here can address a sector of a vendor partition or volume (spec 09 §2,
//! usb-drive.md §2).
use crate::console::con_flush;
use crate::display::splash;
use crate::log;
use alloc::boxed::Box;
use core::cell::{Cell, RefCell};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use helixlt_bsp::emmc_map::{SectorWindow, WritePolicy};
use helixlt_bsp::host::emmc::BoardEmmc;
use lpc43xx_hal::sdmmc;
use lpc43xx_hal::timer::{MicroClock, MicroTimer};
use ohfw_app::app::Persist;
use ohfw_app::drive::Drive;
use ohfw_store::drive::{self, Opened};
use ohfw_store::kept::Kept;
use ohfw_store::patience::{self, Patience};
use ohfw_store::slots::SLOTS;
use ohfw_store::{BlockDev, Error};

// The M4 formats the drive, the M0 tells the computer its size, and the SDK guards its window: all three have to
// mean the same sectors.
const _: () = assert!(
    drive::VOLUME_FIRST == SectorWindow::USB_DRIVE.first
        && drive::VOLUME_SECTORS == SectorWindow::USB_DRIVE.sectors
        && ohfw_proto::msc::DRIVE_SECTORS == SectorWindow::USB_DRIVE.sectors,
    "ohfw_store::drive::VOLUME_FIRST and VOLUME_SECTORS, ohfw_proto::msc::DRIVE_SECTORS and the SDK's \
     SectorWindow::USB_DRIVE are not the same: move SDK_PIN and the volume of the drive together"
);

/// SD/MMC base clock.
const EMMC_HZ: u32 = 204_000_000;

/// Writes so far: tells the main loop that a long pass was the storage's.
pub static WRITES: AtomicU32 = AtomicU32::new(0);
/// The last write failed (its log line is not repeated until one succeeds).
static WRITE_FAILING: AtomicBool = AtomicBool::new(false);

struct Card {
    emmc: RefCell<BoardEmmc>,
    sectors: u32,
    /// First word of its identification: the volume number of the drive.
    cid: u32,
    clock: MicroClock,
    patience: Cell<Patience>,
}
static mut CARD: Option<&'static Card> = None;

// TRLC-LINKS: REQ-FW-011, REQ-FW-050
fn card() -> Option<&'static Card> {
    // SAFETY: set once during start-up, main context only.
    unsafe { *(&raw const CARD) }
}

/// The eMMC, when it has started.
// TRLC-LINKS: REQ-FW-011, REQ-FW-050
pub fn emmc() -> Option<&'static RefCell<BoardEmmc>> {
    card().map(|c| &c.emmc)
}

/// Start the eMMC, once; `clock` tells how long it has been silent.
// TRLC-LINKS: REQ-FW-011, REQ-FW-040, REQ-FW-050
pub fn start(clock: MicroClock) -> Result<&'static RefCell<BoardEmmc>, &'static str> {
    if let Some(c) = emmc() {
        return Ok(c);
    }
    let (e, info) = BoardEmmc::init(EMMC_HZ).map_err(|_| "eMMC init")?;
    log!("emmc {} sectors, {:?}", info.sectors, info.addressing);
    let c: &'static Card = Box::leak(Box::new(Card {
        emmc: RefCell::new(e),
        sectors: info.sectors,
        cid: info.cid[0],
        clock,
        patience: Cell::default(),
    }));
    // SAFETY: single-threaded start; set once.
    unsafe { *(&raw mut CARD) = Some(c) };
    Ok(&c.emmc)
}

impl Card {
    /// Whether the card may be asked, or has not answered a short time ago.
    // TRLC-LINKS: REQ-FW-493
    fn may_ask(&self) -> bool {
        let mut p = self.patience.get();
        let may_ask = p.may_ask(self.clock.now_us());
        self.patience.set(p);
        may_ask
    }
    /// The access `f`, twice when it fails and may pass: after a failure the HAL has brought the card back to its
    /// transfer state.
    // TRLC-LINKS: REQ-FW-011, REQ-FW-493
    fn access(
        &self,
        patience: &Cell<Patience>,
        f: impl Fn(&mut BoardEmmc) -> Result<(), sdmmc::Error>,
    ) -> Result<(), Error> {
        let r = patience::access(
            patience,
            || self.clock.now_us(),
            || {
                f(&mut self.emmc.borrow_mut()).inspect_err(|e| {
                    if !WRITE_FAILING.swap(true, Ordering::Relaxed) {
                        log!("emmc access failed: {e:?}");
                    }
                })
            },
        );
        if r.is_ok() {
            WRITE_FAILING.store(false, Ordering::Relaxed);
        }
        r.map_err(|(e, next)| {
            if next == patience::Next::GiveUp {
                log!("emmc: no answer ({e:?})");
            }
            Error::Io
        })
    }
}

/// Read sectors outside the windows, the engine's image: also when the card has just been taken for dead, as
/// without it the unit is silent until its next start.
// TRLC-LINKS: REQ-FW-050, REQ-FW-493
pub fn read(lba: u32, buf: &mut [u8]) -> Result<(), Error> {
    let buf = RefCell::new(buf);
    let c = card().ok_or(Error::Io)?;
    c.access(&Cell::default(), |e| e.read(lba, &mut buf.borrow_mut()))
}

/// A window of the eMMC. Without a working eMMC every access fails.
#[derive(Clone, Copy, Debug)]
pub struct Win {
    win: SectorWindow,
}

impl Win {
    // TRLC-LINKS: REQ-FW-084
    pub fn new(win: SectorWindow) -> Self {
        Win { win }
    }

    // TRLC-LINKS: REQ-FW-011, REQ-FW-084
    fn access(
        &self,
        f: impl Fn(&mut BoardEmmc, &SectorWindow) -> Result<(), sdmmc::Error>,
    ) -> Result<(), Error> {
        let c = card().filter(|c| c.may_ask()).ok_or(Error::Io)?;
        c.access(&c.patience, |e| f(e, &self.win))
    }
    // TRLC-LINKS: REQ-FW-084
    fn check(&self, lba: u32, bytes: usize) -> Result<(), Error> {
        let n = (bytes / ohfw_store::SECTOR) as u32;
        self.win.map(lba, n).map(|_| ()).ok_or(Error::Range)
    }
}

impl BlockDev for Win {
    // TRLC-LINKS: REQ-FW-011, REQ-FW-084
    fn sectors(&self) -> u32 {
        self.win.sectors
    }
    // TRLC-LINKS: REQ-FW-011, REQ-FW-084
    fn read(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), Error> {
        self.check(lba, buf.len())?;
        // the closure may run twice, on the same buffer
        let buf = RefCell::new(buf);
        self.access(|e, w| e.read_window(w, lba, &mut buf.borrow_mut()))
    }
    // TRLC-LINKS: REQ-FW-011, REQ-FW-084
    fn write(&mut self, lba: u32, buf: &[u8]) -> Result<(), Error> {
        self.check(lba, buf.len())?;
        WRITES.fetch_add(1, Ordering::Relaxed);
        self.access(|e, w| {
            e.set_policy(WritePolicy::Window(*w));
            let r = e.write_window(w, lba, buf);
            e.set_policy(WritePolicy::ReadOnly);
            r
        })
    }
}

/// The library's folders on the drive.
pub type Files = Drive<Win>;

// TRLC-LINKS: REQ-FW-250
pub fn files() -> Files {
    let mut d = Drive::new(Win::new(SectorWindow::USB_DRIVE));
    d.is_away = emmc().is_none();
    d
}

/// Claim the drive's region of the eMMC when it is new (usb-drive.md §4), and open the store.
// TRLC-LINKS: REQ-FW-011, REQ-FW-082, REQ-FW-088
pub fn open(t: &MicroTimer) -> Result<Box<dyn Persist>, &'static str> {
    start(t.clock())?;
    let c = card().ok_or("eMMC init")?;
    let t0 = t.now_us();
    let mut region = Win::new(SectorWindow::USB_DRIVE_REGION);
    let r = drive::open(&mut region, (c.sectors, c.cid), claim_progress);
    let ms = t.now_us().wrapping_sub(t0) / 1000;
    match r {
        Ok(Opened::Ready(d)) => log!("drive region claimed (fill {:#04x})", d.fill),
        Ok(Opened::Reformatted(_)) => log!("drive volume formatted again (interrupted claim)"),
        Ok(Opened::Mended(_)) => log!("drive: first sector written again from its copy"),
        // the store of the presets has areas of its own; the library says that it cannot be read
        Ok(e @ (Opened::Damaged(_) | Opened::Unreadable(_))) => {
            log!("drive volume not usable, left as it is: {e:?}")
        }
        Ok(Opened::Claimed(d)) => {
            log!(
                "drive region claimed and formatted (fill {:#04x}, {ms} ms)",
                d.fill
            )
        }
        Err(e) => {
            log!("drive region refused: {e:?}");
            return Err("drive region not claimable");
        }
    }
    let areas = [
        SectorWindow::FW_STORE_A,
        SectorWindow::FW_STORE_B,
        SectorWindow::FW_STORE_C,
    ];
    let s = Kept::open(areas.map(Win::new)).map_err(|_| "store")?;
    if !c.may_ask() {
        // what is missing now may only not have been read
        return Err("the eMMC did not answer");
    }
    log!("store open ({SLOTS} slots)");
    Ok(Box::new(s))
}

/// `n` sectors of the region are checked. The main loop does not run yet to send the log. All of them
/// take longer than the watchdog's time.
// TRLC-LINKS: REQ-FW-024, REQ-FW-082, REQ-FW-381
fn claim_progress(n: u32) {
    crate::start::feed();
    if n.is_multiple_of(0x10000) {
        splash(0, "Preparing the storage (first start)");
        log!("claim check {n:#x} sectors");
        con_flush();
    }
}
