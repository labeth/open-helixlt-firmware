// ENGMODEL-OWNER-UNIT: FU-FW-UI
//! The controls of a module, each drawn in the column above its knob. Every kind has its own
//! shape, so that a player sees what turning it will do.
use crate::theme::{self, BG, LINE, RAISED, SURFACE, TEXT, TEXT2, TEXT3};
use crate::ui::{Item, Scale, Widget};
use crate::Chosen;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use ohfw_gfx::{Align, Color, Font, List, Rect};

/// How a control is drawn.
#[derive(Clone, Copy, Debug)]
pub struct Look<'a> {
    /// The module's colour.
    pub accent: Color,
    /// The module is on (off: no colour).
    pub on: bool,
    /// This control was touched last.
    pub touched: bool,
    /// A module page (tall) or the strip under another page (short).
    pub big: bool,
    /// The library item a data control has chosen; without a name: none.
    pub item: Chosen<'a>,
}

impl Look<'_> {
    // TRLC-LINKS: REQ-FW-258
    fn ink(&self) -> Color {
        if self.on {
            theme::readable(self.accent)
        } else {
            TEXT3
        }
    }
    // TRLC-LINKS: REQ-FW-258
    fn text(&self) -> Color {
        if self.on {
            TEXT
        } else {
            TEXT2
        }
    }
    /// Of two sizes the one for a module page or the one for a strip.
    // TRLC-LINKS: REQ-FW-258
    fn by<T>(&self, page: T, strip: T) -> T {
        if self.big {
            page
        } else {
            strip
        }
    }
    /// The ground a control lies on.
    // TRLC-LINKS: REQ-FW-258
    fn ground(&self) -> Color {
        if self.touched {
            BG
        } else {
            SURFACE
        }
    }
    /// The filled plate of a choice and the ink on it.
    // TRLC-LINKS: REQ-FW-258
    fn plate(&self, off: (Color, Color)) -> (Color, Color) {
        if self.on {
            (self.accent, theme::on(self.accent))
        } else {
            off
        }
    }
}

/// Start and sweep of a knob's scale, 1/4096 turn from twelve o'clock.
const KNOB_FROM: i32 = -1536;
const KNOB_SWEEP: i32 = 3072;

/// Height a control needs: on a module page, in a strip.
pub const BIG_H: i32 = 284;
pub const STRIP_H: i32 = 124;

/// One control to draw: the box under its label, the control, its value and look.
struct Ctl<'a> {
    b: Rect,
    item: &'a Item,
    v: f32,
    k: &'a Look<'a>,
}

/// Draw `item` with value `v` into `cell` ([`BIG_H`] or [`STRIP_H`] high).
// TRLC-LINKS: REQ-FW-258
pub fn control(l: &mut List, (cell, k): (Rect, &Look), (item, v): (&Item, f32)) {
    if k.touched {
        l.round(cell, 12, SURFACE);
        let mark = Rect::new((cell.x + cell.w / 2 - 18, cell.y), (36, 3));
        l.round(mark, 1, k.ink());
    }
    label(l, (cell, k), &item.label);
    let top = k.by(44, 28);
    let c = Ctl {
        b: Rect::new((cell.x, cell.y + top), (cell.w, cell.h - top)),
        item,
        v,
        k,
    };
    (c.drawing())(&c, l);
}

/// Height of a meter: its name and value over its bar.
pub const METER_H: i32 = 34;

/// A meter: name and value, and a bar of blocks under them. The last two blocks are taller and
/// warn.
// TRLC-LINKS: REQ-FW-258
pub fn meter(l: &mut List, (r, ink): (Rect, Color), (item, v): (&Item, f32)) {
    const BLOCKS: i32 = 14;
    let (value, _) = item.value_text(v);
    let top = Rect::new((r.x, r.y), (r.w, 20));
    let w = l.text((top.right(), r.y), (Font::S, TEXT, Align::Right), &value);
    let name = Rect::new((r.x, r.y), (r.w - w - 6, 20));
    l.text_in(name, (Font::S, TEXT2, Align::Left), &item.label);
    let lit = (item.norm(v) * BLOCKS as f32 + 0.5) as i32;
    let row = Rect::new((r.x, r.y + 24), (r.w, 8));
    for i in 0..BLOCKS {
        let warns = i >= BLOCKS - 2;
        let c = match (i < lit, warns) {
            (false, _) => RAISED,
            (true, true) => theme::WARN,
            (true, false) => ink,
        };
        let b = row.col(i, (BLOCKS, 2));
        let up = 2 * warns as i32;
        l.round(Rect::new((b.x, b.y - up), (b.w, b.h + up)), 2, c);
    }
}

/// The name over a control; one that is too long is tried in the small font before it is cut.
// TRLC-LINKS: REQ-FW-258
fn label(l: &mut List, (cell, k): (Rect, &Look), s: &str) {
    let r = Rect::new((cell.x + 4, cell.y + 5), (cell.w - 8, k.by(34, 26)));
    let c = if k.touched { TEXT } else { TEXT2 };
    let f = fitting(s, r.w, k.by(Font::M, Font::S));
    l.text_in(r, (f, c, Align::Center), s);
}

/// `s` broken at spaces into at most `max` lines of width `w`; the last one takes the rest.
// TRLC-LINKS: REQ-FW-258
pub fn wrap(f: Font, s: &str, (w, max): (i32, usize)) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in s.split_whitespace() {
        let full = out.len() == max;
        match out.last_mut() {
            Some(l) if full || f.width(l) + f.width(" ") + f.width(word) <= w => {
                l.push(' ');
                l.push_str(word);
            }
            _ => out.push(word.into()),
        }
    }
    out
}

/// `f`, or the small font when `s` is wider than `w`.
// TRLC-LINKS: REQ-FW-258
pub fn fitting(s: &str, w: i32, f: Font) -> Font {
    if f.width(s) > w {
        Font::S
    } else {
        f
    }
}

/// Lines of text centred in `r`, each `h` high; a line that is too wide gets the small font.
// TRLC-LINKS: REQ-FW-258
fn paragraph(l: &mut List, (r, h): (Rect, i32), (f, c, s): (Font, Color, &str)) {
    let lines = wrap(f, s, (r.w, (r.h / h) as usize));
    let y = r.y + (r.h - h * lines.len() as i32) / 2;
    for (i, s) in lines.iter().enumerate() {
        let row = Rect::new((r.x, y + h * i as i32), (r.w, h));
        l.text_in(row, (fitting(s, r.w, f), c, Align::Center), s);
    }
}

/// Where in a list of `n` entry `i` is: a bar with a moving part.
// TRLC-LINKS: REQ-FW-258
pub fn position(l: &mut List, (r, c): (Rect, Color), (i, n): (i32, i32)) {
    if n > 1 {
        l.round(r, r.h / 2, RAISED);
        let w = (r.w / n).max(10);
        let part = Rect::new((r.x + (r.w - w) * i / (n - 1), r.y), (w, r.h));
        l.round(part, r.h / 2, c);
    }
}

/// A small arrow head at `at`; `dir` 1 up, -1 down.
// TRLC-LINKS: REQ-FW-258
pub fn chevron(l: &mut List, (x, y): (i32, i32), (dir, c): (i32, Color)) {
    let (x2, y2) = (2 * x, 2 * y);
    l.line2((x2 - 14, y2 + 6 * dir), (x2, y2 - 6 * dir), (5, c));
    l.line2((x2, y2 - 6 * dir), (x2 + 14, y2 + 6 * dir), (5, c));
}

/// Arrows above and below a box, each lit while there is something in its direction.
// TRLC-LINKS: REQ-FW-258
fn arrows(l: &mut List, r: Rect, (up, down): (bool, bool)) {
    let c = |live| if live { TEXT2 } else { RAISED };
    let x = r.x + r.w / 2;
    chevron(l, (x, r.y - 13), (1, c(up)));
    chevron(l, (x, r.bottom() + 13), (-1, c(down)));
}

/// Draws one kind of control.
type Draw<'a> = fn(&Ctl<'a>, &mut List);

impl<'a> Ctl<'a> {
    /// The drawing of the control's kind in this size.
    // TRLC-LINKS: REQ-FW-258
    fn drawing(&self) -> Draw<'a> {
        // by the number of `Widget`: on a page, in a strip
        let draw: [[Draw<'a>; 2]; 8] = [
            [Ctl::knob, Ctl::knob],
            [Ctl::slider, Ctl::slider],
            [Ctl::wheel, Ctl::chooser],
            [Ctl::radio, Ctl::chooser],
            [Ctl::switch, Ctl::switch],
            [Ctl::button, Ctl::button],
            [Ctl::number, Ctl::number],
            [Ctl::data, Ctl::data_strip],
        ];
        // more choices than there is room for roll past like a menu
        let w = match self.item.widget {
            Widget::Radio if self.item.choices.len() > 5 => Widget::Menu,
            w => w,
        };
        draw.get(w as usize).unwrap_or(&draw[0])[self.k.by(0, 1)]
    }

    // TRLC-LINKS: REQ-FW-258
    fn middle(&self) -> i32 {
        self.b.x + self.b.w / 2
    }

    /// The name of the chosen library item, the colour of its sign, and the ink of the name.
    // TRLC-LINKS: REQ-FW-258, REQ-FW-261
    fn chosen(&self) -> Option<(&str, Color, Color)> {
        let k = self.k;
        (!k.item.name.is_empty()).then(|| (k.item.name, k.ink(), k.text()))
    }

    /// A chosen library item on a strip.
    // TRLC-LINKS: REQ-FW-258, REQ-FW-261
    fn data_strip(&self, l: &mut List) {
        let r = Rect::new((self.b.x + 5, self.b.y + 8), (self.b.w - 10, 72));
        l.round(r, 9, self.k.ground());
        let (name, _, c) = self.chosen().unwrap_or(("Choose", RAISED, TEXT3));
        let note = self.k.item.note;
        let h = if note.is_empty() { 64 } else { 42 };
        let text = Rect::new((r.x + 6, r.y + 4), (r.w - 12, h));
        paragraph(l, (text, 21), (Font::S, c, name));
        let r = Rect::new((r.x + 4, r.y + 48), (r.w - 8, 20));
        l.text_in(r, (Font::S, TEXT2, Align::Center), note);
    }

    /// The name of the chosen library item under its sign; the knob is pushed or turned to choose.
    // TRLC-LINKS: REQ-FW-258, REQ-FW-261
    fn data(&self, l: &mut List) {
        let none = ("Nothing chosen", RAISED, TEXT3);
        let (name, sign, c) = self.chosen().unwrap_or(none);
        let r = Rect::new((self.b.x + 5, self.b.y + 4), (self.b.w - 10, 190));
        l.round(r, 12, self.k.ground());
        l.border(r, (12, 2), sign);
        let icon = match self.item.param.data_kind() {
            Some(1) => "amp",
            _ => "cab",
        };
        let at = (r.x + (r.w - 28) / 2, r.y + 14);
        let ink = if sign == RAISED { TEXT3 } else { sign };
        l.icon(at, (Font::Icon28, ink), icon);
        let text = Rect::new((r.x + 7, r.y + 44), (r.w - 14, 84));
        paragraph(l, (text, 28), (Font::M, c, name));
        let note = Rect::new((r.x + 7, r.y + 134), (r.w - 14, 46));
        paragraph(l, (note, 22), (Font::S, TEXT2, self.k.item.note));
        let r = Rect::new((self.b.x, r.bottom() + 6), (self.b.w, 24));
        l.text_in(r, (Font::S, TEXT3, Align::Center), "Push to choose");
    }

    /// Value text centred on `(cx, cy)` in width `w`, the unit below it.
    // TRLC-LINKS: REQ-FW-258
    fn reading(&self, l: &mut List, ((cx, cy), w): ((i32, i32), i32)) {
        let k = self.k;
        let (val, unit) = self.item.value_text(self.v);
        let sizes = [k.by(Font::L, Font::M), Font::M];
        let fits = sizes.into_iter().find(|f| f.width(&val) <= w);
        let style = (fits.unwrap_or(Font::S), k.text(), Align::Center);
        let up = if unit.is_empty() { 0 } else { k.by(9, 6) };
        l.text_in(Rect::new((cx - w / 2, cy - up - 16), (w, 32)), style, &val);
        let r = Rect::new((cx - w / 2, cy + k.by(8, 5)), (w, 20));
        l.text_in(r, (Font::S, TEXT3, Align::Center), &unit);
    }

    /// Where the filled part of a knob's ring starts: zero for a range with both signs.
    // TRLC-LINKS: REQ-FW-258
    fn origin(&self) -> f32 {
        let p = &self.item.param;
        let both = p.min < 0.0 && p.max > 0.0;
        if both && self.item.scale == Scale::Lin {
            0.0
        } else {
            p.min
        }
    }

    /// A ring filled up to the value; a mark at the default.
    // TRLC-LINKS: REQ-FW-258
    fn knob(&self, l: &mut List) {
        let k = self.k;
        let (r, t, top) = k.by((60, 11, 26), (42, 8, 10));
        let c = (self.middle(), self.b.y + top + r);
        let at = |v: f32| (self.item.norm(v) * KNOB_SWEEP as f32) as i32;
        let (now, zero) = (at(self.v), at(self.origin()));
        l.disc(c, 2 * (r - t - 5), k.ground());
        l.arc(c, (r, t), (KNOB_FROM, KNOB_SWEEP, RAISED));
        let from = KNOB_FROM + now.min(zero);
        l.arc(c, (r, t), (from, (now - zero).abs(), k.ink()));
        // the position itself: a light bead on the ring, seen without its colour
        let on_ring = |a: i32, rad: i32| {
            let turn = (KNOB_FROM + a) as f32 / 4096.0;
            let x = c.0 as f32 + rad as f32 * ohfw_gfx::sin_turn(turn);
            let y = c.1 as f32 - rad as f32 * ohfw_gfx::cos_turn(turn);
            ((x * 2.0 + 0.5) as i32, (y * 2.0 + 0.5) as i32)
        };
        l.dot2(on_ring(at(self.item.param.default), r + 6), 5, TEXT2);
        let bead = on_ring(now, r - t / 2);
        l.dot2(bead, t + 4, BG);
        l.dot2(bead, t, k.text());
        self.reading(l, (c, 2 * (r - t) - 8));
    }

    /// A fader: a groove with marks and a wide cap.
    // TRLC-LINKS: REQ-FW-258
    fn slider(&self, l: &mut List) {
        let k = self.k;
        let (h, w, cap) = k.by((158, 56, 22), (62, 40, 14));
        let (cx, top) = (self.middle(), self.b.y + 4);
        for i in 0..=4 {
            let y = top + cap / 2 + (h - cap) * i / 4;
            l.fill(Rect::new((cx - w / 2, y), (w, 2 - i % 2)), RAISED);
        }
        l.round(Rect::new((cx - 5, top), (10, h)), 5, BG);
        l.round(Rect::new((cx - 3, top + 1), (6, h - 2)), 3, RAISED);
        let y = top + ((1.0 - self.item.norm(self.v)) * (h - cap) as f32 + 0.5) as i32;
        let mid = y + cap / 2;
        l.round(Rect::new((cx - 3, mid), (6, top + h - 1 - mid)), 3, k.ink());
        let r = Rect::new((cx - w / 2 + 2, y), (w - 4, cap));
        l.round(r, 5, k.text());
        l.fill(Rect::new((r.x, mid - 1), (r.w, 2)), BG);
        self.below(l);
    }

    /// The reading under a tall control: value and unit on one line.
    // TRLC-LINKS: REQ-FW-258
    fn below(&self, l: &mut List) {
        let (b, k) = (self.b, self.k);
        let (val, unit) = self.item.value_text(self.v);
        let (f, y, h) = k.by((Font::L, b.y + 172, 36), (Font::M, b.y + 68, 26));
        let f = if f.width(&val) > b.w - 6 { Font::M } else { f };
        let gap = if unit.is_empty() { 0 } else { 5 };
        let (vw, uw) = (f.width(&val), Font::S.width(&unit) + gap);
        if vw + uw > b.w {
            let r = Rect::new((b.x + 2, y), (b.w - 4, 36));
            l.text_in(r, (Font::S, k.text(), Align::Center), &val);
            return;
        }
        let line = Rect::new((b.x + (b.w - vw - uw) / 2, y), (vw + 1, h));
        l.text_in(line, (f, k.text(), Align::Left), &val);
        // units stand on the value's baseline
        let base = line.y + h / 2 + f.glyph('H').h / 2;
        let at = (line.x + vw + gap, base - Font::S.ascent());
        l.text(at, (Font::S, TEXT3, Align::Left), &unit);
    }

    /// A list that rolls past a window: the choice and its neighbours.
    // TRLC-LINKS: REQ-FW-258
    fn wheel(&self, l: &mut List) {
        let n = self.item.choices.len() as i32;
        let cur = self.item.choice(self.v) as i32;
        let r = Rect::new((self.b.x + 5, self.b.y + 4), (self.b.w - 10, 190));
        l.round(r, 12, self.k.ground());
        for i in (cur - 2).max(0)..n.min(cur + 3) {
            self.wheel_row(l, r, (i as usize, i - cur));
        }
        let bar = Rect::new((r.x + 8, r.bottom() + 12), (r.w - 16, 4));
        position(l, (bar, self.k.ink()), (cur, n));
    }

    /// Choice `i`, `d` rows from the current one.
    // TRLC-LINKS: REQ-FW-258
    fn wheel_row(&self, l: &mut List, r: Rect, (i, d): (usize, i32)) {
        let name = &self.item.choices[i].0;
        let y = r.y + r.h / 2 + d * 36 + d.signum() * 6;
        if d == 0 {
            let row = Rect::new((r.x, y - 23), (r.w, 46));
            let (plate, c) = self.k.plate((LINE, TEXT));
            l.round(row, 10, plate);
            let f = fitting(name, row.w - 12, Font::M);
            l.text_in(row.inset(6), (f, c, Align::Center), name);
            return;
        }
        let row = Rect::new((r.x + 6, y - 16), (r.w - 12, 32));
        let near = d.abs() == 1;
        let (f, c) = if near {
            (Font::M, TEXT2)
        } else {
            (Font::S, TEXT3)
        };
        l.text_in(row, (fitting(name, row.w, f), c, Align::Center), name);
    }

    /// All choices with a mark at the current one.
    // TRLC-LINKS: REQ-FW-258
    fn radio(&self, l: &mut List) {
        let (b, k) = (self.b, self.k);
        let cur = self.item.choice(self.v);
        let n = self.item.choices.len() as i32;
        let y0 = b.y + 4 + (190 - (n * 42 - 6)) / 2;
        for (i, (name, _)) in self.item.choices.iter().enumerate() {
            let row = Rect::new((b.x + 5, y0 + 42 * i as i32), (b.w - 10, 36));
            let c = (row.x + 16, row.y + 18);
            let ink = if i == cur {
                l.round(row, 10, RAISED);
                l.disc(c, 18, k.ink());
                l.disc(c, 8, BG);
                k.text()
            } else {
                l.arc(c, (9, 2), (0, 4096, LINE));
                TEXT2
            };
            let t = Rect::new((row.x + 31, row.y), (row.w - 35, row.h));
            l.text_in(t, (fitting(name, t.w, Font::M), ink, Align::Left), name);
        }
    }

    /// A list on a strip: the choice between two arrows.
    // TRLC-LINKS: REQ-FW-258
    fn chooser(&self, l: &mut List) {
        let last = self.item.choices.len() - 1;
        let cur = self.item.choice(self.v);
        let r = Rect::new((self.b.x + 6, self.b.y + 26), (self.b.w - 12, 40));
        let (plate, c) = self.k.plate((RAISED, TEXT2));
        l.round(r, 9, plate);
        let name = &self.item.choices[cur].0;
        let f = fitting(name, r.w - 12, Font::M);
        l.text_in(r.inset(6), (f, c, Align::Center), name);
        arrows(l, r, (cur > 0, cur < last));
    }

    /// On and off: a sliding toggle and the word.
    // TRLC-LINKS: REQ-FW-258
    fn switch(&self, l: &mut List) {
        let k = self.k;
        let (w, h, top) = k.by((88, 48, 62), (64, 34, 14));
        let r = Rect::new((self.middle() - w / 2, self.b.y + top), (w, h));
        let rad = h / 2;
        if self.item.is_on(self.v) {
            l.round(r, rad, k.ink());
            l.disc((r.right() - rad, r.y + rad), h - 10, BG);
        } else {
            l.round(r, rad, SURFACE);
            l.border(r, (rad, 2), TEXT3);
            l.disc((r.x + rad, r.y + rad), h - 14, TEXT3);
        }
        self.word(l, ["Off", "On"]);
    }

    /// A momentary control: a pad, lit while it is held.
    // TRLC-LINKS: REQ-FW-258
    fn button(&self, l: &mut List) {
        let (r, y) = self.k.by((44, 86), (26, 31));
        let c = (self.middle(), self.b.y + y);
        let (ring, pad) = if self.item.is_on(self.v) {
            (self.k.ink(), self.k.ink())
        } else {
            (LINE, RAISED)
        };
        l.arc(c, (r, 4), (0, 4096, ring));
        l.disc(c, 2 * (r - 9), pad);
        self.word(l, ["Push", "Held"]);
    }

    /// The state of a switch or button in words (off, on).
    // TRLC-LINKS: REQ-FW-258
    fn word(&self, l: &mut List, words: [&str; 2]) {
        let on = self.item.is_on(self.v);
        let (f, y, h) = self.k.by((Font::L, 172, 36), (Font::M, 68, 26));
        let c = if on { self.k.text() } else { TEXT3 };
        let r = Rect::new((self.b.x, self.b.y + y), (self.b.w, h));
        l.text_in(r, (f, c, Align::Center), words[on as usize]);
    }

    /// A bare figure with arrows: a count or a value to be set exactly.
    // TRLC-LINKS: REQ-FW-258
    fn number(&self, l: &mut List) {
        let k = self.k;
        let (h, y) = k.by((88, 42), (44, 24));
        let r = Rect::new((self.b.x + 6, self.b.y + y), (self.b.w - 12, h));
        l.round(r, 10, k.ground());
        let edge = if k.touched { k.ink() } else { RAISED };
        l.border(r, (10, 2), edge);
        let p = &self.item.param;
        arrows(l, r, (self.v < p.max, self.v > p.min));
        let (val, unit) = self.item.value_text(self.v);
        let (r, s, below) = self.figure(r, (val, unit));
        let style = (self.figure_font(&s, r.w - 10), k.text(), Align::Center);
        l.text_in(r, style, &s);
        let u = Rect::new((r.x, r.bottom() - 7), (r.w, 20));
        l.text_in(u, (Font::S, TEXT3, Align::Center), &below);
    }

    /// The box and text of a number's figure, and the unit that goes below it.
    // TRLC-LINKS: REQ-FW-258
    fn figure(&self, r: Rect, (val, unit): (String, String)) -> (Rect, String, String) {
        if unit.is_empty() {
            (r, val, unit)
        } else if self.k.big {
            (Rect::new((r.x, r.y + 4), (r.w, r.h - 24)), val, unit)
        } else {
            (r, format!("{val} {unit}"), String::new())
        }
    }

    /// The largest font for a figure; the largest of all has figures and signs only.
    // TRLC-LINKS: REQ-FW-258
    fn figure_font(&self, s: &str, w: i32) -> Font {
        let plain = s.chars().all(|c| c.is_ascii() || c == '−');
        if self.k.big && plain && Font::Xl.width(s) <= w {
            Font::Xl
        } else {
            fitting(s, w, Font::L)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::Param;
    use alloc::vec;
    use ohfw_gfx::Canvas;

    const CELL: Rect = Rect {
        x: 20,
        y: 0,
        w: 120,
        h: STRIP_H,
    };

    /// A strip with a list whose chosen name is `name`.
    // TRLC-LINKS: REQ-FW-258
    fn strip(name: &str) -> Vec<u16> {
        drawn(Widget::Menu, vec![(name.into(), 0.0)], 0.0)
    }

    /// A strip with one control.
    // TRLC-LINKS: REQ-FW-258
    fn drawn(widget: Widget, choices: Vec<(String, f32)>, v: f32) -> Vec<u16> {
        pixels(&drawn_with(Chosen::default(), (widget, choices, v)))
    }

    /// The same with a library item chosen.
    // TRLC-LINKS: REQ-FW-258, REQ-FW-261
    fn drawn_with(chosen: Chosen, (widget, choices, v): (Widget, Vec<(String, f32)>, f32)) -> List {
        let item = Item {
            p: 0,
            label: String::new(),
            widget,
            unit: String::new(),
            scale: Scale::Lin,
            choices,
            tip: String::new(),
            param: Param {
                min: 0.0,
                max: 9.0,
                default: 0.0,
                step: 1.0,
                flags: 0,
            },
        };
        let look = Look {
            accent: TEXT,
            on: false,
            touched: false,
            big: false,
            item: chosen,
        };
        let mut l = List::default();
        control(&mut l, (CELL, &look), (&item, v));
        l
    }

    // TRLC-LINKS: REQ-FW-258
    fn pixels(l: &List) -> Vec<u16> {
        let mut fb = vec![0; 160 * STRIP_H as usize];
        l.draw(&mut Canvas::new(&mut fb, 160));
        fb
    }

    #[test]
    // TRLC-LINKS: REQ-FW-258
    fn a_list_shows_whether_it_goes_on() {
        let at = |n: usize, v: f32| {
            let names = (0..n).map(|i| ("same".into(), i as f32));
            drawn(Widget::Menu, names.collect(), v)
        };
        let [both, on, back] = [at(5, 2.0), at(2, 0.0), at(2, 1.0)];
        assert_eq!(
            [at(3, 0.0), at(3, 1.0), at(3, 2.0)],
            [on, both.clone(), back.clone()]
        );
        assert_ne!(both, back);
    }

    /// The largest font would fit the width of a short figure, but not a strip's height.
    #[test]
    // TRLC-LINKS: REQ-FW-258
    fn a_figure_in_a_strip_is_no_higher_than_its_font() {
        let [one, eight] = [1.0, 8.0].map(|v| drawn(Widget::Number, vec![], v));
        let changed = (0..one.len()).filter(|i| one[*i] != eight[*i]);
        let rows: Vec<usize> = changed.map(|i| i / 160).collect();
        let high = rows.last().unwrap() - rows[0] + 1;
        assert!((10..=28).contains(&high), "{high}");
    }

    #[test]
    // TRLC-LINKS: REQ-FW-258, REQ-FW-261
    fn the_note_on_an_item_stands_in_the_middle_of_its_strip() {
        let strip = |note| {
            let chosen = Chosen {
                name: "Room",
                note,
                param: 0,
            };
            pixels(&drawn_with(chosen, (Widget::Data, vec![], 0.0)))
        };
        // a name has less room beside a note: compare two notes
        let (a, b) = (strip("I"), strip("IIIIIIII"));
        let changed = (0..a.len()).filter(|i| a[*i] != b[*i]);
        let x: Vec<i32> = changed.map(|i| (i % 160) as i32).collect();
        let (left, right) = (x.iter().min().unwrap(), x.iter().max().unwrap());
        let middle = CELL.x + CELL.w / 2;
        assert!((left + right - 2 * middle).abs() <= 2, "{left}..{right}");
    }

    #[test]
    // TRLC-LINKS: REQ-FW-258
    fn a_name_stays_on_its_plate() {
        let plain = strip("");
        let room = CELL.x + 12..CELL.right() - 12;
        for n in 1..14 {
            let name = "n".repeat(n);
            if Font::S.width(&name) > room.len() as i32 {
                break;
            }
            let drawn = strip(&name);
            let changed = (0..drawn.len()).filter(|i| drawn[*i] != plain[*i]);
            let mut x = changed.map(|i| (i % 160) as i32);
            assert!(x.all(|x| room.contains(&x)), "{name}");
        }
    }

    /// A name too wide for the larger font gets the small one before it is cut.
    #[test]
    // TRLC-LINKS: REQ-FW-258
    fn a_name_that_fits_is_shown_whole() {
        let room = CELL.w - 24;
        for name in (1..14).map(|n| "n".repeat(n)) {
            let choices = vec![(name.clone(), 0.0)];
            let l = drawn_with(Chosen::default(), (Widget::Menu, choices, 0.0));
            let fits = Font::S.width(&name) <= room;
            assert_eq!(l.shows(&name), fits, "{name}");
        }
    }

    /// The figure of a number, as long as the small font has room for it.
    #[test]
    // TRLC-LINKS: REQ-FW-258
    fn a_figure_that_fits_is_shown_whole() {
        for v in [8.0, 88.0, 888.0, 8888.0, 88_888.0, 888_888.0] {
            let text = format!("{v}");
            let l = drawn_with(Chosen::default(), (Widget::Number, vec![], v));
            assert!(Font::S.width(&text) <= CELL.w - 22);
            assert!(l.shows(&text), "{text}");
        }
    }
}
