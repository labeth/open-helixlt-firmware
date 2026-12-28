// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The answers of the diagnostics stream (docs/rescue-diagnostics.md). Nothing here writes to
//! the card, and no register is changed.
use crate::card::Card;
use crate::{config, entry, hw};
use alloc::vec::Vec;
use helixlt_bsp::emmc_map::PartitionHeader;
use lpc43xx_hal::reg::rd_abs;
use ohfw_rescue::diag::{self, crc_slice, Clock, FlashState, Op, Status, PIECE};
use ohfw_rescue::start::{NoVendor, Signs};
use ohfw_update::sector::{PartitionDevice, SectorStore};
use ohfw_update::service::refusal;
use ohfw_update::store::{CopyState, StoreError};
use ohfw_update::Service;

const BUILD_ID: &str = match option_env!("OHFW_BUILD_ID") {
    Some(s) => s,
    None => "unversioned",
};
const FLASH: u32 = 0x1400_0000;
/// Pin registers of P3_3 to P3_8 and the registers of the flash interface.
const FLASH_PINS: u32 = 0x4008_618C;
const SPIFI_STAT: u32 = 0x4000_301C;
const SPIFI_MCMD: u32 = 0x4000_3018;
/// The boot pins P1_1, P1_2, P2_8, P2_9: pin register, GPIO port register, bit.
const BOOT_PINS: [(u32, u32, u32); 4] = [
    (0x4008_6084, 0x400F_6100, 8),
    (0x4008_6088, 0x400F_6100, 9),
    (0x4008_6120, 0x400F_6114, 7),
    (0x4008_6124, 0x400F_6104, 10),
];

/// What the start has found, for the first request.
#[derive(Clone, Copy)]
pub struct Found {
    pub signs: Signs,
    pub no_vendor: Option<NoVendor>,
}

// TRLC-LINKS: REQ-FW-041
fn put(out: &mut Vec<u8>, words: &[u32]) {
    out.extend(words.iter().flat_map(|w| w.to_le_bytes()));
}

// TRLC-LINKS: REQ-FW-041
fn header_words(h: &PartitionHeader) -> [u32; 4] {
    [h.magic, h.version, h.crc32, h.size]
}

/// State shown by the diagnostics that no request changes.
pub struct State {
    pub found: Found,
    pub clock: hw::CoreClock,
    pub now: u32,
    pub m0_starts: u32,
}

impl State {
    // TRLC-LINKS: REQ-FW-041
    pub fn answer(
        &self,
        op: Op,
        (service, store): (&mut Service, &mut SectorStore<Card>),
        out: &mut Vec<u8>,
    ) -> Status {
        let r = match op {
            Op::Hello => {
                self.hello(out);
                Ok(())
            }
            Op::Entry(offset) => {
                let first = offset as usize / 4;
                for k in first..first + PIECE as usize / 4 {
                    put(out, &[entry::get(k)]);
                }
                Ok(())
            }
            Op::Headers => headers(&mut store.dev, out),
            Op::Crc {
                record,
                offset,
                crc,
            } => return partition_crc(&mut store.dev, (u32::from(record), offset, crc), out),
            Op::Card => card(&mut store.dev, out),
            Op::Copies => copies(service, store, out),
            Op::BootPins => {
                for (pin, port, bit) in BOOT_PINS {
                    let level = hw::read(Clock::Gpio, port) >> bit & 1;
                    put(out, &[hw::read(Clock::Scu, pin), level]);
                }
                Ok(())
            }
            Op::Loader(offset) => return loader(offset, out),
            // done by the server
            Op::Unlock => Ok(()),
        };
        r.map_or(Status::Card, |()| Status::Ok)
    }

    // TRLC-LINKS: REQ-FW-041
    fn hello(&self, out: &mut Vec<u8>) {
        let start = match self.found.no_vendor {
            None => 0,
            Some(NoVendor::SignsStay) => 0x100,
            Some(NoVendor::Vendor(e)) => e as u32,
        };
        let signs = u32::from(self.found.signs.watchdog) | u32::from(self.found.signs.marker) << 1;
        let fault = hw::shared().fault();
        let [pc, lr, status] = fault.unwrap_or_default();
        put(
            out,
            &[
                diag::VERSION,
                signs,
                start,
                self.now,
                self.m0_starts,
                u32::from(fault.is_some()),
                pc,
                lr,
                status,
            ],
        );
        let text = BUILD_ID.bytes().chain(core::iter::repeat(0));
        out.extend(text.take(diag::BUILD_LEN));
        out.extend(config().map_or([0; diag::HASH_LEN], |c| c.programs));
        put(out, &[self.clock.hz, u32::from(self.clock.is_measured)]);
    }
}

/// The headers of records 0 to 15, in this order.
// TRLC-LINKS: REQ-FW-041
fn headers(card: &mut Card, out: &mut Vec<u8>) -> Result<(), StoreError> {
    card.get()?;
    for record in 0..16 {
        let h = card.look_at_header(record);
        put(out, &[u32::from(h.is_some())]);
        put(out, &h.as_ref().map_or([0; 4], header_words));
    }
    Ok(())
}

// TRLC-LINKS: REQ-FW-041
fn partition_crc(
    card: &mut Card,
    (record, offset, mut crc): (u32, u32, u32),
    out: &mut Vec<u8>,
) -> Status {
    let Ok(h) = card.storage_header(record) else {
        return Status::Card;
    };
    let fits = card
        .partition(record)
        .is_some_and(|p| u64::from(h.size) <= p.max_image_bytes());
    let len = match crc_slice(offset, h.size) {
        Ok(n) if fits => n,
        _ => return Status::BadArgument,
    };
    // the running value starts at 0, as a finished CRC of no bytes
    let mut c = !crc;
    let r = card.data_pieces(record, (offset, len), |b| {
        c = helixlt_bsp::emmc_map::crc32_update(c, b);
    });
    if r.is_err() {
        return Status::Card;
    }
    crc = !c;
    put(out, &[len, crc, h.size, h.crc32]);
    Status::Ok
}

// TRLC-LINKS: REQ-FW-041
fn card(card: &mut Card, out: &mut Vec<u8>) -> Result<(), StoreError> {
    let i = card.get()?.emmc.info.ok_or(StoreError::Read)?;
    put(out, &[i.ocr]);
    put(out, &i.cid);
    put(out, &i.csd);
    put(out, &[i.addressing as u32, i.sectors]);
    Ok(())
}

/// States of records 0 and 1 and why each is refused, whether record 0 carries our tag, and
/// whether record 1 is the image this one was packaged with.
// TRLC-LINKS: REQ-FW-041, REQ-FW-043
fn copies(
    service: &mut Service,
    store: &mut SectorStore<Card>,
    out: &mut Vec<u8>,
) -> Result<(), StoreError> {
    store.dev.get()?;
    for r in [0, 1] {
        let state = match store.dev.copy_state(r) {
            CopyState::Valid => 0,
            CopyState::Invalid => 1,
            CopyState::Unreadable => 2,
        };
        let why = service.refusal(store, r);
        put(out, &[state, why]);
    }
    let valid = store.dev.copy_state(0) == CopyState::Valid;
    let ours = valid && store.dev.keeps_twin(0);
    let expected = config().map(|c| c.vendor);
    let vendor = expected.is_some() && store.dev.storage_header(1).ok() == expected;
    let proven = service.refusal(store, 2) != refusal::ADDRESSING;
    put(out, &[ours, vendor, proven].map(u32::from));
    Ok(())
}

/// Flash of the resident loader as it is mapped now, read twice.
// TRLC-LINKS: REQ-FW-041, REQ-FW-044
fn loader(offset: u32, out: &mut Vec<u8>) -> Status {
    let flash = FlashState {
        clocked: hw::runs(Clock::Spifi) && hw::runs(Clock::Scu),
        pins: core::array::from_fn(|k| hw::read(Clock::Scu, FLASH_PINS + 4 * k as u32)),
        stat: hw::read(Clock::Spifi, SPIFI_STAT),
        mcmd: hw::read(Clock::Spifi, SPIFI_MCMD),
    };
    if !flash.readable() {
        return Status::NotAvailable;
    }
    // SAFETY: the flash interface is in memory mode with its clock and pins set up (above), and
    // the offset is bounded by the request's check.
    let word = |k: u32| unsafe { rd_abs((FLASH + offset + 4 * k) as usize) };
    let n = PIECE / 4;
    (0..n).for_each(|k| put(out, &[word(k)]));
    let mut again = Vec::new();
    (0..n).for_each(|k| put(&mut again, &[word(k)]));
    if *out != again {
        out.clear();
        return Status::Unstable;
    }
    Status::Ok
}
