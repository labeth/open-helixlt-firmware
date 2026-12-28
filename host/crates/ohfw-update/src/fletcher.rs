// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Fletcher pair over u32 words (spec 08 §7.5): A = B = 0; for each word w: A += w, B += A
//! (mod 2^32).

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fletcher {
    pub a: u32,
    pub b: u32,
}

impl Fletcher {
    // TRLC-LINKS: REQ-FW-041, REQ-FW-042
    pub fn word(&mut self, w: u32) {
        self.a = self.a.wrapping_add(w);
        self.b = self.b.wrapping_add(self.a);
    }

    // TRLC-LINKS: REQ-FW-041, REQ-FW-042
    pub fn words(&mut self, ws: &[u32]) {
        for &w in ws {
            self.word(w);
        }
    }

    /// Bytes as little-endian words (the length must be a multiple of 4).
    // TRLC-LINKS: REQ-FW-041, REQ-FW-042
    pub fn bytes(&mut self, b: &[u8]) {
        for c in b.chunks_exact(4) {
            self.word(u32::from_le_bytes([c[0], c[1], c[2], c[3]]));
        }
    }

    // TRLC-LINKS: REQ-FW-041, REQ-FW-042
    pub fn of_words(ws: &[u32]) -> Self {
        let mut f = Self::default();
        f.words(ws);
        f
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // TRLC-LINKS: REQ-FW-041, REQ-FW-042
    fn known_values() {
        assert_eq!(Fletcher::of_words(&[]), Fletcher { a: 0, b: 0 });
        assert_eq!(Fletcher::of_words(&[1, 2, 3]), Fletcher { a: 6, b: 10 });
        let mut f = Fletcher::default();
        f.bytes(&[1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0]);
        assert_eq!(f, Fletcher::of_words(&[1, 2, 3]));
        assert_eq!(Fletcher::of_words(&[u32::MAX, 1]).a, 0);
    }
}
