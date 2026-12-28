// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Checks and memory layout of the vendor image that this image starts (docs/rescue-image.md
//! §3, spec 02 §4). Used at packaging and again on the unit.
use crate::tag::{Finder, UPDATE_SERVICE};
use crate::word;
use core::ops::Range;
use helixlt_bsp::emmc_map::crc32_update;

/// Host image header (spec 02 §4.1).
const MAGIC: u32 = 0x230B_0C5E;
const FORMAT: u32 = 2;
const HEADER_LEN: u32 = 0x34;
const MAX_LEN: usize = 4 << 20;
const MAX_SECTIONS: usize = 8;

/// The SRAM the loader hands over to an image (spec 02 §2).
pub const HAND_OVER: Range<u32> = 0x1008_0000..0x1008_0280;
/// SDRAM of the board; more is not relied on.
pub const SDRAM: Range<u32> = 0x2800_0000..0x2880_0000;
/// Memory a section may load into (spec 02 §2).
const LOADABLE: [Range<u32>; 4] = [
    0x1000_0000..0x1002_0000,
    HAND_OVER.end..0x1009_2000,
    0x2000_0000..0x2001_0000,
    SDRAM,
];
/// The staging area: the copier with its tables and stack, then the image.
pub const COPIER_LEN: u32 = 0x1000;
const STAGING_ALIGN: u32 = 0x1000;

/// Why the vendor image is not started. The number is reported by the diagnostics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum VendorError {
    /// This image was not packaged with the constants of a vendor image.
    NotPackaged = 1,
    /// A clock is not as the loader leaves it.
    Clock = 2,
    /// The SDRAM test failed.
    Memory = 3,
    /// The card cannot be brought up or read.
    Card = 4,
    /// The storage header of record 1 is not valid.
    StorageHeader = 5,
    /// The storage CRC differs.
    StorageCrc = 6,
    /// The image header is wrong.
    Header = 7,
    /// The image CRC differs.
    Crc = 8,
    /// The chain of sections is broken.
    Chain = 9,
    /// A section loads outside the known memory, or over the hand-over area.
    Range = 10,
    /// Two sections overlap.
    Overlap = 11,
    /// The entry is not Thumb code in a section.
    Entry = 12,
    /// The image is one of ours: starting it would lead back here.
    OwnImage = 13,
    /// The image does not fit above its own sections.
    Room = 14,
}

/// Bytes of an image between two feeds of a watchdog that the loader may have left running: at a core
/// clock of 12 MHz less than 200 ms.
pub const PIECE: usize = 0x1_0000;

/// One copy of the start: `len` bytes from image offset `from` to address `to`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Section {
    pub from: u32,
    pub to: u32,
    pub len: u32,
}

impl Section {
    // TRLC-LINKS: REQ-FW-040
    fn range(&self) -> Range<u32> {
        self.to..self.to.saturating_add(self.len)
    }
}

/// A checked vendor image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Image {
    sections: [Section; MAX_SECTIONS],
    count: usize,
    pub len: u32,
    pub entry: u32,
}

// TRLC-LINKS: REQ-FW-040
fn overlap(a: &Range<u32>, b: &Range<u32>) -> bool {
    a.start < b.end && b.start < a.end
}

// TRLC-LINKS: REQ-FW-040
fn inside(a: &Range<u32>, b: &Range<u32>) -> bool {
    a.start >= b.start && a.end <= b.end
}

impl Image {
    /// Every check of the image itself: header, CRC, sections, entry.
    // TRLC-LINKS: REQ-FW-040
    pub fn check(img: &[u8]) -> Result<Self, VendorError> {
        Self::check_in_pieces(img, || ())
    }

    /// [`Self::check`]; `between` runs before each [`PIECE`] bytes that are read.
    // TRLC-LINKS: REQ-FW-040, REQ-FW-045
    pub fn check_in_pieces(img: &[u8], mut between: impl FnMut()) -> Result<Self, VendorError> {
        let len = header(img)?;
        let (head, body) = img
            .split_at_checked(HEADER_LEN as usize)
            .unwrap_or_default();
        let mut own = Finder::new(UPDATE_SERVICE);
        own.feed(head);
        let crc = body.chunks(PIECE).fold(!0, |c, piece| {
            between();
            own.feed(piece);
            crc32_update(c, piece)
        });
        if word(img, 8) != Some(!crc) {
            return Err(VendorError::Crc);
        }
        if own.found() {
            return Err(VendorError::OwnImage);
        }
        let mut me = Self {
            sections: [Section::default(); MAX_SECTIONS],
            count: 0,
            len,
            entry: word(img, 0x14).ok_or(VendorError::Header)?,
        };
        me.chain(img)?;
        let at = me.entry & !1;
        let code = me.sections().iter().any(|s| s.range().contains(&at));
        if me.entry & 1 == 0 || !code {
            return Err(VendorError::Entry);
        }
        Ok(me)
    }

    // TRLC-LINKS: REQ-FW-040
    pub fn sections(&self) -> &[Section] {
        self.sections.get(..self.count).unwrap_or_default()
    }

    /// Follow the section headers. The chain ends at the image length.
    // TRLC-LINKS: REQ-FW-040
    fn chain(&mut self, img: &[u8]) -> Result<(), VendorError> {
        let count = word(img, 0x10).ok_or(VendorError::Header)?;
        let mut at = HEADER_LEN;
        for _ in 0..count {
            let w = |k: usize| word(img, at as usize + k).ok_or(VendorError::Chain);
            let (size, to, next) = (w(0)?, w(4)?, w(8)?);
            let from = at.checked_add(12).ok_or(VendorError::Chain)?;
            let end = from.checked_add(size).ok_or(VendorError::Chain)?;
            if size == 0 || next < end || next > self.len {
                return Err(VendorError::Chain);
            }
            self.add(Section {
                from,
                to,
                len: size,
            })?;
            at = next;
        }
        if at != self.len || count == 0 {
            return Err(VendorError::Chain);
        }
        Ok(())
    }

    // TRLC-LINKS: REQ-FW-040
    fn add(&mut self, s: Section) -> Result<(), VendorError> {
        let r = s.range();
        if !s.to.is_multiple_of(4) || !LOADABLE.iter().any(|m| inside(&r, m)) {
            return Err(VendorError::Range);
        }
        if self.sections().iter().any(|o| overlap(&o.range(), &r)) {
            return Err(VendorError::Overlap);
        }
        let slot = self.sections.get_mut(self.count);
        *slot.ok_or(VendorError::Chain)? = s;
        self.count += 1;
        Ok(())
    }

    /// The copies of the start, in order, as source, target and length: the sections of the image at
    /// `image`, and last the loader's hand-over area, which stands at `saved`.
    // TRLC-LINKS: REQ-FW-040
    pub fn jobs(&self, image: u32, saved: u32) -> impl Iterator<Item = [u32; 3]> + '_ {
        let len = HAND_OVER.end - HAND_OVER.start;
        let sections = self.sections().iter();
        sections
            .map(move |s| [image + s.from, s.to, s.len])
            .chain([[saved, HAND_OVER.start, len]])
    }

    /// The staging address for this image: above its last SDRAM section.
    // TRLC-LINKS: REQ-FW-040
    pub fn staging(&self) -> Result<u32, VendorError> {
        let top = self
            .sections()
            .iter()
            .map(|s| s.range().end)
            .filter(|&e| e > SDRAM.start)
            .fold(SDRAM.start, u32::max);
        let at = top.next_multiple_of(STAGING_ALIGN);
        self.fits(at).map(|()| at)
    }

    /// Whether copier and image can be staged at `at`: inside SDRAM, above every section there.
    // TRLC-LINKS: REQ-FW-040
    pub fn fits(&self, at: u32) -> Result<(), VendorError> {
        let area = staging_area(at, self.len).ok_or(VendorError::Room)?;
        let below = |s: &Section| !SDRAM.contains(&s.to) || s.range().end <= at;
        if self.sections().iter().all(below) && inside(&area, &SDRAM) {
            Ok(())
        } else {
            Err(VendorError::Room)
        }
    }
}

/// The staging area at `at` for an image of `len` bytes, if it is aligned and inside SDRAM.
// TRLC-LINKS: REQ-FW-040
pub fn staging_area(at: u32, len: u32) -> Option<Range<u32>> {
    let end = at
        .checked_add(COPIER_LEN)?
        .checked_add(len)?
        .checked_next_multiple_of(4)?;
    let area = at..end;
    (at.is_multiple_of(STAGING_ALIGN) && inside(&area, &SDRAM)).then_some(area)
}

/// The fixed fields; returns the image length.
// TRLC-LINKS: REQ-FW-040
fn header(img: &[u8]) -> Result<u32, VendorError> {
    let len = u32::try_from(img.len()).map_err(|_| VendorError::Header)?;
    let fixed = [
        (0x00, MAGIC),
        (0x04, len),
        (0x0C, FORMAT),
        (0x24, 0),
        (0x28, 0),
        (0x2C, 0),
    ];
    if img.len() > MAX_LEN || !fixed.iter().all(|&(at, v)| word(img, at) == Some(v)) {
        return Err(VendorError::Header);
    }
    Ok(len)
}

/// Images for the tests of this crate.
#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use helixlt_bsp::emmc_map::crc32;

    /// A host image with sections `(address, bytes)`.
    pub fn image(entry: u32, sections: &[(u32, Vec<u8>)]) -> Vec<u8> {
        let mut img = vec![0u8; HEADER_LEN as usize];
        for (to, data) in sections {
            let size = u32::try_from(data.len()).unwrap();
            let next = u32::try_from(img.len() + 12 + data.len()).unwrap();
            for v in [size, *to, next] {
                img.extend(v.to_le_bytes());
            }
            img.extend(data);
        }
        let count = u32::try_from(sections.len()).unwrap();
        let len = u32::try_from(img.len()).unwrap();
        for (at, v) in [
            (0, MAGIC),
            (4, len),
            (0x0C, FORMAT),
            (0x10, count),
            (0x14, entry),
            (0x18, 0x1008_0300),
            (0x1C, 0x20),
        ] {
            put(&mut img, at, v);
        }
        seal(&mut img);
        img
    }

    pub fn put(img: &mut [u8], at: usize, v: u32) {
        img[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    pub fn seal(img: &mut [u8]) {
        let c = crc32(&img[HEADER_LEN as usize..]);
        put(img, 8, c);
    }

    /// Sections in every kind of memory.
    pub fn typical() -> Vec<u8> {
        let sections = [
            (0x1000_0000, vec![1; 0x400]),
            (0x1008_8000, vec![2; 0x33]),
            (0x2800_0000, vec![3; 0x2001]),
            (0x2000_0000, vec![4; 0x100]),
        ];
        image(0x1000_0101, &sections)
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    // TRLC-LINKS: REQ-FW-040
    #[test]
    fn a_good_image() {
        let img = typical();
        let i = Image::check(&img).unwrap();
        assert_eq!(i.entry, 0x1000_0101);
        let want = [
            (0x1000_0000, 0x400, 1),
            (0x1008_8000, 0x33, 2),
            (0x2800_0000, 0x2001, 3),
            (0x2000_0000, 0x100, 4),
        ];
        assert_eq!(i.sections().len(), want.len());
        for (s, (to, len, fill)) in i.sections().iter().zip(want) {
            assert_eq!((s.to, s.len), (to, len));
            let from = s.from as usize;
            assert!(img[from..from + len as usize].iter().all(|&b| b == fill));
        }
        assert_eq!(i.staging(), Ok(0x2800_3000));
    }

    // TRLC-LINKS: REQ-FW-040
    #[test]
    fn copies_of_the_start() {
        let i = Image::check(&typical()).unwrap();
        let jobs: Vec<_> = i.jobs(0x2810_0000, 0x280F_0200).collect();
        assert_eq!(jobs.len(), 5);
        assert_eq!(jobs[0], [0x2810_0040, 0x1000_0000, 0x400]);
        assert_eq!(jobs[4], [0x280F_0200, 0x1008_0000, 0x280], "hand-over area");
    }

    // TRLC-LINKS: REQ-FW-040
    #[test]
    fn header_and_crc() {
        for at in [0x00, 0x04, 0x0C, 0x24, 0x28, 0x2C] {
            let mut img = typical();
            img[at] ^= 1;
            assert_eq!(Image::check(&img), Err(VendorError::Header), "{at:#x}");
        }
        let mut img = typical();
        *img.last_mut().unwrap() ^= 1;
        assert_eq!(Image::check(&img), Err(VendorError::Crc));
        assert_eq!(Image::check(&[]), Err(VendorError::Header));
        let mut pieces = 0;
        assert!(Image::check_in_pieces(&typical(), || pieces += 1).is_ok());
        assert_eq!(
            pieces,
            (typical().len() - HEADER_LEN as usize).div_ceil(PIECE)
        );
        assert_eq!(Image::check(&typical()[..0x20]), Err(VendorError::Header));
    }

    // TRLC-LINKS: REQ-FW-040
    #[test]
    fn sections() {
        let code = (0x1000_0000, vec![0; 0x400]);
        let with = |to: u32, len: usize| {
            Image::check(&image(0x1000_0001, &[code.clone(), (to, vec![0; len])])).err()
        };
        use VendorError::{Overlap, Range};
        assert_eq!(with(0x1001_FF00, 0x100), None, "the last of bank 1");
        assert_eq!(with(0x1001_FF00, 0x101), Some(Range));
        assert_eq!(with(0x1008_0280, 4), None, "just above the hand-over area");
        assert_eq!(with(0x1008_027C, 8), Some(Range));
        assert_eq!(with(0x1008_0000, 4), Some(Range));
        assert_eq!(with(0x1009_1FFC, 5), Some(Range));
        assert_eq!(with(0x2000_FFFC, 5), Some(Range));
        assert_eq!(with(0x27FF_FFFC, 8), Some(Range));
        assert_eq!(with(0x4005_3100, 4), Some(Range), "a register");
        assert_eq!(with(0xFFFF_FFFC, 8), Some(Range));
        assert_eq!(with(0x2000_0002, 4), Some(Range), "not aligned");
        assert_eq!(with(0x1000_03FC, 8), Some(Overlap));
        assert_eq!(with(0x1000_0400, 8), None, "adjacent");
    }

    // TRLC-LINKS: REQ-FW-040
    #[test]
    fn chain_and_entry() {
        let bad = |at: usize, v: u32| {
            let mut img = typical();
            put(&mut img, at, v);
            seal(&mut img);
            Image::check(&img).err()
        };
        use VendorError::{Chain, Entry};
        assert_eq!(bad(0x34, 0), Some(Chain), "empty section");
        assert_eq!(bad(0x34, u32::MAX), Some(Chain));
        assert_eq!(bad(0x3C, 0x34), Some(Chain), "a loop");
        assert_eq!(bad(0x3C, u32::MAX), Some(Chain));
        assert_eq!(bad(0x10, 3), Some(Chain), "not all sections");
        assert_eq!(bad(0x10, 5), Some(Chain), "one too many");
        assert_eq!(bad(0x10, 0), Some(Chain));
        assert_eq!(bad(0x14, 0x1000_0100), Some(Entry), "no Thumb bit");
        assert_eq!(bad(0x14, 0x1000_0401), Some(Entry), "outside");
        let many: Vec<_> = (0..9)
            .map(|k| (0x2800_0000 + k * 16, vec![0; 16]))
            .collect();
        assert_eq!(Image::check(&image(0x2800_0001, &many)), Err(Chain));
    }

    // TRLC-LINKS: REQ-FW-040
    #[test]
    fn never_an_image_of_ours() {
        let img = image(0x1000_0001, &[(0x1000_0000, UPDATE_SERVICE.to_vec())]);
        assert_eq!(Image::check(&img), Err(VendorError::OwnImage));
    }

    // TRLC-LINKS: REQ-FW-040
    #[test]
    fn staging() {
        let i = Image::check(&typical()).unwrap();
        assert_eq!(i.fits(0x2800_3000), Ok(()));
        assert_eq!(
            i.fits(0x2800_2000),
            Err(VendorError::Room),
            "over a section"
        );
        assert_eq!(i.fits(0x2800_3004), Err(VendorError::Room), "not aligned");
        assert_eq!(i.fits(0x1000_0000), Err(VendorError::Room));
        assert_eq!(i.fits(0x287F_F000), Err(VendorError::Room), "past the end");
        assert_eq!(i.fits(0xFFFF_F000), Err(VendorError::Room));
        let high = image(
            0x1000_0001,
            &[(0x1000_0000, vec![0; 16]), (0x287F_E000, vec![0; 0x100])],
        );
        let high = Image::check(&high).unwrap();
        assert_eq!(high.staging(), Err(VendorError::Room), "no room above");
        let none = image(0x1000_0001, &[(0x1000_0000, vec![0; 16])]);
        assert_eq!(Image::check(&none).unwrap().staging(), Ok(SDRAM.start));
        assert_eq!(staging_area(0x2800_3000, 5), Some(0x2800_3000..0x2800_4008));
    }
}
