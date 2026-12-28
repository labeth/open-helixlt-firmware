// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The configuration block: constants from the owner's vendor image, written into the rescue
//! image at packaging. The build leaves the block empty.
use crate::diag::HASH_LEN;
use crate::vendor::{Image, VendorError};
use crate::word;
use helixlt_bsp::emmc_map::{crc32, PartitionHeader};

/// Bytes of the block.
pub const LEN: usize = 64;
const MAGIC: u32 = 0x4746_4352;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    /// Where copier and vendor image are staged in SDRAM.
    pub staging: u32,
    /// The storage header record 1 is expected to have.
    pub vendor: PartitionHeader,
    /// SHA-256 of this image as it was built, before the vendor's constants were written into it.
    pub programs: [u8; HASH_LEN],
}

impl Config {
    /// The constants for `image`, stored with `header`, and the hash of our `programs`; fails if
    /// the image cannot be started.
    // TRLC-LINKS: REQ-FW-023, REQ-FW-040
    pub fn of(
        (header, image): (PartitionHeader, &[u8]),
        programs: [u8; HASH_LEN],
    ) -> Result<Self, VendorError> {
        if Some(header.size) != u32::try_from(image.len()).ok() {
            return Err(VendorError::StorageHeader);
        }
        if header.crc32 != crc32(image) {
            return Err(VendorError::StorageCrc);
        }
        Ok(Self {
            staging: Image::check(image)?.staging()?,
            vendor: header,
            programs,
        })
    }

    // TRLC-LINKS: REQ-FW-023
    pub fn to_bytes(self) -> [u8; LEN] {
        let h = self.vendor;
        let words = [MAGIC, self.staging, h.magic, h.version, h.crc32, h.size];
        let words = words.iter().flat_map(|w| w.to_le_bytes());
        let mut b = [0; LEN];
        for (d, s) in b.iter_mut().zip(words.chain(self.programs)) {
            *d = s;
        }
        let c = crc32(b.get(..LEN - 4).unwrap_or_default());
        for (d, s) in b.iter_mut().skip(LEN - 4).zip(c.to_le_bytes()) {
            *d = s;
        }
        b
    }

    /// `None` for the empty block of a build that was not packaged.
    // TRLC-LINKS: REQ-FW-040
    pub fn parse(b: &[u8; LEN]) -> Option<Self> {
        let sum = crc32(b.get(..LEN - 4)?);
        if word(b, 0)? != MAGIC || word(b, LEN - 4)? != sum {
            return None;
        }
        Some(Self {
            staging: word(b, 4)?,
            vendor: PartitionHeader::parse(b.get(8..24)?),
            programs: *b.get(24..)?.first_chunk()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vendor::testing::typical;
    use helixlt_bsp::emmc_map::HEADER_MAGIC;

    // TRLC-LINKS: REQ-FW-023, REQ-FW-040
    #[test]
    fn round_trip_and_refusals() {
        let img = typical();
        let h = PartitionHeader {
            magic: HEADER_MAGIC,
            version: 7,
            crc32: crc32(&img),
            size: u32::try_from(img.len()).unwrap(),
        };
        let c = Config::of((h, &img), [0xA5; HASH_LEN]).unwrap();
        assert_eq!(c.staging, 0x2800_3000);
        let b = c.to_bytes();
        assert_eq!(Config::parse(&b), Some(c));
        for k in 0..LEN {
            let mut bad = b;
            bad[k] ^= 4;
            assert_eq!(Config::parse(&bad), None, "byte {k}");
        }
        assert_eq!(Config::parse(&[0; LEN]), None);
        assert_eq!(Config::parse(&[0xFF; LEN]), None);
        let size = PartitionHeader { size: 1, ..h };
        assert_eq!(
            Config::of((size, &img), [0; HASH_LEN]),
            Err(VendorError::StorageHeader)
        );
        let crc = PartitionHeader { crc32: 1, ..h };
        assert_eq!(
            Config::of((crc, &img), [0; HASH_LEN]),
            Err(VendorError::StorageCrc)
        );
    }
}
