// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The preset's sounds in three rows, and the controls of the selected one.
use super::*;
use crate::library::{Open, Use};
use crate::module::Item;
use crate::preset::{At, MAX_BLOCKS, PARTS, PART_NAMES};
use alloc::string::String;
use alloc::vec::Vec;

/// Rows of the parts: top, height and distance.
const ROWS: i32 = BAR + 8;
const ROW: i32 = 60;
const STEP: i32 = 64;
/// Left end of the tiles, and their size and distance.
const TILES: i32 = 100;
const TILE: i32 = 48;
const TILE_STEP: i32 = 57;
/// Top of the selected sound's panel.
const PANEL: i32 = ROWS + 3 * STEP + 2;

// TRLC-LINKS: REQ-FW-259, REQ-FW-339
pub fn draw(l: &mut List, app: &App) {
    preset_bar(l, app);
    for p in 0..PARTS {
        part(l, app, p as u8);
    }
    match app.ceased() {
        Some(dsp) => no_sound(l, (dsp, app.is_unfit())),
        None => panel(l, app),
    }
    feet(l, app);
}

/// Number and name of the preset, the snapshot, tempo.
// TRLC-LINKS: REQ-FW-259, REQ-FW-090
fn preset_bar(l: &mut List, app: &App) {
    let no = format!("{:03}", app.preset_index + 1);
    let w = l.text((MARGIN, 10), (Font::L, ACCENT, Align::Left), &no);
    let r = Rect::new((MARGIN + w + 14, 0), (330, BAR));
    let n = l.text_in(r, (Font::L, TEXT, Align::Left), &app.preset.name);
    let x = r.x + n + 14;
    if app.dirty {
        l.disc((x, 28), 9, WARN);
    }
    let snap = app.preset.snapshot;
    if snap > 0 {
        let r = Rect::new((x + 14, 16), (34, 24));
        l.border(r, (6, 1), TEXT3);
        l.text_in(
            r,
            (Font::S, TEXT2, Align::Center),
            &format!("S{}", snap + 1),
        );
    }
    status(l, app);
}

/// One part: its name and its sounds from left to right.
// TRLC-LINKS: REQ-FW-259
fn part(l: &mut List, app: &App, p: u8) {
    let y = ROWS + STEP * p as i32;
    if app.nav.sel.0 == p {
        l.round(Rect::new((8, y), (W - 16, ROW)), 12, SURFACE);
    }
    part_name(l, app, (p, y));
    let n = app.preset.parts[p as usize].len();
    if n > 1 {
        // the way of the signal
        let line = Rect::new(
            (TILES + TILE / 2, y + ROW / 2 - 1),
            (TILE_STEP * (n as i32 - 1), 2),
        );
        l.fill(line, theme::LINE);
    }
    for i in 0..n {
        tile(l, app, (p, i as u8));
    }
    if n < MAX_BLOCKS[p as usize] {
        free(l, app, (p, n as u8));
    }
}

// TRLC-LINKS: REQ-FW-259, REQ-FW-004
fn part_name(l: &mut List, app: &App, (p, y): (u8, i32)) {
    let mute = app.preset.mixer[p as usize].mute;
    let c = if app.nav.sel.0 == p { TEXT } else { TEXT2 };
    let h = if mute { 38 } else { ROW };
    let r = Rect::new((MARGIN, y), (TILES - MARGIN, h));
    l.text_in(r, (Font::M, c, Align::Left), PART_NAMES[p as usize]);
    if mute {
        l.text((MARGIN, y + 34), (Font::S, WARN, Align::Left), "Muted");
    }
}

// TRLC-LINKS: REQ-FW-259
fn tile_rect((p, i): At) -> Rect {
    let y = ROWS + STEP * p as i32 + (ROW - TILE) / 2;
    Rect::new((TILES + TILE_STEP * i as i32, y), (TILE, TILE))
}

/// The ring around the selected place.
// TRLC-LINKS: REQ-FW-259
fn ring(l: &mut List, app: &App, at: At) {
    if app.nav.sel == at {
        l.round(tile_rect(at).inset(-5), 14, TEXT);
        l.round(tile_rect(at).inset(-2), 11, SURFACE);
    }
}

/// A sound: its sign on its colour; without colour when it is bypassed.
// TRLC-LINKS: REQ-FW-259, REQ-FW-256, REQ-FW-257
fn tile(l: &mut List, app: &App, at: At) {
    ring(l, app, at);
    let r = tile_rect(at);
    if app.readings.faults.contains(&at) {
        return trouble(l, r, "warning");
    }
    let (open, is_off) = (app.open_at(at), is_off(app, at));
    let class = class_at(app, at).filter(|_| is_off || open.is_some());
    let Some(class) = class else {
        return trouble(l, r, "missing");
    };
    let sign = match foot_mark(app, at) {
        Some(mark) => footed(l, r, mark),
        None => r,
    };
    let on = app.preset.is_on(at) && !is_off;
    let closed = ModuleUi::default();
    let ui = open.map_or(&closed, |o| &o.ui);
    ohfw_screen::badge(l, sign, (ui, class, on));
}

/// The tile of a sound that needs the player.
// TRLC-LINKS: REQ-FW-256, REQ-FW-257
fn trouble(l: &mut List, r: Rect, sign: &str) {
    l.round(r, 10, BG);
    l.border(r, (10, 2), WARN);
    l.icon((r.x + 10, r.y + 10), (Font::Icon28, WARN), sign);
}

/// The class of a sound that is in the library, whether it may play or not.
// TRLC-LINKS: REQ-FW-256
fn class_at(app: &App, at: At) -> Option<u32> {
    let item = app.library.get(&app.preset.block(at)?.module.id)?;
    Some(item.module()?.class as u32)
}

/// Whether the unit leaves a sound out that it has.
// TRLC-LINKS: REQ-FW-256, REQ-FW-338
fn is_off(app: &App, at: At) -> bool {
    !matches!(app.use_at(at), Use::Ready | Use::Missing)
}

/// What stands at the foot of a sound's tile: it makes the output so loud that it is limited, or
/// the unit leaves it out, or it gets a stereo signal as mono.
// TRLC-LINKS: REQ-FW-291, REQ-FW-335, REQ-FW-338
fn foot_mark(app: &App, at: At) -> Option<(Color, &'static str)> {
    if app.limits() == Some(at) {
        return Some((WARN, "LIMIT"));
    }
    if is_off(app, at) {
        return Some((WARN, "off"));
    }
    app.is_mixed(at).then_some((TEXT, "mono"))
}

/// A tile with a mark at its foot; what is left for the sign.
// TRLC-LINKS: REQ-FW-291, REQ-FW-335
fn footed(l: &mut List, tile: Rect, (color, mark): (Color, &str)) -> Rect {
    l.round(tile, 9, RAISED);
    let foot = Rect::new((tile.x, tile.bottom() - 18), (tile.w, 18));
    l.text_in(foot, (Font::S, color, Align::Center), mark);
    Rect::new((tile.x, tile.y), (tile.w, tile.h - 18))
}

/// The place for another sound.
// TRLC-LINKS: REQ-FW-259
fn free(l: &mut List, app: &App, at: At) {
    ring(l, app, at);
    let r = tile_rect(at);
    let c = if app.nav.sel == at { TEXT } else { theme::LINE };
    l.round(r, 10, if app.nav.sel == at { RAISED } else { BG });
    l.border(r, (10, 2), theme::LINE);
    l.icon((r.x + 14, r.y + 14), (Font::Icon20, c), "plus");
}

/// Name and controls of the selected sound.
// TRLC-LINKS: REQ-FW-259, REQ-FW-258
fn panel(l: &mut List, app: &App) {
    let at = app.nav.sel;
    let Some(o) = app.open_at(at) else {
        return note(l, app, PANEL + 24);
    };
    let class = o.module.class as u32;
    let ink = ohfw_screen::accent(&o.ui, class);
    l.round(
        Rect::new((MARGIN, PANEL + 9), (6, 22)),
        3,
        theme::readable(ink),
    );
    let r = Rect::new((MARGIN + 16, PANEL), (440, 40));
    let w = l.text_in(r, NAME, &o.item.title);
    let state = sound_text(app, (at, class));
    l.text_in(Rect::new((r.x + w + 14, PANEL + 1), (300, 40)), NOTE, state);
    let right = W - MARGIN - page_name(l, app, o);
    let values = app.shown_values(at);
    let names = item_names(app, at);
    let names = refs(&names);
    let st = sound_state(app, (o, &values, &names));
    ohfw_screen::meters(
        l,
        Rect::new((420, PANEL + 3), (right - 420, 36)),
        (&o.ui, &st),
    );
    ohfw_screen::controls(l, (PANEL + 38, false), (&o.ui, &st));
}

/// What is to be said of a sound: why it is not heard as it should be, or else its class.
// TRLC-LINKS: REQ-FW-259, REQ-FW-291, REQ-FW-335, REQ-FW-338
fn sound_text(app: &App, (at, class): (At, u32)) -> &'static str {
    if app.readings.faults.contains(&at) {
        return "Made trouble: bypassed";
    }
    if is_off(app, at) {
        return app.use_at(at).text();
    }
    if app.limits() == Some(at) {
        return "Drives the output into its limit";
    }
    if !app.preset.is_on(at) {
        return "Bypassed";
    }
    if app.is_mixed(at) {
        "Mono input"
    } else {
        theme::class_name(class)
    }
}

/// The page of controls shown, when there are more; the width it takes.
// TRLC-LINKS: REQ-FW-259
fn page_name(l: &mut List, app: &App, o: &Open) -> i32 {
    let n = o.ui.pages.len();
    let page = app.nav.page_no.min(n.saturating_sub(1));
    if n < 2 {
        return 0;
    }
    let s = format!("{}  {} / {n}", o.ui.pages[page].title, page + 1);
    let at = (W - MARGIN, PANEL + 12);
    l.text(at, (Font::S, TEXT2, Align::Right), &s) + 16
}

/// Nothing can be heard: the most visible thing on the page, in the place of the controls.
// TRLC-LINKS: REQ-FW-339, REQ-FW-379
fn no_sound(l: &mut List, (dsp, is_unfit): (usize, bool)) {
    let (what, help) = match is_unfit {
        true => ("failed its self-test", "Switch the unit off and on"),
        false => (
            "does not answer",
            "Choose a preset, or switch the unit off and on",
        ),
    };
    let r = Rect::new((MARGIN, PANEL), (W - 2 * MARGIN, 152));
    l.round(r, 14, WARN);
    let line = |y: i32, h: i32| Rect::new((r.x, r.y + y), (r.w, h));
    l.icon((W / 2 - 24, r.y + 8), (Font::Icon48, BG), "warning");
    let title = format!("No sound: processor {} {what}", dsp + 1);
    l.text_in(line(58, 40), (Font::L, BG, Align::Center), &title);
    l.text_in(line(104, 30), (Font::M, BG, Align::Center), help);
}

/// What to do with a free place, or why a sound does not play.
// TRLC-LINKS: REQ-FW-259, REQ-FW-256
fn note(l: &mut List, app: &App, y: i32) {
    let at = app.nav.sel;
    let (title, text) = match app.preset.block(at) {
        None => ("Add a sound".into(), "Push the joystick to choose one"),
        Some(_) => (app.block_title(at), app.use_at(at).text()),
    };
    let r = Rect::new((0, y), (W, 36));
    l.text_in(r, (Font::L, TEXT, Align::Center), &title);
    let r = Rect::new((0, y + 38), (W, 28));
    l.text_in(r, (Font::M, TEXT2, Align::Center), text);
}

/// The items a block has chosen: parameter, name and note.
// TRLC-LINKS: REQ-FW-261, REQ-FW-292
fn item_names(app: &App, at: At) -> Vec<(u8, String, String)> {
    let data = app.preset.block(at).map_or(&[][..], |b| &b.data);
    let note = |i: &Item| app.open_at(at).map(|o| i.note(&o.module));
    let name = |d: &crate::preset::Data| match app.library.get(&d.item) {
        Some(i) => (d.param, i.title.clone(), note(i).unwrap_or_default()),
        None => (d.param, format!("{} (missing)", d.name), String::new()),
    };
    data.iter().map(name).collect()
}
// TRLC-LINKS: REQ-FW-261
fn refs(names: &[(u8, String, String)]) -> Vec<Chosen<'_>> {
    let chosen = names.iter().map(|(param, name, note)| Chosen {
        param: *param,
        name,
        note,
    });
    chosen.collect()
}

// TRLC-LINKS: REQ-FW-258
fn sound_state<'a>(app: &'a App, (o, values, items): Shown<'a>) -> State<'a> {
    State {
        values,
        meters: app.readings.meters_of(app.nav.sel),
        items,
        page: app.nav.page_no,
        name: &o.item.title,
        class: o.module.class as u32,
        on: app.is_heard(app.nav.sel) && !is_off(app, app.nav.sel),
        touched: app.nav.touched,
        note: match app.is_mixed(app.nav.sel) {
            true => MONO_NOTE,
            false => "",
        },
        marks: o.module.marks(),
    }
}
/// An open module, its values and the names of its items.
type Shown<'a> = (&'a Open, &'a [f32], &'a [Chosen<'a>]);

/// The page of the selected sound.
// TRLC-LINKS: REQ-FW-258, REQ-FW-256
pub fn edit(l: &mut List, app: &App) {
    let at = app.nav.sel;
    let Some(o) = app.open_at(at) else {
        title(l, app, "Sound");
        let sign = class_at(app, at).map_or("missing", theme::class_icon);
        l.icon((W / 2 - 24, 110), (Font::Icon48, WARN), sign);
        note(l, app, 178);
        if matches!(app.use_at(at), Use::Missing) {
            let s = "Its settings are kept. ACTION shows what can be done.";
            let r = Rect::new((0, 256), (W, 28));
            l.text_in(r, (Font::S, TEXT3, Align::Center), s);
        }
        return feet(l, app);
    };
    let values = app.shown_values(at);
    let names = item_names(app, at);
    let names = refs(&names);
    sound(l, (&o.ui, &sound_state(app, (o, &values, &names))));
}
