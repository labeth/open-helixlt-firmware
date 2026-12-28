// ENGMODEL-OWNER-UNIT: FU-FW-UI
//! Antialiased bitmap fonts: 4-bit coverage, made by `fonts/generate.py` from Open Sans
//! (Apache-2.0, `docs/third-party.md`), and our own icons in the same format.
//!
//! File (little-endian): `"OHF1"`, u16 glyphs, u16 kerning pairs, u8 baseline from the line's
//! top, u8 line height, u16 0; then per glyph u16 code point, u16 advance (quarter pixels), i8 x,
//! i8 y (from the line's top), u8 w, u8 h, u32 offset into the coverage data; then per pair u8 left,
//! u8 right, i8 quarter pixels, u8 0; then the data, two pixels a byte, rows padded to a byte.
const HEAD: usize = 12;
const GLYPH: usize = 12;
const PAIR: usize = 4;

/// The text styles, smallest to largest, and the icon sizes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Font {
    /// 16 px: units, secondary lines.
    S,
    /// 20 px: labels, list rows.
    M,
    /// 28 px: names and values.
    L,
    /// 46 px: the one figure a page is about (ASCII).
    Xl,
    /// 150 px: the tuner's note (A to G, digits, minus).
    Xxl,
    Icon20,
    Icon28,
    Icon48,
}

/// The font files in the order of [`Font`].
const FILES: [&[u8]; 8] = [
    include_bytes!("../fonts/s.bin"),
    include_bytes!("../fonts/m.bin"),
    include_bytes!("../fonts/l.bin"),
    include_bytes!("../fonts/xl.bin"),
    include_bytes!("../fonts/xxl.bin"),
    include_bytes!("../fonts/icons20.bin"),
    include_bytes!("../fonts/icons28.bin"),
    include_bytes!("../fonts/icons48.bin"),
];

/// One glyph: advance in quarter pixels, box relative to the pen and the line's top, and its
/// coverage rows.
#[derive(Clone, Copy, Debug)]
pub struct Glyph {
    pub adv: i32,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub data: &'static [u8],
}

// TRLC-LINKS: REQ-FW-259
fn u16_at(b: &[u8], o: usize) -> u32 {
    b[o] as u32 | (b[o + 1] as u32) << 8
}

impl Font {
    pub const ALL: [Font; 8] = [
        Font::S,
        Font::M,
        Font::L,
        Font::Xl,
        Font::Xxl,
        Font::Icon20,
        Font::Icon28,
        Font::Icon48,
    ];
    // TRLC-LINKS: REQ-FW-259
    const fn file(self) -> &'static [u8] {
        FILES[self as usize]
    }
    /// Baseline, in pixels below the line's top.
    // TRLC-LINKS: REQ-FW-259
    pub const fn ascent(self) -> i32 {
        self.file()[8] as i32
    }
    /// Line height.
    // TRLC-LINKS: REQ-FW-259
    pub const fn line(self) -> i32 {
        self.file()[9] as i32
    }
    /// The glyph of `c`; a character the font lacks is shown as `?` (or the first glyph).
    // TRLC-LINKS: REQ-FW-259
    pub fn glyph(self, c: char) -> Glyph {
        let b = self.file();
        let n = u16_at(b, 4) as usize;
        let find = |c: u32| {
            let (mut lo, mut hi) = (0, n);
            while lo < hi {
                let mid = (lo + hi) / 2;
                let v = u16_at(b, HEAD + GLYPH * mid);
                match v.cmp(&c) {
                    core::cmp::Ordering::Equal => return Some(mid),
                    core::cmp::Ordering::Less => lo = mid + 1,
                    core::cmp::Ordering::Greater => hi = mid,
                }
            }
            None
        };
        let i = find(c as u32).or_else(|| find('?' as u32)).unwrap_or(0);
        let o = HEAD + GLYPH * i;
        let base = HEAD + GLYPH * n + PAIR * u16_at(b, 6) as usize;
        let at = (u16_at(b, o + 8) | u16_at(b, o + 10) << 16) as usize;
        let (w, h) = (b[o + 6] as i32, b[o + 7] as i32);
        let len = ((w + 1) / 2 * h) as usize;
        Glyph {
            adv: u16_at(b, o + 2) as i32,
            x: b[o + 4] as i8 as i32,
            y: b[o + 5] as i8 as i32,
            w,
            h,
            data: &b[base + at..base + at + len],
        }
    }
    /// Kerning between two characters, quarter pixels.
    // TRLC-LINKS: REQ-FW-259
    pub fn kern(self, l: char, r: char) -> i32 {
        if !l.is_ascii() || !r.is_ascii() {
            return 0;
        }
        let b = self.file();
        let base = HEAD + GLYPH * u16_at(b, 4) as usize;
        let key = (l as u32) << 8 | r as u32;
        let (mut lo, mut hi) = (0, u16_at(b, 6) as usize);
        while lo < hi {
            let mid = (lo + hi) / 2;
            let o = base + PAIR * mid;
            let v = (b[o] as u32) << 8 | b[o + 1] as u32;
            match v.cmp(&key) {
                core::cmp::Ordering::Equal => return b[o + 2] as i8 as i32,
                core::cmp::Ordering::Less => lo = mid + 1,
                core::cmp::Ordering::Greater => hi = mid,
            }
        }
        0
    }
    /// Width of `s` in pixels.
    // TRLC-LINKS: REQ-FW-259
    pub fn width(self, s: &str) -> i32 {
        let mut q = 0;
        let mut last = '\0';
        for c in s.chars() {
            q += self.kern(last, c) + self.glyph(c).adv;
            last = c;
        }
        (q + 3) / 4
    }
    /// How many bytes of `s` fit into `w` pixels.
    // TRLC-LINKS: REQ-FW-259
    pub fn fit(self, s: &str, w: i32) -> usize {
        let mut q = 0;
        let mut last = '\0';
        for (i, c) in s.char_indices() {
            q += self.kern(last, c) + self.glyph(c).adv;
            if q > w * 4 {
                return i;
            }
            last = c;
        }
        s.len()
    }
}

/// The icon glyph character of a name.
// TRLC-LINKS: REQ-FW-259
pub fn icon(name: &str) -> Option<char> {
    crate::icon::NAMES
        .iter()
        .position(|n| *n == name)
        .and_then(|i| char::from_u32(i as u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // TRLC-LINKS: REQ-FW-259
    fn every_font_file_is_whole() {
        for f in Font::ALL {
            assert_eq!(&f.file()[..4], b"OHF1");
            let n = u16_at(f.file(), 4) as usize;
            for g in 0..n {
                let cp = u16_at(f.file(), HEAD + GLYPH * g);
                let g = f.glyph(char::from_u32(cp).unwrap());
                assert!(g.data.len() as i32 >= g.w * g.h / 2);
                assert!(g.y >= 0 || f == Font::Xxl, "{f:?} {cp}");
            }
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-259
    fn widths() {
        assert!(Font::M.width("iii") < Font::M.width("WWW"));
        assert_eq!(
            Font::M.width("111"),
            Font::M.width("888"),
            "figures line up"
        );
        assert!(Font::L.width("AV") < Font::L.width("A") + Font::L.width("V"));
        let n = Font::M.fit("Overdrive", 40);
        assert!(n > 1 && n < 9);
        assert!(icon("drive").is_some() && icon("nope").is_none());
    }
}
