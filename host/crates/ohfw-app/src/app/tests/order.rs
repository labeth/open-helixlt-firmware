// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Rules that every page keeps in every state, whatever stands on it: all is on the screen, no
//! text runs into another, a text has air in its plate, a sign is in the middle of it, no plate
//! lies across the edge of another, and no disc covers its ring.
use super::*;
use crate::scenes;
use alloc::format;
use ohfw_screen::{Font, List, Rect, Shape};

const SCREEN: Rect = Rect {
    x: 0,
    y: 0,
    w: 800,
    h: 480,
};

/// Pixels between a text and the ends of its plate.
const AIR: i32 = 4;

/// The plates and texts that can be seen, in drawing order.
#[derive(Default)]
struct Seen {
    plates: Vec<Rect>,
    /// Place, text, whether it is a sign, and the plate below it.
    texts: Vec<(Rect, String, bool, Rect)>,
    /// Plates that lie across the edge of the one below them.
    across: Vec<(Rect, Rect)>,
    discs: Vec<Rect>,
    rings: Vec<Rect>,
}

// TRLC-LINKS: REQ-FW-259
fn is_in(r: Rect, outer: Rect) -> bool {
    r.intersect(outer) == r
}

impl Seen {
    // TRLC-LINKS: REQ-FW-259
    fn of(app: &App) -> Self {
        let mut l = List::default();
        crate::ui::draw(&mut l, app);
        let mut seen = Seen::default();
        for (r, _, shape) in l.shapes() {
            assert!(is_in(r, SCREEN), "{r:?} {shape:?} is off the screen");
            match shape {
                Shape::Plate => seen.plate(r),
                // (the mark of the tuner is larger than its track)
                Shape::Disc if app.nav.page != Page::Tuner => seen.disc(r),
                Shape::Ring(..) => seen.rings.push(r),
                Shape::Text(f, s) => seen.text(r, (f, s)),
                _ => {}
            }
        }
        seen
    }

    /// A plate hides the texts below it.
    // TRLC-LINKS: REQ-FW-259
    fn plate(&mut self, r: Rect) {
        self.texts.retain(|t| t.0.intersect(r).is_empty());
        self.lies(r);
        self.plates.push(r);
    }

    // TRLC-LINKS: REQ-FW-259
    fn disc(&mut self, r: Rect) {
        self.lies(r);
        self.discs.push(r);
    }

    // TRLC-LINKS: REQ-FW-259
    fn lies(&mut self, r: Rect) {
        let below = self.below(r);
        if !is_in(r, below) {
            self.across.push((r, below));
        }
    }

    /// The plate under the middle of `r`.
    // TRLC-LINKS: REQ-FW-259
    fn below(&self, r: Rect) -> Rect {
        let mid = Rect::new((r.x + r.w / 2, r.y + r.h / 2), (1, 1));
        // a line or a bar is no ground: others may lie across it
        let mut grounds = self.plates.iter().rev().filter(|p| p.w.min(p.h) > 20);
        *grounds.find(|p| is_in(mid, **p)).unwrap_or(&SCREEN)
    }

    // TRLC-LINKS: REQ-FW-259
    fn text(&mut self, r: Rect, (f, s): (Font, &str)) {
        let is_sign = matches!(f, Font::Icon20 | Font::Icon28 | Font::Icon48);
        let below = self.below(r);
        self.texts.push((r, s.into(), is_sign, below));
    }
}

/// Whether a sign is halfway up its plate, and in the middle of a square one.
// TRLC-LINKS: REQ-FW-259
fn is_centred(r: Rect, plate: Rect) -> bool {
    let across = (r.x - plate.x) - (plate.right() - r.right());
    let down = (r.y - plate.y) - (plate.bottom() - r.bottom());
    down.abs() <= 2 && (plate.w != plate.h || across.abs() <= 1)
}

/// Whether nothing stands beside `r`: it is then the head of a page, in the middle.
// TRLC-LINKS: REQ-FW-259
fn is_alone(seen: &Seen, r: Rect) -> bool {
    let row = Rect::new((0, r.y), (SCREEN.w, r.h));
    let middle = r.x + r.right() == SCREEN.w;
    let mut all = seen
        .texts
        .iter()
        .map(|t| t.0)
        .chain(seen.plates.iter().copied());
    !middle && !all.any(|t| t != r && t != SCREEN && !t.intersect(row).is_empty())
}

/// Whether text `r` has air at both ends of its plate.
// TRLC-LINKS: REQ-FW-259
fn has_air(r: Rect, plate: Rect) -> bool {
    r.x - plate.x >= AIR && plate.right() - r.right() >= AIR
}

/// Where the letters are in the height of a line.
// TRLC-LINKS: REQ-FW-259
fn letters(r: Rect) -> Rect {
    Rect::new((r.x, r.y + r.h / 5), (r.w, r.h - 2 * (r.h / 5)))
}

/// Whether a disc covers the ring around the same middle.
// TRLC-LINKS: REQ-FW-259
fn covers(disc: Rect, ring: Rect) -> bool {
    let middle = |r: Rect| (2 * r.x + r.w, 2 * r.y + r.h);
    let ((x, y), (a, b)) = (middle(disc), middle(ring));
    (x - a).abs().max((y - b).abs()) <= 2 && !(disc != ring && is_in(disc, ring))
}

// TRLC-LINKS: REQ-FW-259
fn covered(seen: &Seen) -> impl Iterator<Item = String> + '_ {
    let ring_of = |disc: Rect| seen.rings.iter().find(move |ring| covers(disc, **ring));
    let pairs = seen
        .discs
        .iter()
        .filter_map(move |d| Some((d, ring_of(*d)?)));
    pairs.map(|(disc, ring)| format!("{disc:?} covers the ring {ring:?}"))
}

/// What breaks a rule.
// TRLC-LINKS: REQ-FW-259
fn faults(seen: &Seen) -> Vec<String> {
    let across = seen.across.iter();
    let across = across.map(|(r, below)| format!("{r:?} lies across {below:?}"));
    let mut out: Vec<String> = across.collect();
    out.extend(covered(seen));
    for (i, (r, s, is_sign, below)) in seen.texts.iter().enumerate() {
        let is_placed = match is_sign {
            // (a high plate holds more than the sign)
            true => is_centred(*r, *below) || (below.h > 60 && !is_alone(seen, *r)),
            false => has_air(*r, *below),
        };
        if !(is_placed && is_in(*r, *below)) {
            out.push(format!("{s} {r:?} is not well in {below:?}"));
        }
        let mut others = seen.texts[..i].iter();
        let hit = others.find(|t| !letters(t.0).intersect(letters(*r)).is_empty());
        out.extend(hit.map(|t| format!("{s} {r:?} runs into {} {:?}", t.1, t.0)));
    }
    out
}

#[test]
// TRLC-LINKS: REQ-FW-259, REQ-FW-258
fn nothing_on_a_page_is_in_the_way_of_something_else() {
    let mut out = Vec::new();
    scenes::all(&mut |u, name| {
        let of_page = faults(&Seen::of(&u.app));
        out.extend(of_page.into_iter().map(|f| format!("{name}: {f}")));
    });
    assert!(out.is_empty(), "{}", out.join("\n"));
}
