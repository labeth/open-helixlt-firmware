// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The Cortex-M0 core, which runs the USB device.
use crate::log;
use helixlt_bsp::board::mem;
use lpc43xx_hal::mailbox::{Dir, Mailbox};
use lpc43xx_hal::{pac, reset};
use ohfw_proto::mbox::{self, shared};

const IMAGE_LEN: usize = include_bytes!(concat!(env!("OUT_DIR"), "/m0.bin")).len();
/// The M0's image, placed at 0x2000_0000 by memory.x (built first by the xtask).
#[link_section = ".m0_image"]
#[used]
static IMAGE: [u8; IMAGE_LEN] = *include_bytes!(concat!(env!("OUT_DIR"), "/m0.bin"));

const FAULT: *mut u32 = shared::M0_FAULT as *mut u32;

/// The M0's fault record, if it wrote one: kind, pc, lr, xpsr.
// TRLC-LINKS: REQ-FW-024
pub fn fault() -> Option<[u32; 4]> {
    // SAFETY: the fault record in the shared SDRAM area; only the M0 writes it now.
    let r = |i: usize| unsafe { FAULT.add(i).read_volatile() };
    (r(0) == shared::FAULT_MAGIC).then(|| [r(1), r(2), r(3), r(4)])
}

/// Start the M0 with an empty mailbox and tell it the unit's serial number, which its place in
/// the storage is not known for (spec 11 §2): 0.
// TRLC-LINKS: REQ-FW-006, REQ-FW-041, REQ-FW-083
// ENGMODEL-LINKS: IF-FW-MAILBOX
pub fn start() -> Option<Mailbox> {
    if IMAGE.is_empty() {
        return None;
    }
    // SAFETY: fixed MMIO blocks.
    let (rgu, creg) = unsafe { (&*pac::Rgu::ptr(), &*pac::Creg::ptr()) };
    // SAFETY: both images leave the top 4 KiB of AHB SRAM to the mailbox.
    let mb = unsafe { Mailbox::at_base() };
    reset::hold_m0app(rgu);
    mb.init();
    // SAFETY: the fault record; the M0 is held in reset.
    unsafe { FAULT.write_volatile(0) };
    reset::set_m0app_memmap(creg, mem::M0_IMAGE);
    reset::release_m0app(rgu);
    let _ = mb.send(Dir::M4ToM0, mbox::SERIAL, &0u32.to_le_bytes());
    reset::signal_other_core();
    log!("m0 released");
    Some(mb)
}
