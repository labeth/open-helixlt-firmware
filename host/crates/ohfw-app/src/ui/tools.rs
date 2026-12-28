// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Tuner, drum sequencer, looper and USB drive.
use super::*;
use crate::app::{nearest, Shown, IN_TUNE};
use crate::engine::LooperState;
use crate::preset::{Pattern, LANES};
use alloc::string::String;
use ohfw_screen::theme::{DANGER, LINE};

const NOTES: [(&str, bool); 12] = [
    ("C", false),
    ("C", true),
    ("D", false),
    ("D", true),
    ("E", false),
    ("F", false),
    ("F", true),
    ("G", false),
    ("G", true),
    ("A", false),
    ("A", true),
    ("B", false),
];

/// The note in the middle, and how far the string is from it. In tune is a colour, a filled
/// mark and a word. A note that has faded is dim, and nothing is said about its tuning.
// TRLC-LINKS: REQ-FW-070, REQ-FW-071, REQ-FW-259, REQ-FW-353, REQ-FW-354
pub fn tuner(l: &mut List, app: &App) {
    title(l, app, "Tuner");
    let scale = Rect::new((80, 330), (W - 160, 28));
    marks(l, scale);
    match app.readings.tuner.shown {
        Shown::Nothing => {
            let r = Rect::new((0, 160), (W, 60));
            l.text_in(r, (Font::L, TEXT2, Align::Center), "Play a string");
            // two that ring together are often read as a note below both
            let r = Rect::new((0, 224), (W, 30));
            l.text_in(r, (Font::S, TEXT3, Align::Center), "Damp the other strings");
        }
        Shown::Fades(hz) => note(l, (nearest(hz).0, TEXT3)),
        Shown::Rings(hz) => string(l, scale, hz),
    }
    let r = Rect::new((0, 420), (W, 40));
    let s = "The output is silent. Any footswitch leaves the tuner.";
    l.text_in(r, (Font::S, TEXT3, Align::Center), s);
}

/// A string that sounds: its note, and where it is on the scale.
// TRLC-LINKS: REQ-FW-070
fn string(l: &mut List, scale: Rect, hz: f32) {
    let (n, cents) = nearest(hz);
    let good = cents.abs() < IN_TUNE;
    let c = if good { ACCENT } else { TEXT };
    note(l, (n, c));
    needle(l, scale, (cents, c));
    let (word, side) = if good {
        ("In tune", 0)
    } else if cents < 0.0 {
        ("Too low", -1)
    } else {
        ("Too high", 1)
    };
    let at = Rect::new((W / 2 - 100 + side * 260, 276), (200, 36));
    l.text_in(at, (Font::L, c, Align::Center), word);
    let hz = format!("{hz:.1} Hz");
    l.text((W - MARGIN, 80), (Font::M, TEXT2, Align::Right), &hz);
}

/// The name of a MIDI note, and its octave.
// TRLC-LINKS: REQ-FW-070
fn note(l: &mut List, (n, c): (usize, Color)) {
    let (name, sharp) = NOTES[n % 12];
    let w = Font::Xxl.width(name);
    let x = (W - w) / 2;
    l.text((x, 78), (Font::Xxl, c, Align::Left), name);
    if sharp {
        l.icon((x + w + 10, 104), (Font::Icon48, c), "sharp");
    }
    let octave = format!("{}", n as i32 / 12 - 1);
    l.text((x + w + 18, 190), (Font::L, TEXT2, Align::Left), &octave);
}

/// The scale of 50 cents to each side.
// TRLC-LINKS: REQ-FW-070
fn marks(l: &mut List, r: Rect) {
    let mid = r.x + r.w / 2;
    let zone = (r.w as f32 / 100.0 * IN_TUNE) as i32;
    l.round(r, 14, SURFACE);
    l.fill(Rect::new((mid - zone, r.y), (2 * zone, r.h)), RAISED);
    for i in -5..=5i32 {
        let h = if i % 5 == 0 { 14 } else { 8 };
        let x = mid + i * (r.w - 28) / 10;
        l.fill(Rect::new((x - 1, r.bottom() + 6), (2, h)), LINE);
    }
}

/// The mark on the scale.
// TRLC-LINKS: REQ-FW-070
fn needle(l: &mut List, r: Rect, (cents, c): (f32, Color)) {
    let mid = r.x + r.w / 2;
    let x = mid + (cents / 100.0 * (r.w - 28) as f32) as i32;
    let y = r.y + r.h / 2;
    let (a, b) = (x.min(mid), x.max(mid));
    l.fill(Rect::new((a, y - 3), (b - a, 6)), c);
    l.disc((x, y), 40, BG);
    l.disc((x, y), 32, c);
}

/// The pattern: a line of steps for each lane.
// TRLC-LINKS: REQ-FW-003, REQ-FW-259, REQ-FW-270
pub fn sequencer(l: &mut List, app: &App) {
    title(l, app, Page::Sequencer.info().title);
    let r = Rect::new((300, 14), (260, 28));
    l.text_in(r, NOTE, &order(app));
    let grid = Rect::new((112, BAR + 10), (W - 112 - 12, 22));
    let p = app.pattern();
    for lane in 0..LANES {
        let row = grid.row(lane as i32, (22, 3));
        let c = if lane == app.seq.lane as usize {
            TEXT
        } else {
            TEXT3
        };
        let name = Rect::new((14, row.y), (94, row.h));
        l.text_in(name, (Font::S, c, Align::Left), &app.lane_name(lane));
        steps(l, app, (row, p, lane));
    }
    let (ui, values) = panel::ui(app, Page::Sequencer);
    let st = state(app, &values);
    ohfw_screen::controls(l, (BAR + 10 + 8 * 25 + 6, false), (&ui, &st));
    let line = Rect::new((0, 396), (W, 26));
    tip(l, line, (&ui, &st));
    feet(l, app);
}

/// The order in which patterns play.
// TRLC-LINKS: REQ-FW-003
fn order(app: &App) -> String {
    let chain = &app.preset.drums.chain;
    if chain.is_empty() {
        return format!("Pattern {} repeats", app.seq.pattern + 1);
    }
    let numbers: alloc::vec::Vec<String> = chain.iter().map(|c| format!("{}", c + 1)).collect();
    format!("Order {}", numbers.join(" "))
}

// TRLC-LINKS: REQ-FW-003, REQ-FW-259
fn steps(l: &mut List, app: &App, (row, p, lane): (Rect, &Pattern, usize)) {
    let n = p.len.max(16) as i32;
    let plays = app.readings.step.filter(|_| app.engine.transport.play);
    for s in 0..p.len {
        let mut r = row.col(s as i32, (n, if n > 16 { 2 } else { 4 }));
        // a little more room before each beat
        r.x += 2 - s as i32 % 4;
        let v = p.vel[lane][s as usize];
        let here = plays == Some(s);
        if (lane as u8, s) == (app.seq.lane, app.seq.step) {
            l.round(r.inset(-2), 6, TEXT);
        }
        l.round(r, 4, step_color((s, v), here));
    }
}

/// Colour of a step with a velocity: soft notes are darker, every second beat has another ground,
/// and the step that plays stands out.
// TRLC-LINKS: REQ-FW-003, REQ-FW-259
fn step_color((step, velocity): (u8, u8), plays: bool) -> Color {
    match (velocity, plays) {
        (0, true) => LINE,
        (0, false) if step / 4 % 2 == 0 => RAISED,
        (0, false) => SURFACE,
        (_, true) => TEXT,
        (v, false) => SURFACE.mix(ACCENT, 12 + v as u32 * 20 / 127),
    }
}

/// The state of the loop in a word, and where it is.
// TRLC-LINKS: REQ-FW-074, REQ-FW-259
pub fn looper(l: &mut List, app: &App) {
    title(l, app, "Looper");
    let (sign, word, c) = match app.loop_state() {
        LooperState::Empty => ("looper", "Empty", TEXT2),
        LooperState::Recording => ("record", "Recording", DANGER),
        LooperState::Playing => ("play", "Playing", ACCENT),
        LooperState::Overdubbing => ("record", "Overdubbing", WARN),
        LooperState::Stopped => ("stop", "Stopped", TEXT),
    };
    let w = Font::Xl.width(word) + 64;
    let x = (W - w) / 2;
    l.icon((x, 134), (Font::Icon48, c), sign);
    l.text((x + 64, 126), (Font::Xl, c, Align::Left), word);
    let (pos, len) = app.readings.looper;
    let bar = Rect::new((60, 230), (W - 120, 20));
    l.round(bar, 10, SURFACE);
    if len > 0.0 {
        let part = (pos / len).clamp(0.0, 1.0);
        let w = (bar.w as f32 * part) as i32;
        l.round(Rect::new((bar.x, bar.y), (w.max(20), bar.h)), 10, c);
        let s = format!("{pos:.1} / {len:.1} s");
        l.text((W / 2, 270), (Font::L, TEXT, Align::Center), &s);
    }
    let r = Rect::new((0, 350), (W, 40));
    let s = "Hold FS6 for the looper on the footswitches";
    l.text_in(r, (Font::S, TEXT3, Align::Center), s);
    feet(l, app);
}

/// The drive belongs to the computer or to the unit.
// TRLC-LINKS: REQ-FW-085, REQ-FW-259
pub fn drive(l: &mut List, app: &App) {
    title(l, app, "USB Drive");
    let (c, head, body) = if app.drive_mode {
        (
            ACCENT,
            "The computer has the drive",
            "Eject it on the computer, then push the joystick.",
        )
    } else {
        (
            TEXT,
            "Copy files from a computer",
            "Push the joystick: the unit appears as a drive with SOUNDS, IRS and MODELS.",
        )
    };
    l.icon((W / 2 - 24, 130), (Font::Icon48, c), "usb");
    let r = Rect::new((0, 200), (W, 44));
    l.text_in(r, (Font::L, c, Align::Center), head);
    let r = Rect::new((0, 250), (W, 36));
    l.text_in(r, (Font::M, TEXT2, Align::Center), body);
    feet(l, app);
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    #[test]
    // TRLC-LINKS: REQ-FW-070
    fn pitches_have_their_names() {
        let name = |hz: f32| {
            let mut l = List::default();
            note(&mut l, (nearest(hz).0, TEXT));
            let has = |s: &&str| l.shows(s);
            let names = ["A", "C", "E", "F"].into_iter().filter(has);
            let octaves = ["2", "4"].into_iter().filter(has);
            names.chain(octaves).collect::<Vec<_>>()
        };
        assert_eq!(name(440.0), ["A", "4"]);
        assert_eq!(name(349.2), ["F", "4"]);
        assert_eq!(name(82.41), ["E", "2"]);
        assert_eq!(name(276.0), ["C", "4"]);
    }
}
