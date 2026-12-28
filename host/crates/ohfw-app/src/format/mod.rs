// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! On-device encoding of presets, songs and settings (`docs/preset-format.md`).
//!
//! A file is `magic[4] u16 version u16 reserved u32 body_len`, then the body as a sequence of
//! tagged records `u8 tag, u16 len, len bytes`, then `u32 CRC-32` (zlib) over everything before
//! it. All integers little-endian, floats IEEE-754 binary32. Readers skip unknown tags; a record
//! shorter than expected reads as zeros.
mod presets;
pub mod settings;
mod songs;

pub use presets::{decode_preset, encode_preset, MAX_VALUES};
pub use settings::{
    decode_allowed, decode_settings, encode_allowed, encode_settings, maker_mark, name_mark, Held,
    Key, Settings, MAX_ALLOWED,
};
pub use songs::{decode_song, encode_song};

use alloc::string::String;
use alloc::vec::Vec;
use ohfw_proto::crc::crc32;

/// The one version this firmware writes and reads.
pub const VERSION: u16 = 2;
const HEAD: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Short,
    Magic,
    Version,
    Crc,
    Length,
}

/// Little-endian writer.
#[derive(Debug, Default)]
pub struct W(pub Vec<u8>);

impl W {
    // TRLC-LINKS: REQ-FW-011, REQ-FW-012
    pub fn u8(&mut self, v: u8) -> &mut Self {
        self.0.push(v);
        self
    }
    // TRLC-LINKS: REQ-FW-011, REQ-FW-012
    pub fn u16(&mut self, v: u16) -> &mut Self {
        self.bytes(&v.to_le_bytes())
    }
    // TRLC-LINKS: REQ-FW-011, REQ-FW-012
    pub fn u32(&mut self, v: u32) -> &mut Self {
        self.bytes(&v.to_le_bytes())
    }
    // TRLC-LINKS: REQ-FW-011, REQ-FW-012
    pub fn f32(&mut self, v: f32) -> &mut Self {
        self.bytes(&v.to_le_bytes())
    }
    // TRLC-LINKS: REQ-FW-011, REQ-FW-012
    pub fn bytes(&mut self, b: &[u8]) -> &mut Self {
        self.0.extend_from_slice(b);
        self
    }
    /// u8 length + bytes (names are at most 255 bytes).
    // TRLC-LINKS: REQ-FW-011
    pub fn str(&mut self, s: &str) -> &mut Self {
        let b = &s.as_bytes()[..s.len().min(255)];
        self.u8(b.len() as u8).bytes(b)
    }
    // TRLC-LINKS: REQ-FW-011
    fn record(&mut self, tag: u8, fill: impl FnOnce(&mut W)) {
        let mut body = W::default();
        fill(&mut body);
        self.u8(tag).u16(body.0.len() as u16).bytes(&body.0);
    }
}

/// Little-endian reader; reads past the end yield zero.
#[derive(Debug)]
pub struct R<'a> {
    b: &'a [u8],
}

impl<'a> R<'a> {
    // TRLC-LINKS: REQ-FW-011, REQ-FW-012
    pub fn new(b: &'a [u8]) -> Self {
        R { b }
    }
    // TRLC-LINKS: REQ-FW-011, REQ-FW-012
    pub fn take(&mut self, n: usize) -> &'a [u8] {
        let (a, b) = self.b.split_at(n.min(self.b.len()));
        self.b = b;
        a
    }
    // TRLC-LINKS: REQ-FW-011, REQ-FW-012
    pub fn arr<const N: usize>(&mut self) -> [u8; N] {
        let mut a = [0u8; N];
        let t = self.take(N);
        a[..t.len()].copy_from_slice(t);
        a
    }
    // TRLC-LINKS: REQ-FW-011, REQ-FW-012
    pub fn u8(&mut self) -> u8 {
        self.arr::<1>()[0]
    }
    // TRLC-LINKS: REQ-FW-011, REQ-FW-012
    pub fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.arr())
    }
    // TRLC-LINKS: REQ-FW-011, REQ-FW-012
    pub fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.arr())
    }
    /// A finite number (anything else reads as 0).
    // TRLC-LINKS: REQ-FW-011, REQ-FW-012
    pub fn f32(&mut self) -> f32 {
        let v = f32::from_le_bytes(self.arr());
        if v.is_finite() {
            v
        } else {
            0.0
        }
    }
    // TRLC-LINKS: REQ-FW-011
    pub fn str(&mut self) -> String {
        let n = self.u8() as usize;
        let b = self.take(n);
        core::str::from_utf8(b).unwrap_or("").into()
    }
    // TRLC-LINKS: REQ-FW-011
    pub fn is_empty(&self) -> bool {
        self.b.is_empty()
    }
}

/// The file of kind `magic` whose records `fill` writes.
// TRLC-LINKS: REQ-FW-011
fn wrap(magic: [u8; 4], fill: impl FnOnce(&mut W)) -> Vec<u8> {
    let mut body = W::default();
    fill(&mut body);
    let mut w = W::default();
    w.bytes(&magic).u16(VERSION).u16(0);
    w.u32(body.0.len() as u32).bytes(&body.0);
    let c = crc32(&w.0);
    w.u32(c);
    w.0
}

/// The records of a file after the checks.
// TRLC-LINKS: REQ-FW-011
fn unwrap(magic: [u8; 4], f: &[u8]) -> Result<Records<'_>, Error> {
    let mut head = R::new(f.get(..HEAD).ok_or(Error::Short)?);
    if head.arr() != magic {
        return Err(Error::Magic);
    }
    if head.u32() != VERSION as u32 {
        return Err(Error::Version);
    }
    let end = HEAD.saturating_add(head.u32() as usize);
    let stored = f.get(end..end.saturating_add(4)).ok_or(Error::Length)?;
    if crc32(&f[..end]).to_le_bytes() != stored {
        return Err(Error::Crc);
    }
    Ok(Records(R::new(&f[HEAD..end])))
}

struct Records<'a>(R<'a>);

impl<'a> Iterator for Records<'a> {
    type Item = (u8, &'a [u8]);
    // TRLC-LINKS: REQ-FW-011
    fn next(&mut self) -> Option<Self::Item> {
        if self.0.is_empty() {
            return None;
        }
        let (tag, n) = (self.0.u8(), self.0.u16());
        Some((tag, self.0.take(n as usize)))
    }
}

/// How one record of a file goes into `T`.
type Reader<T> = fn(&mut T, &mut R);

/// Read the records of a file by their tags; a tag that `readers` does not list is skipped.
// TRLC-LINKS: REQ-FW-011
fn read_into<T>(out: &mut T, records: Records, readers: &[(u8, Reader<T>)]) {
    for (tag, d) in records {
        if let Some((_, read)) = readers.iter().find(|(t, _)| *t == tag) {
            read(out, &mut R::new(d));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // TRLC-LINKS: REQ-FW-011
    fn file() -> Vec<u8> {
        wrap(*b"TEST", |w| {
            w.record(1, |w| {
                w.u8(7);
            });
            w.record(9, |w| {
                w.str("later");
            });
        })
    }

    #[test]
    // TRLC-LINKS: REQ-FW-011
    fn records_come_back() {
        let f = file();
        let r: Vec<_> = unwrap(*b"TEST", &f).unwrap().collect();
        assert_eq!(r, [(1, &[7][..]), (9, &b"\x05later"[..])]);
        let mut n = 0;
        read_into(
            &mut n,
            unwrap(*b"TEST", &f).unwrap(),
            &[(1, |n, r| *n = r.u8())],
        );
        assert_eq!(n, 7);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-011
    fn damage_is_found() {
        let f = file();
        let err = |f: &[u8]| unwrap(*b"TEST", f).err();
        assert_eq!(err(&f[..5]), Some(Error::Short));
        assert_eq!(err(&f[..f.len() - 1]), Some(Error::Length));
        assert_eq!(unwrap(*b"ELSE", &f).err(), Some(Error::Magic));
        let with = |i: usize| {
            let mut b = f.clone();
            b[i] ^= 1;
            err(&b)
        };
        assert_eq!(
            (with(4), with(13)),
            (Some(Error::Version), Some(Error::Crc))
        );
    }
}
