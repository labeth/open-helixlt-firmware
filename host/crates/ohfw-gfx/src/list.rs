// ENGMODEL-OWNER-UNIT: FU-FW-UI
//! A frame as a list of shapes, and the tile renderer that brings a frame buffer up to it.
//!
//! The screen is divided into 80 x 16 tiles. A tile's hash covers every shape that touches it, in
//! order, so a tile whose hash is unchanged already shows the right pixels. Each of the two frame
//! buffers keeps its own hashes.
use crate::canvas::{bounds, Arc};
use crate::{Canvas, Color, Font, Rect, HEIGHT, WIDTH};
use alloc::string::String;
use alloc::vec::Vec;

pub const TILE_W: usize = 80;
pub const TILE_H: usize = 16;
const COLS: usize = WIDTH / TILE_W;
pub const TILES: usize = COLS * HEIGHT / TILE_H;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// A shape; positions of discs, arcs and lines in half pixels.
#[derive(Clone, Copy, Debug)]
enum Op {
    Fill,
    Round(i16),
    Border(i16, i16),
    Disc,
    /// thickness, start, sweep
    Arc(i16, i16, i16),
    /// ends and thickness
    Line([i16; 4], i16),
    /// font, bytes `from..from + len` of the list's text
    Text(Font, u16, u16),
}

impl Op {
    /// What tells two shapes in one place apart (the text itself comes on top).
    // TRLC-LINKS: REQ-FW-259
    fn key(&self) -> [i16; 6] {
        match *self {
            Op::Fill => [1, 0, 0, 0, 0, 0],
            Op::Round(a) => [2, a, 0, 0, 0, 0],
            Op::Border(a, b) => [3, a, b, 0, 0, 0],
            Op::Disc => [4, 0, 0, 0, 0, 0],
            Op::Arc(a, b, c) => [5, a, b, c, 0, 0],
            Op::Line([a, b, c, d], t) => [6, a, b, c, d, t],
            Op::Text(f, ..) => [7, f as i16, 0, 0, 0, 0],
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Item {
    /// What the shape may touch; for `Fill`, `Round`, `Border` the shape itself, for `Disc` and
    /// `Arc` centre (x, y) and radius (w) in half pixels.
    r: Rect,
    op: Op,
    c: Color,
}

/// A shape as it is read back from a list: what is on the screen, without looking at pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape<'a> {
    /// A filled rectangle, whatever its corners.
    Plate,
    Border,
    Disc,
    /// Start and sweep in 1/4096 turn clockwise from twelve o'clock.
    Ring(i32, i32),
    Line,
    /// An icon is the character that [`crate::icon()`] gives for its name.
    Text(Font, &'a str),
}

/// A frame: shapes in drawing order.
#[derive(Debug, Default)]
pub struct List {
    items: Vec<Item>,
    text: String,
}

// TRLC-LINKS: REQ-FW-259
fn half(v: i32) -> f32 {
    v as f32 * 0.5
}

impl Item {
    /// The pixels the shape may change.
    // TRLC-LINKS: REQ-FW-259
    fn touches(&self) -> Rect {
        match self.op {
            Op::Disc | Op::Arc(..) => {
                let (x, y, r) = (half(self.r.x), half(self.r.y), half(self.r.w));
                bounds((x - r, y - r), (x + r, y + r))
            }
            Op::Line(p, t) => {
                let [x0, y0, x1, y1] = p.map(|v| half(v as i32));
                let r = half(t as i32) / 2.0;
                bounds(
                    (x0.min(x1) - r, y0.min(y1) - r),
                    (x0.max(x1) + r, y0.max(y1) + r),
                )
            }
            // glyphs may overhang the pen's path a little (the tuner's figures by more)
            Op::Text(..) => Rect::new((self.r.x - 8, self.r.y), (self.r.w + 16, self.r.h)),
            _ => self.r,
        }
    }

    // TRLC-LINKS: REQ-FW-259
    fn hash(&self, text: &str) -> u32 {
        let mut h = Hash(0x811C_9DC5);
        for v in [self.r.x, self.r.y, self.r.w, self.r.h, self.c.0 as i32] {
            h.add(v as u32);
        }
        h.words(&self.op.key());
        if let Op::Text(_, from, len) = self.op {
            for b in text[from as usize..][..len as usize].bytes() {
                h.add(b as u32);
            }
        }
        h.0
    }

    // TRLC-LINKS: REQ-FW-259
    fn draw(&self, cv: &mut Canvas, text: &str) {
        let r = self.r;
        match self.op {
            Op::Fill => cv.fill(r, self.c),
            Op::Round(rad) => cv.round(r, rad as i32, self.c),
            Op::Border(rad, t) => cv.border(r, (rad as i32, t as i32), self.c),
            Op::Disc => cv.disc((half(r.x), half(r.y)), half(r.w), self.c),
            Op::Arc(t, start, sweep) => {
                let a = Arc {
                    r: half(r.w),
                    t: half(t as i32),
                    start: start as i32,
                    sweep: sweep as i32,
                };
                cv.arc((half(r.x), half(r.y)), &a, self.c);
            }
            Op::Line(p, t) => {
                let [x0, y0, x1, y1] = p.map(|v| half(v as i32));
                cv.line((x0, y0), (x1, y1), (half(t as i32), self.c));
            }
            Op::Text(f, from, len) => {
                cv.text(
                    (r.x, r.y),
                    (f, self.c),
                    &text[from as usize..][..len as usize],
                );
            }
        }
    }
}

/// FNV-1a over words, with a final mix by the user.
struct Hash(u32);

impl Hash {
    // TRLC-LINKS: REQ-FW-259
    #[inline(always)]
    fn add(&mut self, v: u32) {
        self.0 = (self.0 ^ v).wrapping_mul(0x0100_0193).rotate_left(13);
    }
    // TRLC-LINKS: REQ-FW-259
    fn words(&mut self, v: &[i16]) {
        for x in v {
            self.add(*x as u16 as u32);
        }
    }
}

impl List {
    // TRLC-LINKS: REQ-FW-259
    pub fn clear(&mut self) {
        self.items.clear();
        self.text.clear();
    }
    // TRLC-LINKS: REQ-FW-259
    pub fn len(&self) -> usize {
        self.items.len()
    }
    /// Whether `s` is part of the text on the screen.
    // TRLC-LINKS: REQ-FW-259
    pub fn shows(&self, s: &str) -> bool {
        self.text.contains(s)
    }
    /// The shapes in drawing order: where each is, its colour, and what it is.
    // TRLC-LINKS: REQ-FW-259
    pub fn shapes(&self) -> impl Iterator<Item = (Rect, Color, Shape<'_>)> {
        let what = |op: Op| match op {
            Op::Fill | Op::Round(_) => Shape::Plate,
            Op::Border(..) => Shape::Border,
            Op::Disc => Shape::Disc,
            Op::Arc(_, start, sweep) => Shape::Ring(start as i32, sweep as i32),
            Op::Line(..) => Shape::Line,
            Op::Text(f, from, len) => Shape::Text(f, &self.text[from as usize..][..len as usize]),
        };
        let place = |i: &Item| match i.op {
            Op::Text(..) => i.r,
            _ => i.touches(),
        };
        self.items.iter().map(move |i| (place(i), i.c, what(i.op)))
    }
    // TRLC-LINKS: REQ-FW-259
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    // TRLC-LINKS: REQ-FW-259
    fn push(&mut self, r: Rect, op: Op, c: Color) {
        self.items.push(Item { r, op, c });
    }
    // TRLC-LINKS: REQ-FW-259
    pub fn fill(&mut self, r: Rect, c: Color) {
        if !r.is_empty() {
            self.push(r, Op::Fill, c);
        }
    }
    /// A filled rectangle with corner radius `rad`.
    // TRLC-LINKS: REQ-FW-259
    pub fn round(&mut self, r: Rect, rad: i32, c: Color) {
        if !r.is_empty() {
            self.push(r, Op::Round(rad as i16), c);
        }
    }
    /// A border of `t` pixels inside `r`, corner radius `rad`.
    // TRLC-LINKS: REQ-FW-259
    pub fn border(&mut self, r: Rect, (rad, t): (i32, i32), c: Color) {
        if !r.is_empty() {
            self.push(r, Op::Border(rad as i16, t as i16), c);
        }
    }
    /// A disc of radius `r2` half pixels; centre in pixels.
    // TRLC-LINKS: REQ-FW-259
    pub fn disc(&mut self, (x, y): (i32, i32), r2: i32, c: Color) {
        self.push(Rect::new((2 * x, 2 * y), (r2, r2)), Op::Disc, c);
    }
    /// A disc of radius `r2` around a centre, both in half pixels.
    // TRLC-LINKS: REQ-FW-259
    pub fn dot2(&mut self, (x2, y2): (i32, i32), r2: i32, c: Color) {
        self.push(Rect::new((x2, y2), (r2, r2)), Op::Disc, c);
    }
    /// An arc of a ring (radius and thickness in pixels), start and sweep in 1/4096 turn clockwise
    /// from twelve o'clock.
    // TRLC-LINKS: REQ-FW-259
    pub fn arc(
        &mut self,
        (x, y): (i32, i32),
        (r, t): (i32, i32),
        (start, sweep, c): (i32, i32, Color),
    ) {
        self.push(
            Rect::new((2 * x, 2 * y), (2 * r, 2 * r)),
            Op::Arc(
                2 * t as i16,
                start.rem_euclid(4096) as i16,
                sweep.clamp(0, 4096) as i16,
            ),
            c,
        );
    }
    /// A stroke with round ends; coordinates and thickness in half pixels.
    // TRLC-LINKS: REQ-FW-259
    pub fn line2(&mut self, a: (i32, i32), b: (i32, i32), (t, c): (i32, Color)) {
        let p = [a.0 as i16, a.1 as i16, b.0 as i16, b.1 as i16];
        self.push(Rect::default(), Op::Line(p, t as i16), c);
    }

    /// Text whose line starts (or is centred, or ends) at `x`, line top at `y`; its width.
    // TRLC-LINKS: REQ-FW-259
    pub fn text(&mut self, (x, y): (i32, i32), (f, c, a): (Font, Color, Align), s: &str) -> i32 {
        let w = f.width(s);
        let x = match a {
            Align::Left => x,
            Align::Center => x - w / 2,
            Align::Right => x - w,
        };
        let from = self.text.len();
        if s.is_empty() || from + s.len() > u16::MAX as usize {
            return 0;
        }
        self.text.push_str(s);
        let op = Op::Text(f, from as u16, s.len() as u16);
        self.push(Rect::new((x, y), (w, f.line())), op, c);
        w
    }

    /// Text centred vertically in `r` and aligned in it, cut with an ellipsis when too long.
    // TRLC-LINKS: REQ-FW-259
    pub fn text_in(&mut self, r: Rect, style: (Font, Color, Align), s: &str) -> i32 {
        let (f, _, a) = style;
        // optical centre: half the capital height above the baseline
        let y = r.y + r.h / 2 - (f.ascent() - f.glyph('H').h / 2);
        let x = match a {
            Align::Left => r.x,
            Align::Center => r.x + r.w / 2,
            Align::Right => r.right(),
        };
        if f.width(s) <= r.w {
            return self.text((x, y), style, s);
        }
        let n = f.fit(s, r.w - f.width("…"));
        let mut cut = String::from(s[..n].trim_end());
        cut.push('…');
        self.text((x, y), style, &cut)
    }

    /// An icon by name, its box's top left at `at`.
    // TRLC-LINKS: REQ-FW-259
    pub fn icon(&mut self, at: (i32, i32), (f, c): (Font, Color), name: &str) {
        if let Some(ch) = crate::icon(name) {
            let mut b = [0u8; 4];
            self.text(at, (f, c, Align::Left), ch.encode_utf8(&mut b));
        }
    }

    /// Draw what touches the canvas's clip.
    // TRLC-LINKS: REQ-FW-259
    pub fn draw(&self, cv: &mut Canvas) {
        for i in &self.items {
            if !i.touches().intersect(cv.clip).is_empty() {
                i.draw(cv, &self.text);
            }
        }
    }

    /// The hash of every tile.
    // TRLC-LINKS: REQ-FW-259
    fn hashes(&self, out: &mut [u32; TILES]) {
        out.fill(1);
        for i in &self.items {
            let r = i.touches().intersect(Rect::SCREEN);
            if r.is_empty() {
                continue;
            }
            let h = i.hash(&self.text);
            let cols = r.x as usize / TILE_W..(r.right() as usize).div_ceil(TILE_W);
            let rows = r.y as usize / TILE_H..(r.bottom() as usize).div_ceil(TILE_H);
            for row in out.chunks_exact_mut(COLS).take(rows.end).skip(rows.start) {
                row[cols.clone()].iter_mut().for_each(|t| mix(t, h));
            }
        }
    }
}

/// Add a shape's hash to a tile's.
// TRLC-LINKS: REQ-FW-259
fn mix(tile: &mut u32, h: u32) {
    let mut t = Hash(*tile);
    t.add(h);
    *tile = t.0;
}

/// The wanted frame and what each of two frame buffers shows.
#[derive(Debug)]
pub struct Screen {
    pub list: List,
    want: [u32; TILES],
    shown: [[u32; TILES]; 2],
}

impl Default for Screen {
    // TRLC-LINKS: REQ-FW-259
    fn default() -> Self {
        Screen {
            list: List::default(),
            want: [0; TILES],
            shown: [[0; TILES]; 2],
        }
    }
}

impl Screen {
    /// Call after filling `list`: finds what changed.
    // TRLC-LINKS: REQ-FW-259
    pub fn update(&mut self) {
        self.list.hashes(&mut self.want);
    }

    /// Something else wrote into the buffers: every tile is drawn again.
    // TRLC-LINKS: REQ-FW-259
    pub fn invalidate(&mut self) {
        self.shown = [[0; TILES]; 2];
    }

    /// Tiles buffer `b` lacks.
    // TRLC-LINKS: REQ-FW-259
    pub fn pending(&self, b: usize) -> usize {
        let pairs = self.want.iter().zip(&self.shown[b & 1]);
        pairs.filter(|(w, s)| w != s).count()
    }

    /// Redraw changed tiles of buffer `b` (`fb`) until about `budget` units of work
    /// ([`Canvas::cost`]) are done; at least one tile. True when the buffer shows the frame.
    // TRLC-LINKS: REQ-FW-259
    pub fn step(&mut self, b: usize, fb: &mut [u16], budget: u32) -> bool {
        let mut cv = Canvas::new(fb, WIDTH);
        for t in 0..TILES {
            if self.shown[b & 1][t] == self.want[t] {
                continue;
            }
            if cv.cost >= budget {
                return false;
            }
            let at = ((t % COLS * TILE_W) as i32, (t / COLS * TILE_H) as i32);
            cv.clip = Rect::new(at, (TILE_W as i32, TILE_H as i32));
            // looking at the list costs a little for every shape
            cv.cost += 4 * self.list.items.len() as u32;
            self.list.draw(&mut cv);
            self.shown[b & 1][t] = self.want[t];
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    // TRLC-LINKS: REQ-FW-259
    fn frame(l: &mut List, v: i32) {
        l.clear();
        l.fill(Rect::SCREEN, Color::hex(0x101018));
        l.round(Rect::new((20, 20), (300, 120)), 12, Color::hex(0x303040));
        l.arc((400, 240), (60, 9), (2560, 20 * v, Color::WHITE));
        l.line2((800, 480), (700 + v, 420), (6, Color::WHITE));
        l.disc((500, 300), 41, Color::hex(0xFF8000));
        l.border(Rect::new((500, 20), (200, 90)), (10, 2), Color::WHITE);
        let s = alloc::format!("Value {v}");
        l.text((60, 60), (Font::L, Color::WHITE, Align::Left), &s);
        l.text_in(
            Rect::new((600, 400), (90, 30)),
            (Font::M, Color::WHITE, Align::Center),
            "much too long",
        );
        l.icon((700, 200), (Font::Icon48, Color::WHITE), "amp");
    }

    #[test]
    // TRLC-LINKS: REQ-FW-259
    fn tiles_equal_a_whole_frame() {
        let mut s = Screen::default();
        let mut fb = [vec![0u16; WIDTH * HEIGHT], vec![0u16; WIDTH * HEIGHT]];
        for (n, v) in [0, 10, 11, 11, 90].into_iter().enumerate() {
            frame(&mut s.list, v);
            s.update();
            let b = n & 1;
            while !s.step(b, &mut fb[b], 5000) {}
            let mut whole = vec![0u16; WIDTH * HEIGHT];
            s.list.draw(&mut Canvas::new(&mut whole, WIDTH));
            assert!(whole == fb[b], "frame {n}");
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-259
    fn only_changed_tiles_are_drawn() {
        let mut s = Screen::default();
        let mut fb = vec![0u16; WIDTH * HEIGHT];
        frame(&mut s.list, 5);
        s.update();
        assert_eq!(s.pending(0), TILES);
        assert!(s.step(0, &mut fb, u32::MAX));
        frame(&mut s.list, 5);
        s.update();
        assert_eq!((s.pending(0), s.pending(1)), (0, TILES));
        frame(&mut s.list, 6);
        s.update();
        assert!(s.pending(0) < 40, "{}", s.pending(0));
        s.invalidate();
        assert_eq!(s.pending(0), TILES);
    }

    /// The box of the lit pixels of a list: left, top, right, bottom (the last two excluded).
    // TRLC-LINKS: REQ-FW-259
    fn lit(l: &List) -> [i32; 4] {
        let mut fb = vec![0u16; WIDTH * HEIGHT];
        l.draw(&mut Canvas::new(&mut fb, WIDTH));
        let on = (0..fb.len()).filter(|i| fb[*i] != 0);
        let first = [WIDTH as i32, HEIGHT as i32, 0, 0];
        on.fold(first, |[l, t, r, b], i| {
            let (x, y) = ((i % WIDTH) as i32, (i / WIDTH) as i32);
            [l.min(x), t.min(y), r.max(x + 1), b.max(y + 1)]
        })
    }

    #[test]
    // TRLC-LINKS: REQ-FW-259
    fn text_stands_where_it_is_aligned() {
        let r = Rect::new((300, 200), (200, 60));
        let f = Font::L;
        for (a, near) in [
            (Align::Left, 300),
            (Align::Center, 400),
            (Align::Right, 500),
        ] {
            let mut l = List::default();
            let w = l.text_in(r, (f, Color::WHITE, a), "HEH");
            assert_eq!(w, f.width("HEH"));
            let [x0, y0, x1, y1] = lit(&l);
            let edge = match a {
                Align::Left => x0,
                Align::Center => (x0 + x1) / 2,
                Align::Right => x1,
            };
            assert!((edge - near).abs() <= 4, "{a:?} {edge}");
            assert!(((y0 + y1) / 2 - 230).abs() <= 1, "{y0} {y1}");
            assert_eq!(y1 - y0, f.glyph('H').h);
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-259
    fn long_text_is_cut_to_its_place() {
        let mut l = List::default();
        let style = (Font::M, Color::WHITE, Align::Left);
        let w = l.text_in(Rect::new((100, 100), (90, 30)), style, "much too long");
        assert!((60..=90).contains(&w), "{w}");
        assert!(l.shows("…") && l.shows("much") && !l.shows("long"));
        assert_eq!((l.text((0, 0), style, ""), l.len()), (0, 1));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-259
    fn an_arc_turns_clockwise_from_twelve() {
        let quarter = |start| {
            let mut l = List::default();
            l.arc((400, 240), (100, 2), (start, 1024, Color::WHITE));
            lit(&l)
        };
        for (start, want) in [
            (0, [400, 140, 500, 240]),
            (1024, [400, 240, 500, 340]),
            (2048, [300, 240, 400, 340]),
            (-1024, [300, 140, 400, 240]),
        ] {
            let got = quarter(start);
            let off = got.iter().zip(want).map(|(a, b)| (a - b).abs()).max();
            assert!(off <= Some(2), "{start}: {got:?}");
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-259
    fn shapes_stand_where_they_are_put() {
        type Put = fn(&mut List, Rect, Color);
        let c = Color::WHITE;
        let r = Rect::new((30, 40), (50, 60));
        let shapes: [(Put, [i32; 4]); 5] = [
            (|l, r, c| l.fill(r, c), [30, 40, 80, 100]),
            (|l, r, c| l.round(r, 9, c), [30, 40, 80, 100]),
            (|l, r, c| l.border(r, (9, 2), c), [30, 40, 80, 100]),
            (|l, r, c| l.disc((r.x, r.y), 20, c), [20, 30, 40, 50]),
            (|l, r, c| l.dot2((r.x, r.y), 20, c), [5, 10, 25, 30]),
        ];
        for (n, (put, want)) in shapes.into_iter().enumerate() {
            let mut l = List::default();
            put(&mut l, r, c);
            assert_eq!(lit(&l), want, "shape {n}");
            l.clear();
            put(&mut l, Rect::new((30, 40), (0, 60)), c);
            assert_eq!(l.is_empty(), n < 3, "shape {n}");
        }
    }
}
