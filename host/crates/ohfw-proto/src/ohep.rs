// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Editor protocol OHEP v1, frame layer and payload encoding (open-helixlt-sounds
//! `docs/editor-protocol.md` §1; device side). The messages are those of
//! `docs/editor-protocol-impl.md`, handled by `ohfw_app::editor`.
use crate::crc::crc32;

pub const MAGIC: [u8; 2] = *b"OH";
pub const VERSION: u8 = 1;
pub const HEADER: usize = 16;
pub const TRAILER: usize = 4;
pub const FLAG_RESPONSE: u8 = 1;
pub const FLAG_ERROR: u8 = 2;
pub const FLAG_EVENT: u8 = 4;
/// Largest frame this device accepts (editor-protocol §1: at least 16 384 recommended).
pub const MAX_FRAME: usize = 20 * 1024;

pub mod ty {
    pub const HELLO: u16 = 0x0001;
    pub const PING: u16 = 0x0002;
    pub const LIBRARY_LIST: u16 = 0x0010;
    pub const ITEM_DELETE: u16 = 0x0012;
    pub const ITEM_READ: u16 = 0x0013;
    pub const ITEM_ALLOW: u16 = 0x0014;
    pub const LIBRARY_REFUSED: u16 = 0x0015;
    pub const SPACE: u16 = 0x0016;
    pub const LIBRARY_CHANGED: u16 = 0x8010;
    pub const UPLOAD_BEGIN: u16 = 0x0020;
    pub const UPLOAD_DATA: u16 = 0x0021;
    pub const UPLOAD_END: u16 = 0x0022;
    pub const UPLOAD_ABORT: u16 = 0x0023;
    pub const PRESET_LIST: u16 = 0x0030;
    pub const PRESET_GET: u16 = 0x0031;
    pub const PRESET_PUT: u16 = 0x0032;
    pub const PRESET_SELECT: u16 = 0x0033;
    pub const PARAM_SET: u16 = 0x0034;
    pub const PRESET_LIVE: u16 = 0x0035;
    pub const BLOCK_SET: u16 = 0x0036;
    pub const PRESET_DELETE: u16 = 0x0037;
    pub const METER_SUBSCRIBE: u16 = 0x0050;
    pub const METER: u16 = 0x8050;
    pub const TROUBLE: u16 = 0x8051;
    pub const DRIVE_MODE: u16 = 0x0060;
}

pub mod err {
    pub const UNKNOWN_TYPE: u16 = 1;
    pub const BAD_PAYLOAD: u16 = 2;
    pub const BUSY: u16 = 3;
    pub const NO_SUCH_ITEM: u16 = 4;
    pub const STORAGE_FULL: u16 = 5;
    pub const VERIFICATION: u16 = 6;
    pub const LICENCE: u16 = 7;
    pub const TRANSFER: u16 = 8;
    pub const NOT_SUPPORTED: u16 = 9;
    pub const OVERLOAD: u16 = 10;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
// ENGMODEL-LINKS: DO-FW-EDITOR-MESSAGE
pub struct Header {
    pub flags: u8,
    pub ty: u16,
    pub seq: u32,
    pub len: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameError {
    Short,
    Magic,
    Version,
    Length,
    Crc,
}

/// Check a received frame; returns the header and the payload.
// ENGMODEL-LINKS: IF-FW-EDITOR-PROTOCOL
// TRLC-LINKS: REQ-FW-012
pub fn parse(f: &[u8]) -> Result<(Header, &[u8]), FrameError> {
    if f.len() < HEADER + TRAILER {
        return Err(FrameError::Short);
    }
    if f[..2] != MAGIC {
        return Err(FrameError::Magic);
    }
    if f[2] != VERSION {
        return Err(FrameError::Version);
    }
    let len = u32::from_le_bytes(f[12..16].try_into().unwrap()) as usize;
    // (a sum with the length could overflow the 32 bits of the unit)
    if len > f.len().min(MAX_FRAME) - HEADER - TRAILER {
        return Err(FrameError::Length);
    }
    let crc = u32::from_le_bytes(f[HEADER + len..HEADER + len + 4].try_into().unwrap());
    if crc32(&f[..HEADER + len]) != crc {
        return Err(FrameError::Crc);
    }
    let h = Header {
        flags: f[3],
        ty: u16::from_le_bytes([f[4], f[5]]),
        seq: u32::from_le_bytes(f[8..12].try_into().unwrap()),
        len: len as u32,
    };
    Ok((h, &f[HEADER..HEADER + len]))
}

/// Write a frame with header fields `(flags, ty, seq)` and `payload` into `out`; returns its
/// length (0 if it does not fit).
// TRLC-LINKS: REQ-FW-012
// ENGMODEL-LINKS: IF-FW-EDITOR-PROTOCOL
pub fn build(out: &mut [u8], (flags, ty, seq): (u8, u16, u32), payload: &[u8]) -> usize {
    let n = HEADER + payload.len() + TRAILER;
    if n > out.len() {
        return 0;
    }
    out[..2].copy_from_slice(&MAGIC);
    out[2] = VERSION;
    out[3] = flags;
    out[4..6].copy_from_slice(&ty.to_le_bytes());
    out[6..8].fill(0);
    out[8..12].copy_from_slice(&seq.to_le_bytes());
    out[12..16].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    out[HEADER..HEADER + payload.len()].copy_from_slice(payload);
    let c = crc32(&out[..HEADER + payload.len()]);
    out[HEADER + payload.len()..n].copy_from_slice(&c.to_le_bytes());
    n
}

/// Payload reader (editor-protocol §1 encoding); reads past the end fail.
#[derive(Debug)]
pub struct Rd<'a> {
    pub b: &'a [u8],
    pub i: usize,
}

impl<'a> Rd<'a> {
    // TRLC-LINKS: REQ-FW-012
    pub fn new(b: &'a [u8]) -> Self {
        Rd { b, i: 0 }
    }
    // TRLC-LINKS: REQ-FW-012
    pub fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.b.get(self.i..self.i.checked_add(n)?)?;
        self.i += n;
        Some(s)
    }
    // TRLC-LINKS: REQ-FW-012
    pub fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    // TRLC-LINKS: REQ-FW-012
    pub fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }
    // TRLC-LINKS: REQ-FW-012
    pub fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    // TRLC-LINKS: REQ-FW-012
    pub fn f32(&mut self) -> Option<f32> {
        Some(f32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    // TRLC-LINKS: REQ-FW-012
    pub fn str(&mut self) -> Option<&'a str> {
        let n = self.u16()? as usize;
        core::str::from_utf8(self.take(n)?).ok()
    }
    // TRLC-LINKS: REQ-FW-012
    pub fn bytes(&mut self) -> Option<&'a [u8]> {
        let n = self.u32()? as usize;
        self.take(n)
    }
    // TRLC-LINKS: REQ-FW-012
    pub fn id(&mut self) -> Option<[u8; 16]> {
        self.take(16)?.try_into().ok()
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    #[test]
    // TRLC-LINKS: REQ-FW-012
    fn frame_roundtrip_and_checks() {
        let mut b = [0u8; 64];
        let n = build(&mut b, (FLAG_RESPONSE, ty::PING, 42), b"\x02\x00\x00\x00hi");
        assert_eq!(n, 16 + 6 + 4);
        let (h, p) = parse(&b[..n]).unwrap();
        assert_eq!(
            (h.flags, h.ty, h.seq, h.len),
            (FLAG_RESPONSE, ty::PING, 42, 6)
        );
        let mut r = Rd::new(p);
        assert_eq!(r.bytes(), Some(&b"hi"[..]));
        assert_eq!(r.u8(), None);
        b[17] ^= 1;
        assert_eq!(parse(&b[..n]), Err(FrameError::Crc));
        assert_eq!(parse(&b[..10]), Err(FrameError::Short));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-012
    fn a_frame_has_at_most_its_bytes_and_the_longest_length() {
        let most = MAX_FRAME - HEADER - TRAILER;
        let mut b = std::vec![0; MAX_FRAME + 8];
        let data = std::vec![7; MAX_FRAME];
        let mut parsed = |n: usize| {
            let end = build(&mut b, (0, ty::PING, 1), &data[..n]);
            parse(&b[..end]).map(|(h, _)| h.len as usize)
        };
        assert_eq!(parsed(most), Ok(most));
        assert_eq!(parsed(most + 1), Err(FrameError::Length));
        let n = build(&mut b, (0, ty::PING, 1), &[7; 10]);
        assert_eq!(parse(&b[..n - 1]), Err(FrameError::Length));
        for len in [u32::MAX, u32::MAX - HEADER as u32 - 3] {
            b[12..16].copy_from_slice(&len.to_le_bytes());
            assert_eq!(parse(&b), Err(FrameError::Length));
        }
    }
}
