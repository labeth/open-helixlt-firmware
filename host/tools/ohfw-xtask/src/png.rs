// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Minimal PNG writer (RGB8, zlib "stored" blocks: no compression), enough for previews.
use ohfw_proto::crc::Crc32;

// TRLC-LINKS: REQ-FW-259
fn chunk(out: &mut Vec<u8>, ty: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let mut c = Crc32::new();
    c.update(ty);
    c.update(data);
    out.extend_from_slice(ty);
    out.extend_from_slice(data);
    out.extend_from_slice(&c.finish().to_be_bytes());
}

/// PNG of an x1555 frame (spec 07 §1.3).
// TRLC-LINKS: REQ-FW-259
pub fn encode_x1555(w: usize, h: usize, px: &[u16]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(h * (1 + 3 * w));
    for y in 0..h {
        raw.push(0);
        for &p in &px[y * w..(y + 1) * w] {
            let e = |v: u16| ((v << 3) | (v >> 2)) as u8;
            raw.extend_from_slice(&[e((p >> 10) & 31), e((p >> 5) & 31), e(p & 31)]);
        }
    }
    let mut z = vec![0x78, 0x01];
    for (i, blk) in raw.chunks(65535).enumerate() {
        let last = (i + 1) * 65535 >= raw.len();
        z.push(last as u8);
        z.extend_from_slice(&(blk.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(blk.len() as u16)).to_le_bytes());
        z.extend_from_slice(blk);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ih = Vec::new();
    ih.extend_from_slice(&(w as u32).to_be_bytes());
    ih.extend_from_slice(&(h as u32).to_be_bytes());
    ih.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ih);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}
