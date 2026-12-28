// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! List pages.
use super::*;
use crate::app::Row;

/// Height of a line.
const LINE: i32 = 60;
/// Height of the picker's row of classes.
const CLASSES: i32 = 52;
/// What an empty list says.
const EMPTY: [(Page, &str); 5] = [
    (Page::Makers, "No maker is trusted"),
    (Page::Picker, "No sound in the library fits here"),
    (Page::Library, "The library is empty. Add sounds over USB."),
    (Page::Items, "Nothing of this kind in the library"),
    (Page::SoundPresets, "This sound has no ready-made settings"),
];

// TRLC-LINKS: REQ-FW-259
pub fn draw(l: &mut List, app: &App) {
    let page = app.nav.page;
    match page {
        Page::Actions => title(l, app, &app.block_title(app.nav.sel)),
        _ => title(l, app, page.info().title),
    }
    let mut top = BAR + 6;
    if page == Page::Picker {
        classes(l, app, top);
        top += CLASSES;
    }
    let rows = app.rows();
    if rows.is_empty() {
        let s = EMPTY.iter().find(|e| e.0 == page).map_or("", |e| e.1);
        let r = Rect::new((0, 200), (W, 60));
        l.text_in(r, (Font::M, TEXT2, Align::Center), s);
        return feet(l, app);
    }
    let fits = ((FEET - top) / LINE) as usize;
    let sel = app.nav.list.min(rows.len() - 1);
    // the selected line stays in the middle where the list allows it
    let first = sel.saturating_sub(fits / 2);
    let first = first.min(rows.len().saturating_sub(fits));
    for (i, row) in rows.iter().enumerate().skip(first).take(fits) {
        let y = top + LINE * (i - first) as i32;
        let r = Rect::new((MARGIN - 8, y), (W - 2 * MARGIN + 4, LINE - 4));
        line(l, r, (row, i == sel));
    }
    let track = Rect::new((W - 10, top), (4, LINE * fits as i32 - 4));
    scroll(l, track, (first, fits, rows.len()));
    feet(l, app);
}

/// One line: sign, title over detail, value.
// TRLC-LINKS: REQ-FW-259
fn line(l: &mut List, r: Rect, (row, selected): (&Row, bool)) {
    if selected {
        l.round(r, 10, RAISED);
        l.round(Rect::new((r.x, r.y + 12), (5, r.h - 24)), 2, ACCENT);
    }
    let x = r.x + 16 + badge(l, (r.x + 16, r.y + 8), row);
    let mut right = r.right() - 16;
    if row.marked {
        let c = if selected { TEXT } else { ACCENT };
        l.icon((right - 20, r.y + 18), (Font::Icon20, c), "check");
        right -= 34;
    }
    if !row.value.is_empty() {
        let at = Rect::new((right - 300, r.y), (300, r.h));
        right -= l.text_in(at, (Font::M, TEXT, Align::Right), &row.value) + 16;
    }
    let one = row.detail.is_empty();
    let h = if one { r.h } else { 33 };
    l.text_in(Rect::new((x, r.y), (right - x, h)), NAME, &row.title);
    let under = Rect::new((x, r.y + 28), (right - x, 24));
    l.text_in(under, NOTE, &row.detail);
}

/// The sign of a line on its colour; returns the room it takes.
// TRLC-LINKS: REQ-FW-259
fn badge(l: &mut List, (x, y): (i32, i32), row: &Row) -> i32 {
    let (c, icon) = match row.class {
        0 => (theme::LINE, row.icon),
        c => (theme::class_color(c), theme::class_icon(c)),
    };
    if icon.is_empty() {
        return 0;
    }
    l.round(Rect::new((x, y), (40, 40)), 8, c);
    l.icon((x + 6, y + 6), (Font::Icon28, theme::on(c)), icon);
    54
}

/// Where the shown lines are in the list.
// TRLC-LINKS: REQ-FW-259
fn scroll(l: &mut List, r: Rect, (first, shown, all): (usize, usize, usize)) {
    if all > shown {
        l.round(r, 2, SURFACE);
        let h = (r.h * shown as i32 / all as i32).max(24);
        let y = r.y + (r.h - h) * first as i32 / (all - shown) as i32;
        l.round(Rect::new((r.x, y), (r.w, h)), 2, TEXT3);
    }
}

/// The classes the picker can show; the chosen one with its name.
// TRLC-LINKS: REQ-FW-259, REQ-FW-062
fn classes(l: &mut List, app: &App, y: i32) {
    let mut x = MARGIN - 8;
    for c in app.classes() {
        x += chip(l, (x, y), (c, c == app.nav.class)) + 6;
    }
}

/// One class at a place: its sign, with the name when it is chosen. Returns its width.
// TRLC-LINKS: REQ-FW-259
fn chip(l: &mut List, (x, y): (i32, i32), (class, chosen): (u32, bool)) -> i32 {
    let (fill, ink, quiet) = if chosen {
        (TEXT, BG, BG)
    } else {
        (SURFACE, class_ink(class), TEXT2)
    };
    let (sign, name) = match class {
        0 => (14, "All"),
        c if chosen => (40, theme::class_name(c)),
        _ => (40, ""),
    };
    let w = sign + Font::M.width(name) + if name.is_empty() { 0 } else { 14 };
    l.round(Rect::new((x, y), (w, 40)), 8, fill);
    if class > 0 {
        let sign = theme::class_icon(class);
        l.icon((x + 10, y + 10), (Font::Icon20, ink), sign);
    }
    let r = Rect::new((x + sign, y), (w - sign, 40));
    l.text_in(r, (Font::M, quiet, Align::Left), name);
    w
}
