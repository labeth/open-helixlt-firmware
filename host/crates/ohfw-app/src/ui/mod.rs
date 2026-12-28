// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The pages of the unit as drawing lists. The controls of a sound are drawn by `ohfw-screen`
//! from the module's own description; everything else looks the same way.
mod home;
mod list;
mod tools;

use crate::app::volume::Quiet;
use crate::app::{panel, App, Page, MONO_NOTE};
use alloc::format;
use ohfw_screen::theme::{self, ACCENT, BG, RAISED, SURFACE, TEXT, TEXT2, TEXT3, WARN};
use ohfw_screen::{module_page, Align, Chosen, Color, Font, List, ModuleUi, Rect, State};

const W: i32 = ohfw_screen::WIDTH as i32;
const MARGIN: i32 = 20;
/// Height of the title bar.
const BAR: i32 = 56;
/// Top of the footswitch rows.
const FEET: i32 = 424;

/// Text styles that several pages use.
const NAME: (Font, Color, Align) = (Font::M, TEXT, Align::Left);
const NOTE: (Font, Color, Align) = (Font::S, TEXT2, Align::Left);

/// Draw the page the application is on.
// TRLC-LINKS: REQ-FW-259
// ENGMODEL-LINKS: IF-FW-MODULE-SCREEN
pub fn draw(l: &mut List, app: &App) {
    l.clear();
    l.fill(Rect::SCREEN, BG);
    let page = app.nav.page;
    match PAGES.iter().find(|p| p.0 == page) {
        Some((_, page)) => page(l, app),
        None if panel::controls(page).is_empty() => list::draw(l, app),
        None => controls(l, app, page),
    }
    message(l, app);
}

/// Draws a page.
type Draw = fn(&mut List, &App);

/// The pages with a picture of their own.
const PAGES: [(Page, Draw); 6] = [
    (Page::Home, home::draw),
    (Page::Edit, home::edit),
    (Page::Tuner, tools::tuner),
    (Page::Sequencer, tools::sequencer),
    (Page::Looper, tools::looper),
    (Page::Drive, tools::drive),
];

/// A page of the unit's own controls.
// TRLC-LINKS: REQ-FW-259
fn controls(l: &mut List, app: &App, p: Page) {
    let (ui, values) = panel::ui(app, p);
    title(l, app, p.info().title);
    let st = state(app, &values);
    ohfw_screen::controls(l, (BAR + 16, true), (&ui, &st));
    if p == Page::Mixer {
        mutes(l, app);
    }
    let line = Rect::new((0, FEET - 48), (W, 48));
    tip(l, line, (&ui, &st));
    feet(l, app);
}

/// A panel's state for the renderer.
// TRLC-LINKS: REQ-FW-259
fn state<'a>(app: &App, values: &'a [f32]) -> State<'a> {
    State {
        values,
        touched: app.nav.touched,
        ..State::default()
    }
}

/// The tooltip of the control that was touched.
// TRLC-LINKS: REQ-FW-259
fn tip(l: &mut List, r: Rect, (ui, st): (&ModuleUi, &State)) {
    let items = ui.pages.first().map_or(&[][..], |p| &p.items);
    let item = st.touched.and_then(|t| items.get(t));
    let s = item.map_or("", |i| i.tip.as_str());
    let r = Rect::new((MARGIN, r.y), (W - 2 * MARGIN, r.h));
    l.text_in(r, (Font::S, TEXT2, Align::Center), s);
}

/// "Muted" over the level of a part that is.
// TRLC-LINKS: REQ-FW-004, REQ-FW-259
fn mutes(l: &mut List, app: &App) {
    let row = Rect::new((4, 316), (W - 8, 36));
    for (i, _) in app.preset.mixer.iter().enumerate().filter(|(_, s)| s.mute) {
        let r = row.col(i as i32, (6, 2)).inset(4);
        l.round(r, 8, WARN);
        l.icon((r.x + 14, r.y + 4), (Font::Icon20, BG), "mute");
        let r = Rect::new((r.x + 38, r.y), (r.w - 38, r.h));
        l.text_in(r, (Font::S, BG, Align::Left), "Muted");
    }
}

/// The bar at the top of a page with a title.
// TRLC-LINKS: REQ-FW-259
fn title(l: &mut List, app: &App, s: &str) {
    let r = Rect::new((MARGIN, 0), (460, BAR));
    l.text_in(r, (Font::L, TEXT, Align::Left), s);
    status(l, app);
    l.fill(Rect::new((0, BAR - 1), (W, 1)), RAISED);
}

/// The right end of the title bar: tempo, and what the unit is busy with.
// TRLC-LINKS: REQ-FW-259, REQ-FW-269, REQ-FW-265, REQ-FW-335, REQ-FW-373
fn status(l: &mut List, app: &App) {
    let right = W - MARGIN;
    let bpm = format!("{:.1}", app.tempo());
    let unit = l.text((right, 20), (Font::S, TEXT3, Align::Right), "BPM");
    let w = l.text((right - unit - 6, 10), (Font::L, TEXT, Align::Right), &bpm);
    let x = right - unit - w - 30;
    let x = x - limit(l, app, x);
    let busy = if !app.is_stored() {
        ("Nothing is stored", WARN)
    } else if app.library.safe_start {
        ("Sounds off", WARN)
    } else if app.shows_loading() {
        ("Loading", ACCENT)
    } else if app.library.is_scanning() {
        ("Reading library", TEXT3)
    } else {
        return quiet(l, app, x);
    };
    l.text((x, 16), (Font::M, busy.1, Align::Right), busy.0);
}

/// Why the unit is so quiet, with its right end at `x`.
// TRLC-LINKS: REQ-FW-395
fn quiet(l: &mut List, app: &App, x: i32) {
    let text = match app.is_quiet() {
        None => return,
        Some(Quiet::Volume(db)) => format!("Volume \u{2212}{} dB", db.unsigned_abs()),
        Some(Quiet::HeldLow) => "Output held low".into(),
    };
    l.text((x, 16), (Font::M, TEXT2, Align::Right), &text);
}

/// The mark of an output that is limited, with its right end at `x`; the width it takes.
// TRLC-LINKS: REQ-FW-335
fn limit(l: &mut List, app: &App, x: i32) -> i32 {
    const MARK: i32 = 60;
    if !app.is_limited() {
        return 0;
    }
    let r = Rect::new((x - MARK, 16), (MARK, 24));
    l.border(r, (6, 1), WARN);
    l.text_in(r, (Font::S, WARN, Align::Center), "LIMIT");
    MARK + 16
}

/// The twelve footswitches in their two rows, each with its light.
// TRLC-LINKS: REQ-FW-259, REQ-FW-064
fn feet(l: &mut List, app: &App) {
    l.fill(Rect::new((0, FEET), (W, 480 - FEET)), SURFACE);
    for (n, f) in app.feet().iter().enumerate() {
        let row = Rect::new((6, FEET + 1 + 27 * (n as i32 / 6)), (W - 12, 26));
        let r = row.col(n as i32 % 6, (6, 6));
        if f.label.is_empty() {
            continue;
        }
        let on = f.led.color != 0;
        let mark = Rect::new((r.x + 4, r.y + 7), (6, 13));
        let light = if on {
            theme::readable(Color::hex(f.led.color))
        } else {
            RAISED
        };
        l.round(mark, 3, light);
        let c = if on { TEXT } else { TEXT2 };
        let r = Rect::new((r.x + 16, r.y), (r.w - 18, r.h));
        l.text_in(r, (Font::S, c, Align::Left), &f.label);
    }
}

/// What the message on top of everything says. That nothing can be heard is told for as long as it
/// is so; the page with the preset has a place of its own for a DSP that does not answer.
// TRLC-LINKS: REQ-FW-259, REQ-FW-331, REQ-FW-339
fn notice(app: &App) -> Option<&str> {
    let is_down = app.ceased().is_some();
    if is_down && app.nav.page == Page::Home {
        return None;
    }
    let lasting = if is_down {
        Some("No sound: choose a preset, or switch the unit off and on")
    } else {
        let is_silenced = app.is_silenced();
        is_silenced.then_some("The outputs are silent, a sound was too loud: choose a preset")
    };
    let message = app.message.as_ref().map(|(s, _)| s.as_str());
    message.or(lasting)
}

/// The message on top of everything; one that is too long goes on in a second line behind its
/// colon.
// TRLC-LINKS: REQ-FW-259
fn message(l: &mut List, app: &App) {
    const ROOM: i32 = W - 56;
    let Some(s) = notice(app) else {
        return;
    };
    let long = Font::M.width(s) > ROOM;
    let (one, two) = match s.split_once(": ") {
        Some((_, two)) if long => (&s[..s.len() - two.len() - 1], Some(two)),
        _ => (s, None),
    };
    let lines = || [one].into_iter().chain(two);
    let widest = lines().map(|s| Font::M.width(s)).max().unwrap_or(0);
    let (w, h) = ((widest + 64).min(ROOM + 16), 52 + 30 * two.is_some() as i32);
    let r = Rect::new(((W - w) / 2, 408 - h), (w, h));
    l.round(r.inset(-4), 18, BG);
    l.round(r, 14, TEXT);
    for (y, s) in (r.y + 8..).step_by(30).zip(lines()) {
        let line = Rect::new((r.x + 8, y), (w - 16, 36));
        l.text_in(line, (Font::M, BG, Align::Center), s);
    }
}

/// The full page of a sound's controls.
// TRLC-LINKS: REQ-FW-258
fn sound(l: &mut List, (ui, st): (&ModuleUi, &State)) {
    module_page(l, ui, st);
}

/// The colour of a class that can be read on the background.
// TRLC-LINKS: REQ-FW-259
fn class_ink(class: u32) -> Color {
    theme::readable(theme::class_color(class))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bench::Unit;
    use crate::preset::{DRUMS, GUITAR, KEYS};
    use ohfw_screen::samples;

    /// Every page, also with a preset full of sounds, stays within what a list may hold and
    /// draws something.
    #[test]
    // TRLC-LINKS: REQ-FW-259
    fn every_page_is_drawn() {
        let mut u = Unit::new();
        for s in [&samples::GATE, &samples::DRIVE, &samples::REVERB] {
            u.add(GUITAR, s);
        }
        u.add(KEYS, &samples::PIANO);
        u.add(DRUMS, &samples::DRUMS);
        let mut l = List::default();
        for page in Page::ALL {
            u.app.open(page);
            draw(&mut l, &u.app);
            assert!(l.len() > 5 && l.len() < 1000, "{page:?}: {}", l.len());
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-256, REQ-FW-259
    fn a_missing_sound_is_named() {
        let mut u = Unit::new();
        u.add(GUITAR, &samples::DRIVE);
        let b = u.app.preset.block_mut((GUITAR, 0)).unwrap();
        b.module.id = [9; 16];
        u.app.reload();
        u.wait(10);
        let mut l = List::default();
        for p in [Page::Home, Page::Edit] {
            u.app.open(p);
            draw(&mut l, &u.app);
            assert!(l.shows("Not in the library"), "{p:?}");
        }
    }
}
