// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The table `words.txt`: what stands on each page in each state, read from the shapes that are
//! drawn. `=` and a name begin a page; each line is one line of the screen from left to right.
//!
//! Before a text stands what its colour says: nothing for the main colour, `.` secondary, `~`
//! dim, `+` the accent, `!` a warning, `!!` danger, `#` any other. `[ ]` around it is a raised or
//! light plate (what is selected or pressed), `{ }` a coloured one, `<name>` a sign, `*` a light
//! that is on, `>` the ring around the selected place, `(a-b)` a
//! knob's ring that is filled from a to b per cent, `•` a coloured dot.
use super::*;
use crate::scenes;
use alloc::collections::BTreeSet;
use alloc::{format, vec};
use ohfw_screen::theme::{ACCENT, BG, DANGER, LINE, RAISED, SURFACE, TEXT, TEXT2, TEXT3, WARN};
use ohfw_screen::{Color, Font, List, Rect, Shape};

const TABLE: &str = include_str!("words.txt");

/// Size of the ring around the selected place.
const CHOSEN: (i32, i32) = (58, 58);
/// Size of a footswitch's light.
const LIGHT: (i32, i32) = (6, 13);
/// Texts whose middles are not further apart than this stand in one line.
const LINE_H: i32 = 9;

/// The plates drawn so far, in order.
type Plates = Vec<(Rect, Color)>;

// TRLC-LINKS: REQ-FW-259
fn middle(r: Rect) -> (i32, i32) {
    (r.x + r.w / 2, r.y + r.h / 2)
}

/// The colour under a point.
// TRLC-LINKS: REQ-FW-259
fn ground(plates: &Plates, (x, y): (i32, i32)) -> Color {
    let holds = |r: &Rect| (r.x..r.right()).contains(&x) && (r.y..r.bottom()).contains(&y);
    let top = plates.iter().rev().find(|(r, _)| holds(r));
    top.map_or(BG, |p| p.1)
}

/// What the colour of a text says.
// TRLC-LINKS: REQ-FW-259
fn ink(c: Color) -> &'static str {
    let marks = [
        (TEXT, ""),
        (BG, ""),
        (TEXT2, "."),
        (TEXT3, "~"),
        (ACCENT, "+"),
        (WARN, "!"),
        (DANGER, "!!"),
    ];
    let m = marks.iter().find(|m| m.0 == c);
    m.map_or("#", |m| m.1)
}

/// A text or the name of a sign.
// TRLC-LINKS: REQ-FW-259
fn word(f: Font, s: &str) -> String {
    if !matches!(f, Font::Icon20 | Font::Icon28 | Font::Icon48) {
        return s.into();
    }
    let name = ohfw_screen::icon::NAMES.iter().find(|n| {
        let sign = ohfw_screen::icon(n);
        sign == s.chars().next()
    });
    format!("<{}>", name.unwrap())
}

/// A text with its marks, on the plates below it.
// TRLC-LINKS: REQ-FW-259
fn marked((r, c): (Rect, Color), text: String, plates: &Plates) -> String {
    let s = format!("{}{text}", ink(c));
    let s = match ground(plates, middle(r)) {
        BG | SURFACE => s,
        RAISED | LINE | TEXT => format!("[{s}]"),
        _ => format!("{{{s}}}"),
    };
    // a footswitch's light stands to the left of its name
    let light = |p: Rect| (p.x, p.w, p.h) == (r.x - 12, LIGHT.0, LIGHT.1);
    let row = |p: Rect| middle(p).1 / 4 == middle(r).1 / 4;
    let is_light = |(p, c): &&(Rect, Color)| light(*p) && row(*p) && *c != RAISED;
    let is_ring =
        |(p, c): &&(Rect, Color)| (p.w, p.h) == CHOSEN && *c == TEXT && middle(*p) == middle(r);
    if plates.iter().any(|p| is_light(&p)) {
        format!("*{s}")
    } else if plates.iter().any(|p| is_ring(&p)) {
        format!(">{s}")
    } else {
        s
    }
}

/// How far a ring is filled; the ground of a knob and full circles say nothing.
// TRLC-LINKS: REQ-FW-258
fn ring(c: Color, (start, sweep): (i32, i32)) -> Option<String> {
    let percent = |a: i32| (a * 100 + 1536) / 3072;
    let from = (start + 1536).rem_euclid(4096);
    let shown = c != RAISED && sweep < 4096;
    shown.then(|| format!("({}-{})", percent(from), percent(from + sweep)))
}

/// A dot whose colour says something: a choice, a change, a string in tune.
// TRLC-LINKS: REQ-FW-259
fn dot(c: Color) -> Option<String> {
    let plain = [BG, SURFACE, RAISED, LINE, TEXT, TEXT2, TEXT3];
    (!plain.contains(&c)).then(|| "•".into())
}

/// What a page says, line by line.
// TRLC-LINKS: REQ-FW-259
pub fn words(app: &App) -> Vec<String> {
    let mut l = List::default();
    crate::ui::draw(&mut l, app);
    let mut plates = Plates::new();
    let mut all: Vec<((i32, i32), String)> = Vec::new();
    for (r, c, shape) in l.shapes() {
        let s = match shape {
            Shape::Plate => {
                plates.push((r, c));
                None
            }
            Shape::Text(f, s) => Some(marked((r, c), word(f, s), &plates)),
            Shape::Ring(start, sweep) => ring(c, (start, sweep)),
            Shape::Disc => dot(c),
            _ => None,
        };
        all.extend(s.map(|s| (middle(r), s)));
    }
    all.sort_by_key(|((x, y), _)| (*y, *x));
    lines(all)
}

/// Texts from top to bottom, put together to lines.
// TRLC-LINKS: REQ-FW-259
fn lines(all: Vec<((i32, i32), String)>) -> Vec<String> {
    let mut rows: Vec<(i32, Vec<(i32, String)>)> = Vec::new();
    for ((x, y), s) in all {
        match rows.last_mut() {
            Some((top, row)) if y - *top <= LINE_H => row.push((x, s)),
            _ => rows.push((y, vec![(x, s)])),
        }
    }
    let line = |(_, mut row): (i32, Vec<(i32, String)>)| {
        row.sort_by_key(|(x, _)| *x);
        let row: Vec<String> = row.into_iter().map(|(_, s)| s).collect();
        row.join(" | ")
    };
    rows.into_iter().map(line).collect()
}

#[test]
// TRLC-LINKS: REQ-FW-258, REQ-FW-259, REQ-FW-064
fn every_text_and_sign_of_every_page_is_the_promised_one() {
    let (mut now, mut pages) = (String::new(), BTreeSet::new());
    scenes::all(&mut |u, name| {
        now += &format!("= {name}\n{}\n", words(&u.app).join("\n"));
        pages.insert(format!("{:?}", u.app.nav.page));
    });
    let wrong = now.lines().zip(TABLE.lines()).find(|(a, b)| a != b);
    assert!(now == TABLE, "first difference: {wrong:?}\n{now}");
    let away = Page::ALL
        .iter()
        .find(|p| !pages.contains(&format!("{p:?}")));
    assert_eq!(away, None, "a page that is not in the table");
}
