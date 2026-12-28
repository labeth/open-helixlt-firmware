// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M0
//! USB mass storage, Bulk-Only Transport (USB MSC BOT 1.0) with the SCSI commands hosts use
//! for a removable disk (SPC/SBC), for the USB drive volume (usb-drive.md).
//!
//! Every READ/WRITE is checked against the volume size *before* any sector is touched
//! (`lba < sectors && count <= sectors - lba`, 64-bit), answering ILLEGAL REQUEST / LOGICAL
//! BLOCK ADDRESS OUT OF RANGE otherwise (usb-drive.md §2 point 2). The M4 side applies the BSP
//! window again.

pub const CBW_LEN: usize = 31;
pub const CSW_LEN: usize = 13;
pub const SECTOR: u32 = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cbw {
    pub tag: u32,
    pub length: u32,
    pub dir_in: bool,
    pub lun: u8,
    pub cb: [u8; 16],
    pub cb_len: u8,
}

impl Cbw {
    // TRLC-LINKS: REQ-FW-083
    pub fn parse(b: &[u8]) -> Option<Self> {
        if b.len() != CBW_LEN || b[..4] != *b"USBC" {
            return None;
        }
        let mut cb = [0u8; 16];
        cb.copy_from_slice(&b[15..31]);
        Some(Cbw {
            tag: u32::from_le_bytes(b[4..8].try_into().unwrap()),
            length: u32::from_le_bytes(b[8..12].try_into().unwrap()),
            dir_in: b[12] & 0x80 != 0,
            lun: b[13] & 0x0F,
            cb,
            cb_len: b[14] & 0x1F,
        })
    }
}

// TRLC-LINKS: REQ-FW-083
pub fn csw(tag: u32, residue: u32, status: u8) -> [u8; CSW_LEN] {
    let mut c = [0u8; CSW_LEN];
    c[..4].copy_from_slice(b"USBS");
    c[4..8].copy_from_slice(&tag.to_le_bytes());
    c[8..12].copy_from_slice(&residue.to_le_bytes());
    c[12] = status;
    c
}

/// What the transport must do next for a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Send `n` bytes from the response buffer, then the CSW.
    DataIn(usize),
    /// Read sectors from the volume and send them, then the CSW.
    Read { lba: u32, count: u32 },
    /// Receive sectors and write them to the volume, then the CSW.
    Write { lba: u32, count: u32 },
    /// No data phase: send the CSW (status in [`Msc::status`]).
    Status,
}

/// Sense data (key, ASC, ASCQ).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sense(pub u8, pub u8, pub u8);

impl Sense {
    pub const NONE: Sense = Sense(0, 0, 0);
    pub const INVALID_OPCODE: Sense = Sense(0x05, 0x20, 0);
    pub const LBA_OUT_OF_RANGE: Sense = Sense(0x05, 0x21, 0);
    pub const INVALID_FIELD: Sense = Sense(0x05, 0x24, 0);
    pub const NOT_READY: Sense = Sense(0x02, 0x3A, 0);
    pub const WRITE_FAULT: Sense = Sense(0x03, 0x03, 0);
    pub const READ_ERROR: Sense = Sense(0x03, 0x11, 0);
}

// ENGMODEL-LINKS: IF-FW-USB-DRIVE
#[derive(Debug)]
pub struct Msc {
    pub sectors: u32,
    pub sense: Sense,
    /// CSW status of the current command (0 passed, 1 failed).
    pub status: u8,
    /// The computer ejected the medium (START STOP UNIT, LoEj, stop).
    pub ejected: bool,
    pub prevent_removal: bool,
}

/// Sectors of the drive's volume (open-helixlt-sounds `docs/usb-drive.md` §2).
pub const DRIVE_SECTORS: u32 = 0x7_F800;

impl Msc {
    // TRLC-LINKS: REQ-FW-083
    pub fn new(sectors: u32) -> Self {
        Msc {
            sectors,
            sense: Sense::NONE,
            status: 0,
            ejected: false,
            prevent_removal: false,
        }
    }

    // TRLC-LINKS: REQ-FW-083
    fn fail(&mut self, s: Sense) -> Action {
        self.sense = s;
        self.status = 1;
        Action::Status
    }

    // TRLC-LINKS: REQ-FW-084
    fn range(&mut self, lba: u32, count: u32) -> bool {
        let ok = (lba as u64) < self.sectors as u64
            && (count as u64) <= self.sectors as u64 - lba as u64;
        if !ok {
            self.sense = Sense::LBA_OUT_OF_RANGE;
            self.status = 1;
        }
        ok
    }

    /// Handle a command; `resp` receives data for `DataIn`.
    // TRLC-LINKS: REQ-FW-083, REQ-FW-084
    pub fn command(&mut self, c: &Cbw, resp: &mut [u8]) -> Action {
        self.status = 0;
        let cb = &c.cb;
        if c.lun != 0 {
            return self.fail(Sense::INVALID_FIELD);
        }
        if self.ejected && !matches!(cb[0], 0x03 | 0x12 | 0x1B) {
            return self.fail(Sense::NOT_READY);
        }
        match cb[0] {
            0x03 | 0x12 | 0x1A | 0x23 | 0x25 => {
                let answer = self.report(cb, resp);
                self.fitted(answer, c)
            }
            0x28 | 0x2A => self.transfer(c),
            _ => self.control(cb),
        }
    }

    /// An answer cut to the data phase that the computer has announced: without one it would take
    /// the data for the status (BOT §6.7).
    // TRLC-LINKS: REQ-FW-083, REQ-FW-471
    fn fitted(&mut self, answer: Action, c: &Cbw) -> Action {
        match answer {
            Action::DataIn(_) if c.length == 0 => Action::Status,
            Action::DataIn(_) if !c.dir_in => self.fail(Sense::INVALID_FIELD),
            Action::DataIn(n) => Action::DataIn(n.min(c.length as usize)),
            other => other,
        }
    }

    /// The commands that answer with data about the unit.
    // TRLC-LINKS: REQ-FW-083
    fn report(&mut self, cb: &[u8; 16], resp: &mut [u8]) -> Action {
        match cb[0] {
            0x03 => self.request_sense(cb, resp),
            0x12 => inquiry(cb, resp),
            0x1A => {
                // MODE SENSE(6): no pages, not write-protected
                resp[..4].copy_from_slice(&[3, 0, 0, 0]);
                Action::DataIn(4.min(cb[4] as usize))
            }
            0x23 => {
                // READ FORMAT CAPACITIES: one formatted descriptor
                resp[..12].fill(0);
                resp[3] = 8;
                resp[4..8].copy_from_slice(&self.sectors.to_be_bytes());
                resp[8] = 0x02;
                resp[9..12].copy_from_slice(&SECTOR.to_be_bytes()[1..]);
                Action::DataIn(12.min(be16(cb, 7) as usize))
            }
            _ => {
                // READ CAPACITY(10): last LBA, block size
                resp[..4].copy_from_slice(&(self.sectors - 1).to_be_bytes());
                resp[4..8].copy_from_slice(&SECTOR.to_be_bytes());
                Action::DataIn(8)
            }
        }
    }

    /// REQUEST SENSE (fixed format): returns the sense data and clears it.
    // TRLC-LINKS: REQ-FW-083
    fn request_sense(&mut self, cb: &[u8; 16], resp: &mut [u8]) -> Action {
        resp[..18].fill(0);
        resp[0] = 0x70;
        resp[2] = self.sense.0;
        resp[7] = 10;
        resp[12] = self.sense.1;
        resp[13] = self.sense.2;
        self.sense = Sense::NONE;
        Action::DataIn(18.min(cb[4] as usize))
    }

    /// READ(10) and WRITE(10), checked against the transfer and the volume first.
    // TRLC-LINKS: REQ-FW-083, REQ-FW-084
    // ENGMODEL-LINKS: DO-FW-DRIVE-SECTOR, EVT-COMPUTER-WRITE
    fn transfer(&mut self, c: &Cbw) -> Action {
        let cb = &c.cb;
        let (lba, count) = (be32(cb, 2), be16(cb, 7));
        if c.length != count * SECTOR || c.dir_in != (cb[0] == 0x28) {
            return self.fail(Sense::INVALID_FIELD);
        }
        if !self.range(lba, count) || count == 0 {
            return Action::Status;
        }
        if cb[0] == 0x28 {
            Action::Read { lba, count }
        } else {
            Action::Write { lba, count }
        }
    }

    /// The commands without a data phase.
    // TRLC-LINKS: REQ-FW-083
    fn control(&mut self, cb: &[u8; 16]) -> Action {
        match cb[0] {
            0x00 => Action::Status, // TEST UNIT READY
            0x1B => {
                self.start_stop(cb[4]);
                Action::Status
            }
            0x1E => {
                self.prevent_removal = cb[4] & 1 != 0;
                Action::Status
            }
            0x35 => Action::Status, // SYNCHRONIZE CACHE(10): writes are synchronous
            0x2F => Action::Status, // VERIFY(10)
            _ => self.fail(Sense::INVALID_OPCODE),
        }
    }

    /// START STOP UNIT (`b`: byte 4): LoEj with start = 0 ejects, start loads.
    // TRLC-LINKS: REQ-FW-083
    // ENGMODEL-LINKS: EVT-DRIVE-EJECT
    fn start_stop(&mut self, b: u8) {
        if b & 0x02 != 0 && b & 0x01 == 0 {
            self.ejected = true;
        } else if b & 0x01 != 0 {
            self.ejected = false;
        }
    }
}

/// INQUIRY: direct-access, removable, SPC-2.
// TRLC-LINKS: REQ-FW-083
fn inquiry(cb: &[u8; 16], resp: &mut [u8]) -> Action {
    resp[..36].fill(0);
    resp[1] = 0x80;
    resp[2] = 0x04;
    resp[3] = 0x02;
    resp[4] = 31;
    resp[8..16].copy_from_slice(b"OHFW    ");
    resp[16..32].copy_from_slice(b"Sound drive     ");
    resp[32..36].copy_from_slice(b"1.0 ");
    Action::DataIn(36.min(be16(cb, 3) as usize))
}

/// The big-endian u32 at `o` of a command block.
// TRLC-LINKS: REQ-FW-083
fn be32(cb: &[u8; 16], o: usize) -> u32 {
    u32::from_be_bytes([cb[o], cb[o + 1], cb[o + 2], cb[o + 3]])
}

/// The big-endian u16 at `o` of a command block, widened.
// TRLC-LINKS: REQ-FW-083
fn be16(cb: &[u8; 16], o: usize) -> u32 {
    u16::from_be_bytes([cb[o], cb[o + 1]]) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cbw(len: u32, dir_in: bool, cb: &[u8]) -> Cbw {
        let mut b = [0u8; CBW_LEN];
        b[..4].copy_from_slice(b"USBC");
        b[4..8].copy_from_slice(&7u32.to_le_bytes());
        b[8..12].copy_from_slice(&len.to_le_bytes());
        b[12] = if dir_in { 0x80 } else { 0 };
        b[14] = cb.len() as u8;
        b[15..15 + cb.len()].copy_from_slice(cb);
        Cbw::parse(&b).unwrap()
    }

    /// READ(10) of `n` sectors at `lba`.
    fn rd(lba: u32, n: u16) -> [u8; 10] {
        let l = lba.to_be_bytes();
        let c = n.to_be_bytes();
        [0x28, 0, l[0], l[1], l[2], l[3], 0, c[0], c[1], 0]
    }

    fn capacity_and_inquiry(m: &mut Msc, r: &mut [u8]) {
        assert_eq!(
            m.command(&cbw(8, true, &[0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0]), r),
            Action::DataIn(8)
        );
        assert_eq!(&r[..8], &[0, 0x07, 0xF7, 0xFF, 0, 0, 2, 0]);
        assert_eq!(
            m.command(&cbw(36, true, &[0x12, 0, 0, 0, 36, 0]), r),
            Action::DataIn(36)
        );
        assert_eq!(r[1], 0x80);
    }

    fn last_sectors_and_beyond(m: &mut Msc, r: &mut [u8]) {
        assert_eq!(
            m.command(&cbw(1024, true, &rd(0x7F7FE, 2)), r),
            Action::Read {
                lba: 0x7F7FE,
                count: 2
            }
        );
        assert_eq!(
            m.command(&cbw(1536, true, &rd(0x7F7FE, 3)), r),
            Action::Status
        );
        assert_eq!((m.status, m.sense), (1, Sense::LBA_OUT_OF_RANGE));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-083, REQ-FW-084
    fn capacity_inquiry_and_ranges() {
        let mut m = Msc::new(DRIVE_SECTORS);
        let mut r = [0u8; 64];
        capacity_and_inquiry(&mut m, &mut r);
        last_sectors_and_beyond(&mut m, &mut r);
        assert_eq!(
            m.command(&cbw(512, true, &rd(u32::MAX, 1)), &mut r),
            Action::Status
        );
        assert_eq!(m.status, 1);
        // REQUEST SENSE returns and clears it
        m.command(&cbw(18, true, &[0x03, 0, 0, 0, 18, 0]), &mut r);
        assert_eq!((r[2], r[12]), (5, 0x21));
        assert_eq!(m.sense, Sense::NONE);
    }

    /// READ(10) or WRITE(10) of `n` sectors at `lba`: the sectors of the volume it reaches.
    // TRLC-LINKS: REQ-FW-084
    fn reached(m: &mut Msc, (write, lba, n): (bool, u32, u16)) -> Option<(u32, u32)> {
        let mut cb = rd(lba, n);
        if write {
            cb[0] = 0x2A;
        }
        let bytes = u32::from(n).saturating_mul(SECTOR);
        match m.command(&cbw(bytes, !write, &cb), &mut [0; 64]) {
            Action::Read { lba, count } if !write => Some((lba, count)),
            Action::Write { lba, count } if write => Some((lba, count)),
            _ => None,
        }
    }

    /// Whether the storage's window sends these sectors to a firmware partition or a store.
    // TRLC-LINKS: REQ-FW-084
    fn is_foreign((lba, n): (u32, u32)) -> bool {
        use helixlt_bsp::emmc_map::{SectorWindow, PARTITIONS};
        let Some(at) = SectorWindow::USB_DRIVE.map(lba, n) else {
            return true;
        };
        let end = |first: u32, sectors: u32| first.saturating_add(sectors);
        let overlaps = |first: u32, sectors: u32| at < end(first, sectors) && first < end(at, n);
        let stores = [
            SectorWindow::FW_STORE_A,
            SectorWindow::FW_STORE_B,
            SectorWindow::FW_STORE_C,
        ];
        PARTITIONS
            .iter()
            .any(|p| overlaps(p.header, 1) || overlaps(p.data, p.capacity))
            || stores.iter().any(|w| overlaps(w.first, w.sectors))
    }

    #[test]
    // TRLC-LINKS: REQ-FW-011, REQ-FW-084
    fn the_stores_and_the_drive_share_the_region_without_overlap() {
        use helixlt_bsp::emmc_map::SectorWindow as W;
        let region = W::USB_DRIVE_REGION;
        let parts = [W::FW_STORE_B, W::USB_DRIVE, W::FW_STORE_C, W::FW_STORE_A];
        // the first and the last sector of the region say how it is split
        let mut from = region.first + 1;
        for p in parts {
            assert!(p.first >= from);
            from = p.first + p.sectors;
        }
        assert_eq!(from, region.first + region.sectors - 1);
        assert_eq!(W::USB_DRIVE.sectors, DRIVE_SECTORS);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-084
    fn no_address_of_the_drive_reaches_another_part_of_the_storage() {
        let mut m = Msc::new(DRIVE_SECTORS);
        for write in [false, true] {
            for lba in 0..DRIVE_SECTORS {
                let n = (DRIVE_SECTORS - lba).min(64);
                let r = reached(&mut m, (write, lba, n as u16));
                assert_eq!(r, Some((lba, n)));
                assert!(r.is_none_or(|r| !is_foreign(r)), "{lba:#x}");
            }
            let beyond = (0..32).map(|k| 1u32 << k).filter(|a| *a >= DRIVE_SECTORS);
            for lba in beyond.chain([DRIVE_SECTORS - 63, u32::MAX]) {
                assert_eq!(reached(&mut m, (write, lba, 64)), None, "{lba:#x}");
            }
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-083, REQ-FW-471
    fn an_answer_fits_the_announced_data_phase() {
        let mut m = Msc::new(DRIVE_SECTORS);
        let mut ask = |len, dir_in| {
            let inquiry = [0x12, 0, 0, 0, 36, 0];
            let a = m.command(&cbw(len, dir_in, &inquiry), &mut [0; 64]);
            (a, m.status)
        };
        assert_eq!(ask(36, true), (Action::DataIn(36), 0));
        assert_eq!(ask(5, true), (Action::DataIn(5), 0));
        assert_eq!(ask(0, true), (Action::Status, 0));
        assert_eq!(ask(36, false), (Action::Status, 1));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-083
    fn eject() {
        let mut m = Msc::new(100);
        let mut r = [0u8; 64];
        m.command(&cbw(0, false, &[0x1B, 0, 0, 0, 0x02, 0]), &mut r);
        assert!(m.ejected);
        assert_eq!(
            m.command(&cbw(0, false, &[0x00, 0, 0, 0, 0, 0]), &mut r),
            Action::Status
        );
        assert_eq!((m.status, m.sense), (1, Sense::NOT_READY));
    }
}
