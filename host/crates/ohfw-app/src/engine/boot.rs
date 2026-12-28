// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The engine's image on its way from the memory, and the first start of the DSPs, with bounded
//! retries.
use alloc::vec::Vec;
use ohfw_proto::crc::Crc32;

/// The engine's image while it is read: its words, and the checksum of its bytes so far.
#[derive(Debug)]
pub struct Image {
    words: Vec<u32>,
    /// Bytes that are to come.
    left: usize,
    crc: Crc32,
    /// The checksum in the header.
    want: u32,
}

/// What a piece of the image made of it.
#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    More,
    /// The stream words of the whole image.
    Done(Vec<u32>),
    /// Its checksum is wrong: a DSP must not run it.
    Damaged,
}

impl Image {
    /// An image of `size` bytes with the checksum `want`.
    // TRLC-LINKS: REQ-FW-050, REQ-FW-378
    pub fn new(size: usize, want: u32) -> Image {
        Image {
            words: Vec::with_capacity(size.div_ceil(4)),
            left: size,
            crc: Crc32::new(),
            want,
        }
    }

    /// Bytes that are to come.
    // TRLC-LINKS: REQ-FW-050
    pub fn left(&self) -> usize {
        self.left
    }

    /// The next bytes: whole words but at the end. What is behind the end does not count.
    // TRLC-LINKS: REQ-FW-050, REQ-FW-378
    // ENGMODEL-LINKS: DO-FW-ENGINE-IMAGE
    pub fn take(&mut self, bytes: &[u8]) -> Piece {
        let bytes = &bytes[..bytes.len().min(self.left)];
        self.crc.update(bytes);
        self.left -= bytes.len();
        let word = |c: &[u8]| c.iter().rev().fold(0, |w, b| w << 8 | u32::from(*b));
        self.words.extend(bytes.chunks(4).map(word));
        if self.left > 0 {
            return Piece::More;
        }
        let crc = core::mem::take(&mut self.crc).finish();
        match crc == self.want {
            true => Piece::Done(core::mem::take(&mut self.words)),
            false => Piece::Damaged,
        }
    }
}

/// Attempts of the first start before the unit runs without audio.
pub const FIRST_BOOT_TRIES: u32 = 3;

/// Boot the DSPs, up to [`FIRST_BOOT_TRIES`] times: the attempt that started them, or none.
/// `failed` hears of each failed attempt.
// TRLC-LINKS: REQ-FW-050, REQ-FW-058
// ENGMODEL-LINKS: TR-LINK-FIRST-BOOT-RETRY, TR-LINK-FIRST-BOOT-FAILED, EVT-DSP-BOOT-FAILED
pub fn first_boot<E>(
    mut boot: impl FnMut() -> Result<(), E>,
    failed: impl Fn(u32, E),
) -> Option<u32> {
    (1..=FIRST_BOOT_TRIES).find(|&n| boot().map_err(|e| failed(n, e)).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::RefCell;
    use ohfw_proto::crc::crc32;

    const BYTES: [u8; 10] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];

    /// The image `bytes` in pieces of `n`, with the checksum `want` and what stands behind its end.
    // TRLC-LINKS: REQ-FW-378
    fn read((bytes, want): (&[u8], u32), n: usize) -> Piece {
        let mut image = Image::new(bytes.len(), want);
        let stored = [bytes, &[0xEE; 8]].concat();
        let last = stored.chunks(n).map(|c| image.take(c));
        let end = last.into_iter().find(|p| *p != Piece::More);
        end.unwrap()
    }

    #[test]
    // TRLC-LINKS: REQ-FW-050, REQ-FW-378
    fn an_image_comes_whole_in_pieces_of_any_size() {
        let words = [0x0403_0201, 0x0807_0605, 0x0A09].to_vec();
        for n in [4, 8, 12, 16] {
            let whole = read((&BYTES, crc32(&BYTES)), n);
            assert_eq!(whole, Piece::Done(words.clone()), "pieces of {n}");
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-378
    fn an_image_with_a_wrong_bit_is_damaged() {
        let want = crc32(&BYTES);
        for bit in 0..80 {
            let mut b = BYTES;
            b[bit / 8] ^= 1 << (bit % 8);
            assert_eq!(read((&b, want), 4), Piece::Damaged, "bit {bit}");
        }
        assert_eq!(read((&BYTES, want ^ 1), 4), Piece::Damaged, "the header");
        assert_eq!(read((&BYTES[..9], want), 4), Piece::Damaged, "shorter");
    }

    /// The attempts' numbers with a boot that works at attempt `works`, and the result.
    // TRLC-LINKS: REQ-FW-058
    fn tries(works: u32) -> (Vec<u32>, Option<u32>) {
        let seen = RefCell::new(Vec::new());
        let mut n = 0;
        let boot = || {
            n += 1;
            if n == works {
                Ok(())
            } else {
                Err(n)
            }
        };
        let r = first_boot(boot, |n, e| {
            assert_eq!(n, e);
            seen.borrow_mut().push(n);
        });
        (seen.into_inner(), r)
    }

    #[test]
    // TRLC-LINKS: REQ-FW-050, REQ-FW-058
    // ENGMODEL-LINKS: TR-LINK-FIRST-BOOT-RETRY
    fn a_failed_first_start_is_tried_again_and_reported() {
        assert_eq!(tries(1), ([].into(), Some(1)));
        assert_eq!(tries(2), ([1].into(), Some(2)));
        assert_eq!(tries(9), ([1, 2, 3].into(), None));
    }
}
