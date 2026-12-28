// ENGMODEL-OWNER-UNIT: FU-FW-UI
//! The unit's picture of a sound module, from nothing but the module's own description (`UIJS`
//! and `PARM`). The firmware draws its pages with this crate and Sound Studio shows the same
//! pixels: [`render`] fills a whole 800 x 480 frame. no_std + alloc, no hardware, no floating-point
//! library, builds for `wasm32-unknown-unknown`.
#![no_std]
extern crate alloc;

pub mod theme;
pub mod ui;
pub mod widgets;

pub use ohfw_gfx::{icon, Align, Canvas, Color, Font, List, Rect, Shape, HEIGHT, WIDTH};
pub use ui::{ModuleUi, Param, UiError};

use alloc::format;
use alloc::vec::Vec;
use theme::{BG, LINE, RAISED, SURFACE, TEXT, TEXT2, TEXT3};
use widgets::Look;

/// What a module page shows besides the module's description.
#[derive(Clone, Copy, Debug)]
pub struct State<'a> {
    /// Parameter values by index; a missing one shows its default.
    pub values: &'a [f32],
    /// Meter readings by meter number.
    pub meters: &'a [f32],
    /// The library items that data controls (`[resource:ir]`, `[resource:model]`) have chosen; a
    /// control that is not listed shows "Nothing chosen".
    pub items: &'a [Chosen<'a>],
    /// Page number from 0 (clamped).
    pub page: usize,
    /// Name to show; empty: the one in `UIJS`.
    pub name: &'a str,
    /// Class id (contract §3); 0: the one in `UIJS`.
    pub class: u32,
    /// The module is on (false: bypassed).
    pub on: bool,
    /// The control of the page (0..5) that was touched last: its tooltip is shown.
    pub touched: Option<usize>,
    /// What the player should know of the sound in its place: shown while no control is touched.
    pub note: &'a str,
    /// What the module says of its state, such as "experimental" or "unfinished".
    pub marks: &'a str,
}

impl Default for State<'_> {
    // TRLC-LINKS: REQ-FW-258
    fn default() -> Self {
        State {
            values: &[],
            meters: &[],
            items: &[],
            note: "",
            page: 0,
            name: "",
            class: 0,
            on: true,
            touched: None,
            marks: "",
        }
    }
}

/// Draw a module's page as the unit shows it. `uijs` and `parm` are the raw chunks of the module
/// file; `fb` is 800 x 480 pixels, row by row, `0rrrrrgg_gggbbbbb`.
// TRLC-LINKS: REQ-FW-133, REQ-FW-258
// ENGMODEL-LINKS: IF-FW-MODULE-SCREEN, DO-FW-MODULE-UI
pub fn render((uijs, parm): (&[u8], &[u8]), st: &State, fb: &mut [u16]) -> Result<(), UiError> {
    if fb.len() < WIDTH * HEIGHT {
        return Err(UiError::Limit);
    }
    let params = Param::table(parm).ok_or(UiError::Param)?;
    let m = ModuleUi::parse(uijs, &params)?;
    let mut l = List::default();
    l.fill(Rect::SCREEN, BG);
    module_page(&mut l, &m, st);
    l.draw(&mut Canvas::new(&mut fb[..WIDTH * HEIGHT], WIDTH));
    Ok(())
}

impl State<'_> {
    /// Class id: the one given, else the module's own.
    // TRLC-LINKS: REQ-FW-258
    fn class(&self, m: &ModuleUi) -> u32 {
        if self.class == 0 {
            m.class
        } else {
            self.class
        }
    }
    /// The page to show, from 0.
    // TRLC-LINKS: REQ-FW-258
    fn page(&self, m: &ModuleUi) -> usize {
        self.page.min(m.pages.len().saturating_sub(1))
    }
    /// The value a control shows.
    // TRLC-LINKS: REQ-FW-258
    fn value(&self, i: &ui::Item) -> f32 {
        let v = self.values.get(i.p as usize);
        v.copied().unwrap_or(i.param.default)
    }
    /// The library item control `p` has chosen, or nothing.
    // TRLC-LINKS: REQ-FW-258
    fn item(&self, p: u8) -> Chosen<'_> {
        let i = self.items.iter().find(|c| c.param == p);
        i.copied().unwrap_or_default()
    }
}

/// A library item that a control has chosen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Chosen<'a> {
    /// The parameter's index.
    pub param: u8,
    pub name: &'a str,
    /// A few words on it, such as how much of it is used; may be empty.
    pub note: &'a str,
}

/// Colour of a module: its own `look`, else its class's.
// TRLC-LINKS: REQ-FW-258
pub fn accent(m: &ModuleUi, class: u32) -> Color {
    m.color.map_or(theme::class_color(class), Color::hex)
}

/// The six controls of a page in the columns above the knobs, from `y` down.
// TRLC-LINKS: REQ-FW-258
pub fn controls(l: &mut List, (y, big): (i32, bool), (m, st): (&ModuleUi, &State)) {
    let h = if big {
        widgets::BIG_H
    } else {
        widgets::STRIP_H
    };
    let row = Rect::new((4, y), (WIDTH as i32 - 8, h));
    let items = m.pages.get(st.page(m)).map_or(&[][..], |p| &p.items);
    for (c, i) in items.iter().enumerate() {
        let look = Look {
            accent: accent(m, st.class(m)),
            on: st.on,
            touched: st.touched == Some(c),
            big,
            item: st.item(i.p),
        };
        let cell = row.col(c as i32, (ui::KNOBS as i32, 2));
        widgets::control(l, (cell, &look), (i, st.value(i)));
    }
}

/// The module's meters, side by side at the right end of `r`; the place left of them.
// TRLC-LINKS: REQ-FW-258
pub fn meters(l: &mut List, r: Rect, (m, st): (&ModuleUi, &State)) -> i32 {
    const GAP: i32 = 16;
    let n = m.meters.len() as i32;
    let w = (r.w / n.max(1)).min(140) - GAP;
    let left = r.right() - n * (w + GAP);
    let ink = match st.on {
        true => theme::readable(accent(m, st.class(m))),
        false => TEXT3,
    };
    for (k, i) in (0..).zip(&m.meters) {
        let v = st.meters.get(i.p as usize).copied();
        let v = v.filter(|v| v.is_finite());
        let at = Rect::new((left + k * (w + GAP), r.y), (w, widgets::METER_H));
        widgets::meter(l, (at, ink), (i, v.unwrap_or(i.param.default)));
    }
    left
}

/// The page of one module: header, page tabs, six controls, the tooltip line.
// TRLC-LINKS: REQ-FW-258
pub fn module_page(l: &mut List, m: &ModuleUi, st: &State) {
    header(l, m, st);
    tabs(l, m, st);
    if m.pages.is_empty() {
        let r = Rect::new((0, 200), (WIDTH as i32, 40));
        l.text_in(
            r,
            (Font::M, TEXT2, Align::Center),
            "This sound has no controls",
        );
    }
    controls(l, (136, true), (m, st));
    let item = st
        .touched
        .and_then(|t| m.pages.get(st.page(m))?.items.get(t));
    let tip = item.map_or(st.note, |i| i.tip.as_str());
    let r = Rect::new((0, 432), (WIDTH as i32, 48));
    l.fill(r, SURFACE);
    let r = Rect::new((24, r.y), (WIDTH as i32 - 48, r.h));
    l.text_in(r, (Font::M, TEXT2, Align::Left), tip);
}

/// The class sign on its colour.
// TRLC-LINKS: REQ-FW-258
pub fn badge(l: &mut List, r: Rect, (m, class, on): (&ModuleUi, u32, bool)) {
    let c = accent(m, class);
    let (fill, ink) = if on {
        (c, theme::on(c))
    } else {
        (RAISED, TEXT2)
    };
    l.round(r, r.w / 5, fill);
    let (f, s) = if r.w >= 72 {
        (Font::Icon48, 48)
    } else if r.w >= 40 {
        (Font::Icon28, 28)
    } else {
        (Font::Icon20, 20)
    };
    let name = m.icon.as_deref().unwrap_or(theme::class_icon(class));
    l.icon((r.x + (r.w - s) / 2, r.y + (r.h - s) / 2), (f, ink), name);
}

// TRLC-LINKS: REQ-FW-258
fn header(l: &mut List, m: &ModuleUi, st: &State) {
    let class = st.class(m);
    badge(l, Rect::new((20, 14), (52, 52)), (m, class, st.on));
    let name = if st.name.is_empty() { &m.name } else { st.name };
    let left = meters(l, Rect::new((270, 23), (380, 40)), (m, st));
    l.text_in(
        Rect::new((88, 12), (left - 88 - 16, 34)),
        (Font::L, TEXT, Align::Left),
        name,
    );
    let w = l.text(
        (88, 46),
        (Font::S, TEXT2, Align::Left),
        theme::class_name(class),
    );
    if !st.marks.is_empty() {
        l.icon((88 + w + 14, 46), (Font::Icon20, theme::WARN), "lab");
        l.text(
            (88 + w + 40, 46),
            (Font::S, theme::WARN, Align::Left),
            st.marks,
        );
    }
    let r = Rect::new((WIDTH as i32 - 20 - 124, 20), (124, 40));
    if st.on {
        l.round(r, 20, theme::ACCENT);
        l.text_in(r, (Font::M, BG, Align::Center), "On");
    } else {
        l.border(r, (20, 2), TEXT3);
        l.text_in(r, (Font::M, TEXT2, Align::Center), "Bypassed");
    }
}

/// Left and right margin of the header.
const MARGIN: i32 = 20;
/// Space between two page names.
const TAB_GAP: i32 = 32;

/// The names of the pages; the current one is underlined and light.
// TRLC-LINKS: REQ-FW-258
fn tabs(l: &mut List, m: &ModuleUi, st: &State) {
    l.fill(Rect::new((0, 119), (WIDTH as i32, 1)), RAISED);
    if m.pages.len() < 2 {
        let title = m.pages.first().map_or("", |p| p.title.as_str());
        l.text((MARGIN, 88), (Font::M, TEXT2, Align::Left), title);
        return;
    }
    let page = st.page(m);
    let count = format!("{} / {}", page + 1, m.pages.len());
    let right = WIDTH as i32 - MARGIN;
    let end = right - 16 - l.text((right, 91), (Font::S, TEXT3, Align::Right), &count);
    let line = if st.on {
        theme::readable(accent(m, st.class(m)))
    } else {
        LINE
    };
    for (i, x, w) in visible_tabs(m, page, end) {
        let c = if i == page { TEXT } else { TEXT3 };
        l.text((x, 88), (Font::M, c, Align::Left), &tab(m, i));
        if i == page {
            l.round(Rect::new((x, 116), (w, 4)), 2, line);
        }
    }
}

/// The page names that fit left of `end`, from the first one with which `page` still fits: number,
/// position and width.
// TRLC-LINKS: REQ-FW-258
fn visible_tabs(m: &ModuleUi, page: usize, end: i32) -> Vec<(usize, i32, i32)> {
    let all: Vec<i32> = (0..m.pages.len())
        .map(|i| Font::M.width(&tab(m, i)))
        .collect();
    let reach = |first: usize| {
        let gaps = TAB_GAP * (page - first) as i32;
        MARGIN + all[first..=page].iter().sum::<i32>() + gaps
    };
    let first = (0..page).find(|f| reach(*f) <= end).unwrap_or(page);
    let mut x = MARGIN;
    let placed = all.iter().enumerate().skip(first).map(|(i, w)| {
        let at = x;
        x += w + TAB_GAP;
        (i, at, *w)
    });
    placed.take_while(|(_, x, w)| x + w <= end).collect()
}

// TRLC-LINKS: REQ-FW-258
fn tab(m: &ModuleUi, i: usize) -> alloc::string::String {
    let t = &m.pages[i].title;
    if t.is_empty() {
        format!("Page {}", i + 1)
    } else {
        t.clone()
    }
}

/// Module descriptions for previews and tests.
pub mod samples;

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    /// Draw a page of a sample over a frame of marks; whether it covered all of them.
    // TRLC-LINKS: REQ-FW-258
    fn covers(s: &samples::Sample, st: &State) -> bool {
        let mut fb = vec![0xFFFF; WIDTH * HEIGHT];
        render((s.uijs().as_bytes(), &s.parm()), st, &mut fb).unwrap();
        fb.iter().all(|p| p & 0x8000 == 0)
    }

    #[test]
    // TRLC-LINKS: REQ-FW-133, REQ-FW-258
    fn every_page_of_every_sample_is_a_whole_frame() {
        let states = [(0, true), (1, true), (2, false)].map(|(page, on)| State {
            page,
            on,
            touched: Some(1),
            ..State::default()
        });
        for s in samples::ALL {
            assert!(states.iter().all(|st| covers(s, st)), "{}", s.name);
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-292, REQ-FW-291, REQ-FW-258
    fn a_page_shows_the_notes_of_its_sound_and_its_items() {
        let s = &samples::IRCAB;
        let table = Param::table(&s.parm()).unwrap();
        let m = ModuleUi::parse(s.uijs().as_bytes(), &table).unwrap();
        let chosen = [Chosen {
            param: 0,
            name: "Hall",
            note: "40 of 200 ms used",
        }];
        let mut st = State {
            items: &chosen,
            note: "Its input is mono",
            ..State::default()
        };
        let mut l = List::default();
        module_page(&mut l, &m, &st);
        assert!(l.shows("40 of 200 ms") && l.shows("Its input is mono"));
        st.touched = Some(1);
        l.clear();
        module_page(&mut l, &m, &st);
        assert!(!l.shows("Its input is mono") && l.shows("High-pass"));
        l.clear();
        controls(&mut l, (100, false), (&m, &st));
        assert!(l.shows("Hall") && l.shows("40 of 200 ms"));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-258
    fn what_cannot_be_drawn_is_refused() {
        let mut fb = vec![0u16; WIDTH * HEIGHT];
        let st = State::default();
        assert_eq!(render((b"{", &[]), &st, &mut fb), Err(UiError::Syntax));
        assert_eq!(render((b"{", &[]), &st, &mut fb[..9]), Err(UiError::Limit));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-258
    fn the_current_page_name_is_always_visible() {
        let title = |i: usize| format!("A rather long name {i}");
        let page = |i| ui::Page {
            title: title(i),
            items: Vec::new(),
        };
        let m = ModuleUi {
            name: "Many pages".into(),
            class: 1,
            meters: Vec::new(),
            pages: (0..9).map(page).collect(),
            color: None,
            icon: None,
        };
        for p in 0..9 {
            let tabs = visible_tabs(&m, p, 700);
            assert!(tabs.iter().any(|(i, ..)| *i == p), "{p}: {tabs:?}");
            assert!(tabs.iter().all(|(_, x, w)| x + w <= 700));
        }
    }
}
