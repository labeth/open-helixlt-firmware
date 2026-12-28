// ENGMODEL-OWNER-UNIT: FU-FW-UI
//! Antialiased drawing into a frame buffer. Edges are blended by the share of the pixel they
//! cover, estimated from the distance to the edge; no square root and no trigonometry per pixel.
use crate::{Color, Font, Rect};

/// Work counted per pixel read, tested or written ([`Canvas::cost`]): a plain write is 1, a
/// pixel whose coverage is computed 4, and every shape or glyph that touches the clip 40.
const COST_SHAPE: u32 = 40;
const COST_AA: u32 = 4;

#[derive(Debug)]
pub struct Canvas<'a> {
    fb: &'a mut [u16],
    stride: usize,
    /// What may be drawn.
    pub clip: Rect,
    /// Work done so far (the unit of [`crate::Screen::step`]'s budget).
    pub cost: u32,
}

/// Coverage 0..1 of a pixel whose centre is at squared distance `d2` from the centre of a disc of
/// radius `r`.
// TRLC-LINKS: REQ-FW-259
#[inline(always)]
fn disc_cover(d2: f32, r: f32, inv2r: f32) -> f32 {
    (0.5 + (r * r - d2) * inv2r).clamp(0.0, 1.0)
}

/// Sine of an angle in turns (error below 0.0002).
// TRLC-LINKS: REQ-FW-259
pub fn sin_turn(t: f32) -> f32 {
    let mut t = t - (t as i32) as f32;
    if t < 0.0 {
        t += 1.0;
    }
    let (t, s) = if t >= 0.5 { (t - 0.5, -1.0) } else { (t, 1.0) };
    let t = if t > 0.25 { 0.5 - t } else { t };
    let x = t * core::f32::consts::TAU;
    let x2 = x * x;
    s * x * (1.0 - x2 / 6.0 * (1.0 - x2 / 20.0 * (1.0 - x2 / 42.0)))
}

/// Cosine of an angle in turns.
// TRLC-LINKS: REQ-FW-259
pub fn cos_turn(t: f32) -> f32 {
    sin_turn(t + 0.25)
}

/// An arc of a ring: outer radius, thickness, and start and sweep in 1/4096 turn, clockwise from
/// twelve o'clock. The ends are round.
#[derive(Clone, Copy, Debug)]
pub struct Arc {
    pub r: f32,
    pub t: f32,
    pub start: i32,
    pub sweep: i32,
}

impl<'a> Canvas<'a> {
    /// A canvas over `fb`, rows of `width` pixels.
    // TRLC-LINKS: REQ-FW-259
    pub fn new(fb: &'a mut [u16], width: usize) -> Self {
        let h = fb.len() / width;
        Canvas {
            fb,
            stride: width,
            clip: Rect::new((0, 0), (width as i32, h as i32)),
            cost: 0,
        }
    }

    // TRLC-LINKS: REQ-FW-259
    #[inline(always)]
    fn blend(&mut self, x: i32, y: i32, (c, cover): (Color, f32)) {
        let a = (cover * 32.0 + 0.5) as u32;
        if a > 0 {
            let p = &mut self.fb[y as usize * self.stride + x as usize];
            *p = if a >= 32 { c.0 } else { Color(*p).mix(c, a).0 };
        }
    }

    // TRLC-LINKS: REQ-FW-259
    pub fn fill(&mut self, r: Rect, c: Color) {
        let r = r.intersect(self.clip);
        if r.is_empty() {
            return;
        }
        self.cost += COST_SHAPE + (r.w * r.h) as u32;
        for y in r.y..r.bottom() {
            let o = y as usize * self.stride + r.x as usize;
            self.fb[o..o + r.w as usize].fill(c.0);
        }
    }

    /// Coverage test over a box: `f(dx, dy)` with the offsets of the pixel centre from `o`.
    // TRLC-LINKS: REQ-FW-259
    #[inline(always)]
    fn shade(&mut self, b: Rect, (o, c): ((f32, f32), Color), f: impl Fn(f32, f32) -> f32) {
        let b = b.intersect(self.clip);
        if b.is_empty() {
            return;
        }
        self.cost += COST_SHAPE + (b.w * b.h) as u32 * COST_AA;
        for y in b.y..b.bottom() {
            let dy = y as f32 + 0.5 - o.1;
            for x in b.x..b.right() {
                let cover = f(x as f32 + 0.5 - o.0, dy);
                self.blend(x, y, (c, cover));
            }
        }
    }

    /// A disc; the centre is in pixel edges (a 10 px disc at (5, 5) fills pixels 0..10).
    // TRLC-LINKS: REQ-FW-259
    pub fn disc(&mut self, (cx, cy): (f32, f32), r: f32, c: Color) {
        let inv = 0.5 / r.max(0.5);
        let b = bounds((cx - r, cy - r), (cx + r, cy + r));
        self.shade(b, ((cx, cy), c), |x, y| disc_cover(x * x + y * y, r, inv));
    }

    /// A filled rectangle with rounded corners.
    // TRLC-LINKS: REQ-FW-259
    pub fn round(&mut self, r: Rect, rad: i32, c: Color) {
        let rad = rad.min(r.w / 2).min(r.h / 2).max(0);
        self.fill(Rect::new((r.x, r.y + rad), (r.w, r.h - 2 * rad)), c);
        self.fill(Rect::new((r.x + rad, r.y), (r.w - 2 * rad, rad)), c);
        self.fill(
            Rect::new((r.x + rad, r.bottom() - rad), (r.w - 2 * rad, rad)),
            c,
        );
        self.corners(r, (rad, rad as f32), c);
    }

    /// The four corner boxes of a rounded rectangle; `t` is the border's thickness (the radius
    /// for a filled one).
    // TRLC-LINKS: REQ-FW-259
    fn corners(&mut self, r: Rect, (rad, t): (i32, f32), c: Color) {
        let ring = Ring::new(rad as f32, t);
        let (right, low) = (r.right() - rad, r.bottom() - rad);
        // each corner's box and the centre of its circle
        let corners = [
            ((r.x, r.y), (r.x + rad, r.y + rad)),
            ((right, r.y), (right, r.y + rad)),
            ((r.x, low), (r.x + rad, low)),
            ((right, low), (right, low)),
        ];
        for (at, (cx, cy)) in corners {
            let o = (cx as f32, cy as f32);
            self.shade(Rect::new(at, (rad, rad)), (o, c), |x, y| {
                ring.cover(x * x + y * y)
            });
        }
    }

    /// The border of a rounded rectangle, `t` pixels wide, inside `r`.
    // TRLC-LINKS: REQ-FW-259
    pub fn border(&mut self, r: Rect, (rad, t): (i32, i32), c: Color) {
        let rad = rad.min(r.w / 2).min(r.h / 2).max(t);
        self.fill(Rect::new((r.x + rad, r.y), (r.w - 2 * rad, t)), c);
        self.fill(
            Rect::new((r.x + rad, r.bottom() - t), (r.w - 2 * rad, t)),
            c,
        );
        self.fill(Rect::new((r.x, r.y + rad), (t, r.h - 2 * rad)), c);
        self.fill(Rect::new((r.right() - t, r.y + rad), (t, r.h - 2 * rad)), c);
        self.corners(r, (rad, t as f32), c);
    }

    /// An arc of a ring around `(cx, cy)`.
    // TRLC-LINKS: REQ-FW-259
    pub fn arc(&mut self, (cx, cy): (f32, f32), a: &Arc, c: Color) {
        let ring = Ring::new(a.r, a.t);
        let b = bounds((cx - a.r, cy - a.r), (cx + a.r, cy + a.r));
        let o = ((cx, cy), c);
        if a.sweep >= 4096 {
            self.shade(b, o, |x, y| ring.near(x * x + y * y));
        } else {
            let part = Sweep::new(a);
            self.shade(b, o, |x, y| {
                let d2 = x * x + y * y;
                if ring.misses(d2) {
                    return 0.0;
                }
                (ring.cover(d2) * part.side(x, y)).max(part.caps(x, y))
            });
        }
    }

    /// A straight stroke `t` pixels wide with round ends.
    // TRLC-LINKS: REQ-FW-259
    pub fn line(&mut self, a: (f32, f32), b: (f32, f32), (t, c): (f32, Color)) {
        let r = t / 2.0;
        let inv = 0.5 / r.max(0.5);
        let (vx, vy) = (b.0 - a.0, b.1 - a.1);
        let il = 1.0 / (vx * vx + vy * vy).max(1e-6);
        let bb = bounds(
            (a.0.min(b.0) - r, a.1.min(b.1) - r),
            (a.0.max(b.0) + r, a.1.max(b.1) + r),
        );
        self.shade(bb, (a, c), move |x, y| {
            let k = ((x * vx + y * vy) * il).clamp(0.0, 1.0);
            let (dx, dy) = (x - k * vx, y - k * vy);
            disc_cover(dx * dx + dy * dy, r, inv)
        });
    }

    /// Text with its line's top left at `(x, y)`.
    // TRLC-LINKS: REQ-FW-259
    pub fn text(&mut self, (x, y): (i32, i32), (f, c): (Font, Color), s: &str) {
        if y >= self.clip.bottom() || y + f.line() <= self.clip.y {
            return;
        }
        let mut q = x * 4;
        let mut last = '\0';
        for ch in s.chars() {
            q += f.kern(last, ch);
            last = ch;
            let g = f.glyph(ch);
            self.glyph(((q + 2) >> 2, y), &g, c);
            q += g.adv;
            if q >> 2 >= self.clip.right() {
                break;
            }
        }
    }

    // TRLC-LINKS: REQ-FW-259
    fn glyph(&mut self, (x, y): (i32, i32), g: &crate::Glyph, c: Color) {
        let r = Rect::new((x + g.x, y + g.y), (g.w, g.h));
        let v = r.intersect(self.clip);
        if v.is_empty() {
            return;
        }
        self.cost += COST_SHAPE + (v.w * v.h) as u32 * 2;
        let row = ((g.w + 1) / 2) as usize;
        let from = (v.x - r.x) as usize;
        for py in v.y..v.bottom() {
            let src = &g.data[(py - r.y) as usize * row..][..row];
            let o = py as usize * self.stride + v.x as usize;
            glyph_row(&mut self.fb[o..o + v.w as usize], (src, from), c);
        }
    }
}

/// One row of a glyph over `out`: 4-bit coverage from `src`, starting at its pixel `from`.
// TRLC-LINKS: REQ-FW-259
#[inline(always)]
fn glyph_row(out: &mut [u16], (src, from): (&[u8], usize), c: Color) {
    for (i, p) in (from..).zip(out) {
        let a = (src[i / 2] >> (4 - 4 * (i & 1))) & 15;
        if a > 0 {
            *p = Color(*p).mix(c, (a as u32 * 32 + 7) / 15).0;
        }
    }
}

/// Coverage of a ring by the squared distance from its centre.
#[derive(Clone, Copy)]
struct Ring {
    /// Outer and inner radius, each with the factor of [`disc_cover`].
    outer: (f32, f32),
    inner: (f32, f32),
    /// Squared radii outside of which nothing is covered.
    lo: f32,
    hi: f32,
}

impl Ring {
    /// Radius `r`, thickness `t`.
    // TRLC-LINKS: REQ-FW-259
    fn new(r: f32, t: f32) -> Ring {
        let ri = r - t;
        let (lo, hi) = ((ri - 1.0).max(0.0), r + 1.0);
        Ring {
            outer: (r, 0.5 / r.max(0.5)),
            inner: (ri, 0.5 / ri.max(0.5)),
            lo: lo * lo,
            hi: hi * hi,
        }
    }
    // TRLC-LINKS: REQ-FW-259
    #[inline(always)]
    fn misses(&self, d2: f32) -> bool {
        d2 < self.lo || d2 > self.hi
    }
    // TRLC-LINKS: REQ-FW-259
    #[inline(always)]
    fn cover(&self, d2: f32) -> f32 {
        let o = disc_cover(d2, self.outer.0, self.outer.1);
        if self.inner.0 > 0.0 {
            o - disc_cover(d2, self.inner.0, self.inner.1)
        } else {
            o
        }
    }
    /// [`Ring::cover`] with the pixels it misses left out early.
    // TRLC-LINKS: REQ-FW-259
    #[inline(always)]
    fn near(&self, d2: f32) -> f32 {
        if self.misses(d2) {
            0.0
        } else {
            self.cover(d2)
        }
    }
}

/// The sector of an arc and its round ends.
struct Sweep {
    /// Directions of the start and the end.
    s: (f32, f32),
    e: (f32, f32),
    /// More than half a turn.
    wide: bool,
    caps: [(f32, f32); 2],
    cap: (f32, f32),
}

impl Sweep {
    // TRLC-LINKS: REQ-FW-259
    fn new(a: &Arc) -> Sweep {
        let dir = |t: i32| (sin_turn(t as f32 / 4096.0), -cos_turn(t as f32 / 4096.0));
        let (s, e) = (dir(a.start), dir(a.start + a.sweep));
        let (rm, rc) = (a.r - a.t / 2.0, a.t / 2.0);
        Sweep {
            s,
            e,
            wide: a.sweep > 2048,
            caps: [(s.0 * rm, s.1 * rm), (e.0 * rm, e.1 * rm)],
            cap: (rc, 0.5 / rc.max(0.5)),
        }
    }
    /// 1 inside the sector, 0 outside, by the distances to its two rays.
    // TRLC-LINKS: REQ-FW-259
    #[inline(always)]
    fn side(&self, x: f32, y: f32) -> f32 {
        let ds = (self.s.0 * y - self.s.1 * x + 0.5).clamp(0.0, 1.0);
        let de = (self.e.1 * x - self.e.0 * y + 0.5).clamp(0.0, 1.0);
        if self.wide {
            ds.max(de)
        } else {
            ds.min(de)
        }
    }
    // TRLC-LINKS: REQ-FW-259
    #[inline(always)]
    fn caps(&self, x: f32, y: f32) -> f32 {
        let one = |(px, py): (f32, f32)| {
            let (qx, qy) = (x - px, y - py);
            disc_cover(qx * qx + qy * qy, self.cap.0, self.cap.1)
        };
        one(self.caps[0]).max(one(self.caps[1]))
    }
}

/// The pixel box of a shape from its real-valued corners, with one pixel of soft edge.
// TRLC-LINKS: REQ-FW-259
pub(crate) fn bounds(a: (f32, f32), b: (f32, f32)) -> Rect {
    let lo = |v: f32| (v + 4096.0) as i32 - 4097;
    let hi = |v: f32| (v + 4096.0) as i32 - 4094;
    Rect::new((lo(a.0), lo(a.1)), (hi(b.0) - lo(a.0), hi(b.1) - lo(a.1)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    // TRLC-LINKS: REQ-FW-259
    fn area(fb: &[u16]) -> f32 {
        fb.iter().map(|p| (p & 31) as f32 / 31.0).sum()
    }

    #[test]
    // TRLC-LINKS: REQ-FW-259
    fn sine() {
        for i in -40..80 {
            let t = i as f32 / 20.0;
            let want = (t as f64 * core::f64::consts::TAU) as f32;
            // reference by the angle's own series is not available in core: check identities
            let (s, c) = (sin_turn(t), cos_turn(t));
            assert!((s * s + c * c - 1.0).abs() < 1e-3, "{t} {want}");
        }
        assert!((sin_turn(0.25) - 1.0).abs() < 2e-4 && sin_turn(0.5).abs() < 1e-5);
        assert!((sin_turn(1.0 / 12.0) - 0.5).abs() < 1e-4);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-259
    fn shapes_have_their_area() {
        let mut fb = vec![0u16; 100 * 100];
        Canvas::new(&mut fb, 100).disc((50.0, 50.0), 20.0, Color::WHITE);
        assert!((area(&fb) - 1256.6).abs() < 15.0, "{}", area(&fb));
        fb.fill(0);
        let half = Arc {
            r: 30.0,
            t: 6.0,
            start: 0,
            sweep: 2048,
        };
        Canvas::new(&mut fb, 100).arc((50.0, 50.0), &half, Color::WHITE);
        // half a ring and two half-disc caps
        assert!((area(&fb) - (508.9 + 28.3)).abs() < 12.0, "{}", area(&fb));
        fb.fill(0);
        Canvas::new(&mut fb, 100).line((20.0, 20.0), (80.0, 80.0), (4.0, Color::WHITE));
        assert!(
            (area(&fb) - (84.85 * 4.0 + 12.6)).abs() < 12.0,
            "{}",
            area(&fb)
        );
        fb.fill(0);
        Canvas::new(&mut fb, 100).border(Rect::new((10, 10), (60, 40)), (8, 2), Color::WHITE);
        assert!((area(&fb) - 372.0).abs() < 15.0, "{}", area(&fb));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-259
    fn nothing_is_drawn_outside_the_clip() {
        let mut fb = vec![0u16; 100 * 100];
        let mut cv = Canvas::new(&mut fb, 100);
        cv.clip = Rect::new((40, 40), (10, 10));
        cv.round(Rect::new((-20, -20), (300, 300)), 30, Color::WHITE);
        cv.text((30, 30), (Font::L, Color::WHITE), "Wide text off the edge");
        cv.line((-50.0, 45.0), (500.0, 45.0), (3.0, Color::WHITE));
        let lit = fb.iter().filter(|p| **p != 0).count();
        assert_eq!(lit, 100);
    }
}
