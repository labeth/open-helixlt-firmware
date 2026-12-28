// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! CRC-32 (zlib/IEEE 802.3: reflected, polynomial 0xEDB88320, init and final xor 0xFFFFFFFF),
//! table-driven with a table built at compile time.

// TRLC-LINKS: REQ-FW-011, REQ-FW-012, REQ-FW-080
const fn table() -> [u32; 256] {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        t[i] = byte_crc(i as u32);
        i += 1;
    }
    t
}

/// The table entry of byte `c`: eight reflected shifts.
// TRLC-LINKS: REQ-FW-011, REQ-FW-012, REQ-FW-080
const fn byte_crc(mut c: u32) -> u32 {
    let mut k = 0;
    while k < 8 {
        c = if c & 1 != 0 {
            0xEDB8_8320 ^ (c >> 1)
        } else {
            c >> 1
        };
        k += 1;
    }
    c
}

static TABLE: [u32; 256] = table();

/// Running CRC: start with [`Crc32::new`], feed with [`Crc32::update`], read [`Crc32::finish`].
#[derive(Debug, Clone, Copy)]
pub struct Crc32(u32);

impl Crc32 {
    // TRLC-LINKS: REQ-FW-011, REQ-FW-012, REQ-FW-080
    pub const fn new() -> Self {
        Crc32(0xFFFF_FFFF)
    }
    // TRLC-LINKS: REQ-FW-011, REQ-FW-012, REQ-FW-080
    pub fn update(&mut self, data: &[u8]) {
        let mut c = self.0;
        for &b in data {
            c = TABLE[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8);
        }
        self.0 = c;
    }
    // TRLC-LINKS: REQ-FW-011, REQ-FW-012, REQ-FW-080
    pub fn finish(self) -> u32 {
        self.0 ^ 0xFFFF_FFFF
    }
}

impl Default for Crc32 {
    // TRLC-LINKS: REQ-FW-011, REQ-FW-012, REQ-FW-080
    fn default() -> Self {
        Self::new()
    }
}

// TRLC-LINKS: REQ-FW-011, REQ-FW-012, REQ-FW-080
pub fn crc32(data: &[u8]) -> u32 {
    let mut c = Crc32::new();
    c.update(data);
    c.finish()
}

#[cfg(test)]
mod tests {
    #[test]
    // TRLC-LINKS: REQ-FW-011, REQ-FW-012, REQ-FW-080
    fn check_value() {
        // The standard check value of CRC-32 over "123456789".
        assert_eq!(super::crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(super::crc32(b""), 0);
    }
}
