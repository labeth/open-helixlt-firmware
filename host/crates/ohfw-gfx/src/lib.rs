// ENGMODEL-OWNER-UNIT: FU-FW-UI
//! Frame-buffer graphics for the host LCD.
//!
//! Pixel format (spec 07 §1.3): 16 bits, bit 15 zero, bits 14–10 red, 9–5 green, 4–0 blue;
//! 800 × 480, rows top to bottom. [`Canvas`] draws antialiased shapes and text into any
//! `&mut [u16]` of that shape (the SDRAM frame buffer on the unit, a `Vec` in tests), clipped to a
//! rectangle. [`List`] is a frame as a list of shapes; [`Screen`] redraws only the tiles of the
//! frame buffer whose shapes changed, a bounded amount of work at a time.
#![no_std]
extern crate alloc;

mod canvas;
mod font;
pub mod icon;
mod list;

pub use canvas::{cos_turn, sin_turn, Canvas};
pub use font::{icon, Font, Glyph};
pub use list::{Align, List, Screen, Shape, TILES, TILE_H, TILE_W};

/// LCD size (spec 07 §1).
pub const WIDTH: usize = 800;
pub const HEIGHT: usize = 480;

/// A pixel in the x1555 format of spec 07 §1.3.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
// ENGMODEL-LINKS: IF-FW-CONTROLS
pub struct Color(pub u16);

impl Color {
    /// From 8-bit components (rounded to 5 bits each).
    // TRLC-LINKS: REQ-FW-259
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        // TRLC-LINKS: REQ-FW-259
        const fn five(v: u8) -> u16 {
            ((v as u16) * 31 + 127) / 255
        }
        Color(five(r) << 10 | five(g) << 5 | five(b))
    }
    /// From 0x00RRGGBB.
    // TRLC-LINKS: REQ-FW-259
    pub const fn hex(v: u32) -> Self {
        Self::rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
    }
    /// 8-bit components.
    // TRLC-LINKS: REQ-FW-259
    pub const fn rgb8(self) -> (u8, u8, u8) {
        // TRLC-LINKS: REQ-FW-259
        const fn eight(v: u16) -> u8 {
            let v = v & 0x1F;
            (v << 3 | v >> 2) as u8
        }
        (eight(self.0 >> 10), eight(self.0 >> 5), eight(self.0))
    }
    /// Mix: `t` = 0 gives `self`, 32 gives `o`.
    // TRLC-LINKS: REQ-FW-259
    pub const fn mix(self, o: Color, t: u32) -> Color {
        const M: u32 = 0x03E0_7C1F;
        let a = (self.0 as u32 | (self.0 as u32) << 16) & M;
        let b = (o.0 as u32 | (o.0 as u32) << 16) & M;
        let v = ((a * (32 - t) + b * t) >> 5) & M;
        Color((v | v >> 16) as u16 & 0x7FFF)
    }
    /// Relative luminance (WCAG), 0..1.
    // TRLC-LINKS: REQ-FW-259
    pub fn luminance(self) -> f32 {
        let lin = |v: u8| {
            // x^2.2 as x^2 * (0.8 + 0.2 x): within 0.01 of the sRGB curve
            let x = v as f32 / 255.0;
            x * x * (0.8 + 0.2 * x)
        };
        let (r, g, b) = self.rgb8();
        0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
    }
    /// WCAG contrast ratio to `o`.
    // TRLC-LINKS: REQ-FW-259
    pub fn contrast(self, o: Color) -> f32 {
        let (a, b) = (self.luminance() + 0.05, o.luminance() + 0.05);
        if a > b {
            a / b
        } else {
            b / a
        }
    }
    pub const BLACK: Color = Color(0);
    pub const WHITE: Color = Color(0x7FFF);
}

/// A rectangle, `x`/`y` inclusive, `w`/`h` in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    // TRLC-LINKS: REQ-FW-259
    pub const fn new((x, y): (i32, i32), (w, h): (i32, i32)) -> Self {
        Rect { x, y, w, h }
    }
    pub const SCREEN: Rect = Rect::new((0, 0), (WIDTH as i32, HEIGHT as i32));
    // TRLC-LINKS: REQ-FW-259
    pub fn intersect(self, o: Rect) -> Rect {
        let x = self.x.max(o.x);
        let y = self.y.max(o.y);
        let r = (self.x + self.w).min(o.x + o.w);
        let b = (self.y + self.h).min(o.y + o.h);
        Rect::new((x, y), ((r - x).max(0), (b - y).max(0)))
    }
    // TRLC-LINKS: REQ-FW-259
    pub const fn is_empty(self) -> bool {
        self.w <= 0 || self.h <= 0
    }
    /// Shrunk by `d` on every side.
    // TRLC-LINKS: REQ-FW-259
    pub const fn inset(self, d: i32) -> Rect {
        Rect::new((self.x + d, self.y + d), (self.w - 2 * d, self.h - 2 * d))
    }
    /// The `i`-th of `n` equal columns, `gap` pixels apart.
    // TRLC-LINKS: REQ-FW-259
    pub const fn col(self, i: i32, (n, gap): (i32, i32)) -> Rect {
        let w = (self.w - gap * (n - 1)) / n;
        Rect::new((self.x + i * (w + gap), self.y), (w, self.h))
    }
    /// The `i`-th row of height `h`, `gap` pixels apart.
    // TRLC-LINKS: REQ-FW-259
    pub const fn row(self, i: i32, (h, gap): (i32, i32)) -> Rect {
        Rect::new((self.x, self.y + i * (h + gap)), (self.w, h))
    }
    // TRLC-LINKS: REQ-FW-259
    pub const fn center(self) -> (i32, i32) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }
    // TRLC-LINKS: REQ-FW-259
    pub const fn bottom(self) -> i32 {
        self.y + self.h
    }
    // TRLC-LINKS: REQ-FW-259
    pub const fn right(self) -> i32 {
        self.x + self.w
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // TRLC-LINKS: REQ-FW-259
    fn colours() {
        assert_eq!(Color::hex(0xFFFFFF), Color::WHITE);
        assert_eq!(Color::hex(0xFF0000).0, 0x7C00);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-259
    fn mixing_and_contrast() {
        assert_eq!(Color::BLACK.mix(Color::WHITE, 32), Color::WHITE);
        assert_eq!(Color::hex(0xFF0000).mix(Color::hex(0x0000FF), 0).0, 0x7C00);
        assert!((Color::WHITE.contrast(Color::BLACK) - 21.0).abs() < 0.1);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-259
    fn rectangles() {
        let r = Rect::new((10, 10), (100, 50));
        assert_eq!(
            r.intersect(Rect::new((50, 0), (100, 20))),
            Rect::new((50, 10), (60, 10))
        );
        assert_eq!(r.col(1, (2, 10)), Rect::new((65, 10), (45, 50)));
        assert!(r.intersect(Rect::new((200, 0), (5, 5))).is_empty());
    }
}
