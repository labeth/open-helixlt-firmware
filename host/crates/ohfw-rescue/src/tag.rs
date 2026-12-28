// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Search for a byte pattern in data that comes in pieces.

/// Tag of a host image that serves the updates of spec 08 §7. The update tool's gate and the
/// write rules look for it.
pub const UPDATE_SERVICE: &[u8] = b"open-helixlt:update-service:spec08-7:v1";

/// Longest pattern.
const MAX: usize = 64;

/// Finds a pattern of 1 to 64 bytes (Knuth-Morris-Pratt).
#[derive(Clone, Debug)]
pub struct Finder {
    pattern: &'static [u8],
    /// For each length of a partial match, the length to go on with after a mismatch.
    back: [u8; MAX],
    matched: usize,
    found: bool,
}

impl Finder {
    // TRLC-LINKS: REQ-FW-043
    pub fn new(pattern: &'static [u8]) -> Self {
        let mut f = Self {
            pattern: pattern.get(..MAX).unwrap_or(pattern),
            back: [0; MAX],
            matched: 0,
            found: false,
        };
        let mut k = 0;
        for (i, &b) in f.pattern.iter().enumerate().skip(1) {
            k = f.step(k, b);
            if let Some(d) = f.back.get_mut(i) {
                *d = u8::try_from(k).unwrap_or(0);
            }
        }
        f
    }

    /// Matched length after byte `b`, coming from `k`.
    // TRLC-LINKS: REQ-FW-043
    fn step(&self, mut k: usize, b: u8) -> usize {
        loop {
            if self.pattern.get(k) == Some(&b) {
                return k + 1;
            }
            if k == 0 {
                return 0;
            }
            k = self.back.get(k - 1).map_or(0, |&n| usize::from(n));
        }
    }

    // TRLC-LINKS: REQ-FW-043
    pub fn feed(&mut self, data: &[u8]) {
        for &b in data {
            if self.found {
                return;
            }
            self.matched = self.step(self.matched, b);
            self.found = self.matched == self.pattern.len();
        }
    }

    // TRLC-LINKS: REQ-FW-043
    pub fn found(&self) -> bool {
        self.found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(pattern: &'static [u8], data: &[u8], piece: usize) -> bool {
        let mut f = Finder::new(pattern);
        data.chunks(piece).for_each(|c| f.feed(c));
        f.found()
    }

    // TRLC-LINKS: REQ-FW-043
    #[test]
    fn the_tag_of_the_update_tool() {
        assert_eq!(UPDATE_SERVICE, hxpkg::images::HOST_SERVICE_TAG);
    }

    // TRLC-LINKS: REQ-FW-043
    #[test]
    fn finds_across_pieces_like_a_plain_search() {
        let mut data = vec![0x11; 300];
        data.extend_from_slice(&UPDATE_SERVICE[..20]);
        data.extend_from_slice(UPDATE_SERVICE);
        data.push(0);
        for piece in [1, 7, 39, 512] {
            assert!(find(UPDATE_SERVICE, &data, piece));
            assert!(!find(UPDATE_SERVICE, &data[..358], piece), "one byte short");
        }
        let p: &[u8] = b"aabaaab";
        for n in 0..3u32.pow(9) {
            let text: Vec<u8> = (0..9)
                .map(|k| b"abc"[(n / 3u32.pow(k) % 3) as usize])
                .collect();
            assert_eq!(find(p, &text, 2), text.windows(p.len()).any(|w| w == p));
        }
    }
}
