// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Claim and release of the USB-drive region (usb-drive.md §2–4): uniformity check of the
//! whole region before first use, the two drive descriptors, the FAT32 format.
//!
//! The region window passed in is `USB_DRIVE_REGION` (0x222000, 0x81000 sectors); all
//! offsets here are relative to it.
use crate::fat::{self, Geometry};
use crate::{BlockDev, Error, SECTOR};
use alloc::vec;
use ohfw_proto::crc::crc32;

pub const REGION_FIRST: u32 = 0x22_2000;
pub const REGION_SECTORS: u32 = 0x8_1000;
pub const VOLUME_FIRST: u32 = 0x22_2800;
pub const VOLUME_SECTORS: u32 = 0x7_F800;
/// Offsets of the two descriptor copies and of the volume in the region.
pub const DESC_PRIMARY: u32 = 0;
pub const DESC_COPY: u32 = REGION_SECTORS - 1;
pub const VOLUME_OFFSET: u32 = VOLUME_FIRST - REGION_FIRST;
pub const MAGIC: [u8; 8] = *b"OHDRIVE\0";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Descriptor {
    pub fill: u8,
    pub state: u32,
}

impl Descriptor {
    // TRLC-LINKS: REQ-FW-082, REQ-FW-083
    pub fn encode(&self) -> [u8; SECTOR] {
        let mut b = [0u8; SECTOR];
        b[..8].copy_from_slice(&MAGIC);
        let w =
            |b: &mut [u8; SECTOR], o: usize, v: u32| b[o..o + 4].copy_from_slice(&v.to_le_bytes());
        w(&mut b, 0x08, 1);
        w(&mut b, 0x0C, REGION_FIRST);
        w(&mut b, 0x10, REGION_SECTORS);
        w(&mut b, 0x14, VOLUME_FIRST);
        w(&mut b, 0x18, VOLUME_SECTORS);
        w(&mut b, 0x1C, self.fill as u32);
        w(&mut b, 0x20, self.state);
        let c = crc32(&b[..0x1FC]);
        w(&mut b, 0x1FC, c);
        b
    }
    // TRLC-LINKS: REQ-FW-082, REQ-FW-083
    pub fn decode(b: &[u8]) -> Option<Self> {
        let ok = b[..8] == MAGIC && Self::fields_match(b) && le32(b, 0x1C) <= 0xFF;
        ok.then(|| Descriptor {
            fill: le32(b, 0x1C) as u8,
            state: le32(b, 0x20),
        })
    }
    /// The fixed fields (version and the region layout), in order, then the CRC.
    // TRLC-LINKS: REQ-FW-082, REQ-FW-083
    fn fields_match(b: &[u8]) -> bool {
        const FIXED: [(usize, u32); 5] = [
            (0x08, 1),
            (0x0C, REGION_FIRST),
            (0x10, REGION_SECTORS),
            (0x14, VOLUME_FIRST),
            (0x18, VOLUME_SECTORS),
        ];
        FIXED.iter().all(|&(o, v)| le32(b, o) == v) && le32(b, 0x1FC) == crc32(&b[..0x1FC])
    }
}

/// The little-endian u32 at `o`.
// TRLC-LINKS: REQ-FW-082, REQ-FW-083
fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClaimError {
    Io,
    /// Device too small (SEC_COUNT below the end of the mapped area).
    Capacity,
    /// The region holds data: first non-uniform sector (region-relative), nothing written.
    NotUniform(u32),
}

/// Find a valid descriptor; repair a damaged copy from the other.
// TRLC-LINKS: REQ-FW-082, REQ-FW-083
pub fn check<D: BlockDev>(dev: &mut D) -> Result<Option<Descriptor>, Error> {
    let mut a = [0u8; SECTOR];
    let mut b = [0u8; SECTOR];
    let read = [dev.read(DESC_PRIMARY, &mut a), dev.read(DESC_COPY, &mut b)];
    let found = [Descriptor::decode(&a), Descriptor::decode(&b)];
    match found {
        // a copy that cannot be mended is tried again at the next start: the other one is enough
        [Some(_), None] => drop(dev.write(DESC_COPY, &a)),
        [None, Some(_)] => drop(dev.write(DESC_PRIMARY, &b)),
        [Some(_), Some(_)] => {}
        // one that cannot be read may say that the region is in use
        [None, None] => read.into_iter().collect::<Result<(), _>>()?,
    }
    Ok(found.into_iter().flatten().next())
}

/// Claim procedure (usb-drive.md §4): capacity, uniformity of the whole region, descriptor
/// copy then primary, then the FAT32 format of the volume. `device_sectors` is EXT_CSD
/// SEC_COUNT, `vol_id` the volume ID of the format. `progress` gets region sectors checked so
/// far (for the screen).
// TRLC-LINKS: REQ-FW-082, REQ-FW-083
pub fn claim<D: BlockDev>(
    dev: &mut D,
    (device_sectors, vol_id): (u32, u32),
    progress: impl FnMut(u32),
) -> Result<Descriptor, ClaimError> {
    if device_sectors < 0x3B_7607 || dev.sectors() < REGION_SECTORS {
        return Err(ClaimError::Capacity);
    }
    let fill = uniform_fill(dev, progress)?;
    let d = Descriptor { fill, state: 1 };
    let e = d.encode();
    dev.write(DESC_COPY, &e).map_err(|_| ClaimError::Io)?;
    dev.write(DESC_PRIMARY, &e).map_err(|_| ClaimError::Io)?;
    format_volume(dev, vol_id)?;
    Ok(d)
}

/// The FAT32 format of the drive volume.
// TRLC-LINKS: REQ-FW-083
fn format_volume<D: BlockDev>(dev: &mut D, vol_id: u32) -> Result<(), ClaimError> {
    fat::format(&mut volume(dev), &Geometry::DRIVE, vol_id).map_err(|_| ClaimError::Io)
}

/// The window of the volume in the region.
// TRLC-LINKS: REQ-FW-083
fn volume<D: BlockDev>(dev: &mut D) -> Sub<'_, D> {
    Sub {
        dev,
        first: VOLUME_OFFSET,
        sectors: VOLUME_SECTORS,
    }
}

/// Read the whole region and return the byte every sector is filled with (0 for an empty
/// region), or the first sector that differs.
// TRLC-LINKS: REQ-FW-082
fn uniform_fill<D: BlockDev>(dev: &mut D, mut progress: impl FnMut(u32)) -> Result<u8, ClaimError> {
    const CHUNK: u32 = 64;
    const { assert!(REGION_SECTORS.is_multiple_of(CHUNK)) };
    let mut buf = vec![0u8; CHUNK as usize * SECTOR];
    let mut fill = None;
    let mut lba = 0;
    while lba < REGION_SECTORS {
        let b = &mut buf[..];
        dev.read(lba, b).map_err(|_| ClaimError::Io)?;
        for d in [DESC_PRIMARY, DESC_COPY]
            .into_iter()
            .filter(|d| (lba..lba + CHUNK).contains(d))
        {
            mask_own_descriptor(b, ((d - lba) as usize) * SECTOR, fill);
        }
        let f = *fill.get_or_insert(b[0]);
        if let Some(i) = b.iter().position(|&x| x != f) {
            return Err(ClaimError::NotUniform(lba + (i / SECTOR) as u32));
        }
        lba += CHUNK;
        if lba % 0x1000 == 0 {
            progress(lba);
        }
    }
    Ok(fill.unwrap_or(0))
}

/// A descriptor sector (at byte `o` of the chunk `b`) holding (the start of) our own
/// descriptor is a claim cut short by a power loss: it does not count against uniformity, so
/// it is overwritten with the fill (found so far, else a neighbouring sector's first byte).
// TRLC-LINKS: REQ-FW-082
fn mask_own_descriptor(b: &mut [u8], o: usize, fill: Option<u8>) {
    if b[o..o + 8] != MAGIC {
        return;
    }
    let neighbour = if o == 0 {
        b.get(SECTOR).copied()
    } else {
        Some(b[0])
    };
    let v = fill.or(neighbour).unwrap_or(0);
    b[o..o + SECTOR].fill(v);
}

/// What [`open`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opened {
    /// Descriptor valid, volume mounts.
    Ready(Descriptor),
    /// The first sector of the volume was no boot sector and is written again from its copy.
    Mended(Descriptor),
    /// The format of a claim was cut short: formatted again. Nothing was in the volume yet.
    Reformatted(Descriptor),
    /// The region is ours, but its volume is damaged or of another kind. It is left as it is: a computer may
    /// save what is in it, or format it.
    Damaged(Descriptor),
    /// The region is ours, but the volume cannot be read now. Nothing is written.
    Unreadable(Descriptor),
    /// First use: claimed and formatted.
    Claimed(Descriptor),
}

/// How often a device is asked before it counts as unable. Assumed: a fault that passes is gone by then.
const TRIES: usize = 3;

/// The answer of a device that may fail once and again.
// TRLC-LINKS: REQ-FW-375
fn patiently<T>(mut ask: impl FnMut() -> Result<T, Error>) -> Result<T, Error> {
    let early = (1..TRIES).find_map(|_| ask().ok());
    early.map_or_else(ask, Ok)
}

/// Start-up: use the claimed region, finish an interrupted claim, or claim it.
/// `media` is `(device_sectors, vol_id)` as for [`claim`].
// TRLC-LINKS: REQ-FW-082, REQ-FW-083, REQ-FW-375
pub fn open<D: BlockDev>(
    dev: &mut D,
    media: (u32, u32),
    progress: impl FnMut(u32),
) -> Result<Opened, ClaimError> {
    let Some(d) = patiently(|| check(dev)).map_err(|_| ClaimError::Io)? else {
        return claim(dev, media, progress).map(Opened::Claimed);
    };
    let state = patiently(|| look(&mut volume(dev), d.fill));
    if state == Ok(State::Unfinished) {
        format_volume(dev, media.1)?;
        return Ok(Opened::Reformatted(d));
    }
    Ok(match state {
        Ok(State::Good) => Opened::Ready(d),
        Ok(State::Mended) => Opened::Mended(d),
        Ok(_) => Opened::Damaged(d),
        Err(_) => Opened::Unreadable(d),
    })
}

/// What is in the place of the volume.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Good,
    Mended,
    Unfinished,
    Damaged,
}

/// Look at the volume; only its first sector may be written, from its copy.
// TRLC-LINKS: REQ-FW-083, REQ-FW-375
fn look<D: BlockDev>(vol: &mut D, fill: u8) -> Result<State, Error> {
    match fat::Volume::mount(vol) {
        Ok(_) => return Ok(State::Good),
        Err(Error::NotFormatted) => {}
        Err(e) => return Err(e),
    }
    if fat::mend_boot(vol)? {
        return Ok(State::Mended);
    }
    let is_unfinished = fat::is_unfinished(vol, &Geometry::DRIVE, fill)?;
    Ok(if is_unfinished {
        State::Unfinished
    } else {
        State::Damaged
    })
}

/// Release (usb-drive.md §4): the recorded fill over the whole region, descriptors last.
// TRLC-LINKS: REQ-FW-083
pub fn release<D: BlockDev>(dev: &mut D, d: &Descriptor) -> Result<(), Error> {
    let buf = vec![d.fill; 64 * SECTOR];
    let mut lba = 1;
    while lba < DESC_COPY {
        let n = 64.min(DESC_COPY - lba);
        dev.write(lba, &buf[..n as usize * SECTOR])?;
        lba += n;
    }
    dev.write(DESC_COPY, &buf[..SECTOR])?;
    dev.write(DESC_PRIMARY, &buf[..SECTOR])
}

/// A sub-window of a device (bounds checked before the offset is added).
#[derive(Debug)]
pub struct Sub<'a, D: BlockDev> {
    pub dev: &'a mut D,
    pub first: u32,
    pub sectors: u32,
}

impl<D: BlockDev> BlockDev for Sub<'_, D> {
    // TRLC-LINKS: REQ-FW-083
    fn sectors(&self) -> u32 {
        self.sectors
    }
    // TRLC-LINKS: REQ-FW-083
    fn read(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), Error> {
        let n = (buf.len() / SECTOR) as u64;
        if lba as u64 + n > self.sectors as u64 {
            return Err(Error::Range);
        }
        self.dev.read(self.first + lba, buf)
    }
    // TRLC-LINKS: REQ-FW-083
    fn write(&mut self, lba: u32, buf: &[u8]) -> Result<(), Error> {
        let n = (buf.len() / SECTOR) as u64;
        if lba as u64 + n > self.sectors as u64 {
            return Err(Error::Range);
        }
        self.dev.write(self.first + lba, buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fat::tests::has;
    use crate::RamDev;
    use core::ops::Range;

    #[test]
    // TRLC-LINKS: REQ-FW-083
    fn claim_formats_and_release_restores() {
        let mut dev = RamDev::new(REGION_SECTORS, 0xFF);
        assert_eq!(check(&mut dev).unwrap(), None);
        let d = claim(&mut dev, (0x76_0000, 1), |_| {}).unwrap();
        assert_eq!(d.fill, 0xFF);
        assert_eq!(check(&mut dev).unwrap(), Some(d));
        {
            let mut vol = volume(&mut dev);
            let mut v = fat::Volume::mount(&mut vol).unwrap();
            assert!(has(&mut v, "IRS"));
        }
        // damaged primary is repaired from the copy
        dev.data[5] ^= 1;
        assert_eq!(check(&mut dev).unwrap(), Some(d));
        assert_eq!(dev.data[5], b"OHDRIVE\0"[5]);
        release(&mut dev, &d).unwrap();
        assert!(dev.data.iter().all(|&b| b == 0xFF));
    }

    /// A power cut at every write of the claim (the cut write torn), then a restart: the
    /// region always ends up claimed with a mountable volume.
    #[test]
    // TRLC-LINKS: REQ-FW-082, REQ-FW-083
    fn claim_survives_a_power_cut_at_any_write() {
        let total_writes = {
            let mut dev = RamDev::new(REGION_SECTORS, 0);
            claim(&mut dev, (0x76_0000, 1), |_| {}).unwrap();
            dev.writes
        };
        assert!(total_writes > 100);
        // every early write, then a stride through the format
        let cuts: vec::Vec<u32> = (1..40)
            .chain((40..total_writes).step_by(if cfg!(debug_assertions) { 997 } else { 97 }))
            .chain([total_writes])
            .collect();
        for cut in cuts {
            let mut dev = RamDev::new(REGION_SECTORS, 0);
            dev.tear_at = Some(cut);
            let _ = claim(&mut dev, (0x76_0000, 1), |_| {});
            dev.tear_at = None;
            // the torn write may have left non-uniform data only if a descriptor was written
            let r = open(&mut dev, (0x76_0000, 1), |_| {});
            assert!(r.is_ok(), "cut at write {cut}: {r:?}");
            let mut vol = volume(&mut dev);
            let mut v = fat::Volume::mount(&mut vol).unwrap();
            assert!(has(&mut v, "SOUNDS"), "cut at write {cut}");
        }
    }

    /// A device that refuses reads of the sectors `bad`, `left` times.
    #[derive(Debug)]
    struct Faulty(RamDev, Range<u32>, u32);

    impl BlockDev for Faulty {
        // TRLC-LINKS: REQ-FW-375
        fn sectors(&self) -> u32 {
            self.0.sectors()
        }
        // TRLC-LINKS: REQ-FW-375
        fn read(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), Error> {
            let end = lba + (buf.len() / SECTOR) as u32;
            if self.2 > 0 && lba.max(self.1.start) < end.min(self.1.end) {
                self.2 -= 1;
                return Err(Error::Io);
            }
            self.0.read(lba, buf)
        }
        // TRLC-LINKS: REQ-FW-375
        fn write(&mut self, lba: u32, buf: &[u8]) -> Result<(), Error> {
            self.0.write(lba, buf)
        }
    }

    const MEDIA: (u32, u32) = (0x76_0000, 1);

    /// A region that was claimed, with the descriptor.
    // TRLC-LINKS: REQ-FW-375
    fn claimed() -> (RamDev, Descriptor) {
        let mut dev = RamDev::new(REGION_SECTORS, 0xFF);
        let d = claim(&mut dev, MEDIA, |_| {}).unwrap();
        dev.writes = 0;
        (dev, d)
    }

    #[test]
    // TRLC-LINKS: REQ-FW-375
    fn a_region_that_cannot_be_read_keeps_what_it_has() {
        const ALWAYS: u32 = u32::MAX;
        let (dev, d) = claimed();
        let (vol, all) = (VOLUME_OFFSET, REGION_SECTORS);
        let ready = Ok(Opened::Ready(d));
        let cases = [
            (0..all, ALWAYS, Err(ClaimError::Io)),
            (0..1, ALWAYS, ready),
            (all - 1..all, ALWAYS, ready),
            // the copy of the boot sector takes its place
            (vol..vol + 1, ALWAYS, ready),
            (vol..vol + 7, ALWAYS, Ok(Opened::Unreadable(d))),
            // a fault that passes
            (vol..vol + 7, 4, ready),
        ];
        for (bad, times, want) in cases {
            let mut faulty = Faulty(dev.clone(), bad.clone(), times);
            assert_eq!(open(&mut faulty, MEDIA, |_| {}), want, "{bad:?}");
            // (a descriptor that cannot be read is written again, as it was)
            assert!(faulty.0.data == dev.data, "{bad:?}, {times} times");
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-375
    fn a_new_region_that_cannot_be_read_is_not_claimed() {
        let dev = RamDev::new(REGION_SECTORS, 0);
        let last = REGION_SECTORS - 1;
        for bad in [0, 0x4000, last].map(|n| n..n + 1) {
            let mut dev = Faulty(dev.clone(), bad.clone(), u32::MAX);
            let r = open(&mut dev, MEDIA, |_| {});
            assert_eq!((r, dev.0.writes), (Err(ClaimError::Io), 0), "{bad:?}");
        }
    }

    /// Put `bytes` at `at` of sector `lba` of the volume.
    // TRLC-LINKS: REQ-FW-375
    fn put(dev: &mut RamDev, (lba, at): (u32, usize), bytes: &[u8]) {
        let at = (VOLUME_OFFSET + lba) as usize * SECTOR + at;
        dev.data[at..at + bytes.len()].copy_from_slice(bytes);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-375
    fn a_volume_that_is_damaged_or_of_a_computer_is_not_written() {
        type Harm = fn(&mut RamDev);
        let harms: [Harm; 4] = [
            // another file system
            |dev| put(dev, (0, 82), b"NTFS "),
            // both boot sectors are gone, but files are in use
            |dev| {
                put(dev, (0, 0), &[0; SECTOR]);
                put(dev, (6, 0), &[0; SECTOR]);
                put(dev, (Geometry::DRIVE.reserved, 28), &[0xFF; 4]);
            },
            // the first one is gone, and the copy is of a larger volume
            |dev| {
                put(dev, (0, 0), &[0; SECTOR]);
                put(dev, (6, 35), &[1]);
            },
            |dev| put(dev, (0, 13), &[0]),
        ];
        for (n, harm) in harms.into_iter().enumerate() {
            let (mut dev, d) = claimed();
            harm(&mut dev);
            let r = open(&mut dev, MEDIA, |_| {});
            assert_eq!((r, dev.writes), (Ok(Opened::Damaged(d)), 0), "{n}");
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-375
    fn a_lost_first_sector_comes_back_from_its_copy() {
        for lost in [0, 0xFF, 0x3C] {
            let (mut dev, d) = claimed();
            let good = dev.data.clone();
            put(&mut dev, (0, 0), &[lost; SECTOR]);
            let r = open(&mut dev, MEDIA, |_| {});
            assert_eq!((r, dev.writes), (Ok(Opened::Mended(d)), 1), "{lost}");
            assert!(dev.data == good, "{lost}");
        }
    }

    /// A region that was split otherwise: its volume still counts sectors that are the store's here.
    #[test]
    // TRLC-LINKS: REQ-FW-082
    fn a_volume_of_another_size_is_refused_untouched() {
        let mut dev = RamDev::new(REGION_SECTORS, 0);
        claim(&mut dev, (0x76_0000, 1), |_| {}).unwrap();
        for at in [0, DESC_COPY as usize].map(|n| n * SECTOR) {
            let b = &mut dev.data[at..at + SECTOR];
            b[0x18..0x1C].copy_from_slice(&0x8_0000u32.to_le_bytes());
            let sum = crc32(&b[..0x1FC]);
            b[0x1FC..].copy_from_slice(&sum.to_le_bytes());
        }
        let before = dev.clone();
        let r = open(&mut dev, (0x76_0000, 1), |_| {});
        assert!(matches!(r, Err(ClaimError::NotUniform(_))), "{r:?}");
        assert!(dev.data == before.data && dev.writes == before.writes);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-082
    fn non_uniform_region_is_refused_untouched() {
        let mut dev = RamDev::new(REGION_SECTORS, 0);
        dev.data[0x1234 * SECTOR + 7] = 1;
        assert_eq!(
            claim(&mut dev, (0x76_0000, 1), |_| {}),
            Err(ClaimError::NotUniform(0x1234))
        );
        assert_eq!(dev.writes, 0);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-082
    fn a_device_has_to_hold_the_vendor_layout() {
        let claimed = |sectors| claim(&mut RamDev::new(REGION_SECTORS, 0), (sectors, 1), |_| {});
        assert_eq!(claimed(0x3B_7606), Err(ClaimError::Capacity));
        assert!(claimed(0x3B_7607).is_ok());
    }
}
