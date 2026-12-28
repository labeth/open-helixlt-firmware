// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! What a page says with places and sizes instead of texts: the side of the tuner's mark, the
//! height of a fader and of a list's place mark, the blocks of a meter, the steps of the drums.
use super::*;
use crate::preset::PART_NAMES;
use ohfw_screen::theme::{ACCENT, RAISED, SURFACE, TEXT, TEXT2, TEXT3, WARN};
use ohfw_screen::{Color, List, Rect, Shape};

/// The places of the shapes that `keep` takes.
// TRLC-LINKS: REQ-FW-259
fn places(u: &Unit, keep: impl Fn(Rect, Color, Shape) -> bool) -> Vec<Rect> {
    let mut l = List::default();
    crate::ui::draw(&mut l, &u.app);
    let kept = l.shapes().filter(|(r, c, s)| keep(*r, *c, *s));
    kept.map(|(r, _, _)| r).collect()
}
// TRLC-LINKS: REQ-FW-259
fn plates(u: &Unit, size: (i32, i32), color: Color) -> Vec<Rect> {
    places(u, |r, c, s| {
        s == Shape::Plate && (r.w, r.h) == size && c == color
    })
}

#[test]
// TRLC-LINKS: REQ-FW-070, REQ-FW-259
fn the_mark_of_the_tuner_is_left_when_too_low_and_right_when_too_high() {
    let mut u = Unit::new();
    let mut mark = |cents: f32| {
        u.app.open(Page::Tuner);
        u.hears(&[(from_a(cents), 0.98); 5]);
        let dots = places(&u, |_, c, s| {
            s == Shape::Disc && [TEXT, ACCENT].contains(&c)
        });
        assert_eq!(dots.len(), 1);
        dots[0].x + dots[0].w / 2
    };
    let at = [-49.0, -25.0, 0.0, 25.0, 49.0].map(&mut mark);
    assert_eq!(at, [101, 247, 400, 553, 699]);
}

#[test]
// TRLC-LINKS: REQ-FW-258, REQ-FW-061
fn a_fader_goes_up_when_its_knob_is_turned_right() {
    let mut u = Unit::new();
    u.add(DRUMS, &samples::DRUMS);
    u.wait(500);
    u.app.select((DRUMS, 0));
    u.app.open(Page::Edit);
    let mut cap = |turned: i32| {
        u.app.encoder(Enc::Knob(0), turned);
        plates(&u, (52, 22), TEXT)[0].y
    };
    let [low, middle, high] = [-200, 50, 200].map(&mut cap);
    assert_eq!((low - middle, middle - high), (68, 68));
}

#[test]
// TRLC-LINKS: REQ-FW-258, REQ-FW-133
fn a_meter_lights_more_blocks_the_louder_it_is() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::GATE);
    u.wait(500);
    u.app.select((GUITAR, 0));
    u.app.open(Page::Edit);
    let (dsp, slot) = u.app.engine.now.route.nodes((GUITAR, 0)).unwrap().slots[0];
    let mut dark = |db: f32| {
        u.app
            .report(dsp, (msg::NODE_METERS, &[slot, 1, db.to_bits()]));
        let is_block = |r: Rect| r.y < 80 && (8..=10).contains(&r.h);
        places(&u, |r, c, s| {
            s == Shape::Plate && is_block(r) && c == RAISED
        })
        .len()
    };
    let dark = [-60.0, -45.0, -30.0, -15.0, 0.0].map(&mut dark);
    assert_eq!(dark, [14, 10, 7, 3, 0]);
}

#[test]
// TRLC-LINKS: REQ-FW-259, REQ-FW-062
fn the_place_mark_of_a_list_goes_down_with_the_list() {
    let mut u = Unit::new();
    u.app.open(Page::Library);
    let mut mark = |lines: i32| {
        u.app.move_row(lines);
        let track = |r: Rect| r.x == 790 && r.w == 4;
        let mark = places(&u, |r, c, _| track(r) && c == TEXT3);
        let all = places(&u, |r, c, _| track(r) && c == SURFACE);
        (mark[0].y - all[0].y, all[0].bottom() - mark[0].bottom())
    };
    let [first, middle, last] = [0, 6, 20].map(&mut mark);
    assert_eq!((first.0, last.1), (0, 0));
    assert!(first.0 < middle.0 && middle.0 < last.0);
}

/// Lane and number of the steps drawn in one of `colors`, from their places in the grid.
// TRLC-LINKS: REQ-FW-003, REQ-FW-259
fn steps(u: &Unit, colors: impl Fn(Color) -> bool) -> Vec<(i32, i32)> {
    let grid = |r: Rect| r.h == 22 && (66..270).contains(&r.y) && r.x > 100;
    let all = places(u, |r, c, s| s == Shape::Plate && grid(r) && colors(c));
    let at = all.iter().map(|r| ((r.y - 66) / 25, (r.x - 110) / 42));
    at.collect()
}

#[test]
// TRLC-LINKS: REQ-FW-003, REQ-FW-259
fn the_grid_shows_the_steps_that_are_set_and_the_one_that_plays() {
    let mut u = Unit::new();
    u.app.open(Page::Sequencer);
    let is_set = |c: Color| ![RAISED, SURFACE, TEXT].contains(&c);
    let kick = [0, 8, 10].map(|s| (0, s));
    let snare = [4, 12].map(|s| (1, s));
    let hat = [0, 2, 4, 6, 8, 10, 12, 14].map(|s| (2, s));
    let beat = [&kick[..], &snare, &hat].concat();
    assert_eq!(steps(&u, is_set), beat);
    u.app.set_playing(true);
    u.app.report(1, (msg::STEP, &[4, 0, 4]));
    assert_eq!(steps(&u, |c| c == TEXT), [(1, 4), (2, 4)]);
}

#[test]
// TRLC-LINKS: REQ-FW-003, REQ-FW-062, REQ-FW-259
fn the_frame_in_the_grid_is_around_the_chosen_step() {
    let mut u = Unit::new();
    u.app.open(Page::Sequencer);
    u.press(Control::JoyDown);
    u.press(Control::JoyDown);
    u.press(Control::JoyRight);
    let frame = places(&u, |r, c, s| s == Shape::Plate && r.h == 26 && c == TEXT);
    let at = frame.iter().map(|r| ((r.y - 64) / 25, (r.x - 108) / 42));
    assert_eq!(at.collect::<Vec<_>>(), [(2, 1)]);
}

#[test]
// TRLC-LINKS: REQ-FW-258
fn the_arrows_of_a_list_are_lit_where_it_goes_on() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.wait(500);
    u.app.select((GUITAR, 0));
    let mut lit = |turned: i32| {
        u.app.encoder(Enc::Knob(3), turned);
        // the strokes of the arrows over and under the fourth control
        let column = |r: Rect| (400..530).contains(&r.x);
        let lit = places(&u, |r, c, s| s == Shape::Line && column(r) && c == TEXT2);
        let above = lit.iter().filter(|r| r.y < 350).count();
        (above, lit.len() - above)
    };
    assert_eq!([0, 2, 9].map(&mut lit), [(0, 2), (2, 2), (2, 0)]);
}

#[test]
// TRLC-LINKS: REQ-FW-074, REQ-FW-259
fn the_bar_of_the_looper_grows_with_the_place_in_the_loop() {
    let mut u = Unit::new();
    u.app.open(Page::Looper);
    let mut bar = |at: f32| {
        u.app.readings.looper = (at, 8.0);
        let bars = places(&u, |r, _, s| s == Shape::Plate && (r.y, r.h) == (230, 20));
        assert_eq!(bars[1].x, bars[0].x, "from the left");
        bars[1].w * 8 / bars[0].w
    };
    assert_eq!([2.0, 4.0, 8.0].map(&mut bar), [2, 4, 8]);
}

/// Where a text stands.
// TRLC-LINKS: REQ-FW-259
fn text_place(u: &Unit, text: &str) -> Rect {
    places(u, |_, _, s| matches!(s, Shape::Text(_, t) if t == text))[0]
}

#[test]
// TRLC-LINKS: REQ-FW-259
fn the_note_of_a_free_place_stands_between_the_parts_and_the_footswitches() {
    let u = Unit::new();
    let row = text_place(&u, PART_NAMES[2]);
    let title = text_place(&u, "Add a sound");
    let text = text_place(&u, "Push the joystick to choose one");
    assert!(row.bottom() < title.y && title.bottom() <= text.y);
    // the labels of the footswitches begin at 424
    assert!(text.bottom() < 424);
}

#[test]
// TRLC-LINKS: REQ-FW-259, REQ-FW-062
fn the_row_of_the_selected_part_is_lit_and_no_other() {
    let mut u = Unit::new();
    for part in 0..3 {
        u.app.select((part, 0));
        let rows = places(&u, |r, c, s| s == Shape::Plate && r.w > 700 && c == SURFACE);
        let is_lit = |name: &&&str| {
            let at = text_place(&u, name);
            rows.iter()
                .any(|r| r.y <= at.y && at.bottom() <= r.bottom())
        };
        let lit = PART_NAMES.iter().filter(is_lit).collect::<Vec<&&str>>();
        assert_eq!(lit, [&PART_NAMES[part as usize]]);
    }
}

#[test]
// TRLC-LINKS: REQ-FW-259, REQ-FW-090
fn the_dot_of_an_unsaved_preset_stands_behind_its_name() {
    let mut u = Unit::new();
    u.app.preset.name = "Lead".into();
    u.app.dirty = true;
    let name = text_place(&u, "Lead");
    let dot = places(&u, |r, c, s| s == Shape::Disc && c == WARN && r.y < 56)[0];
    assert!(name.right() < dot.x && dot.right() < name.right() + 30);
    assert!(name.y < dot.y && dot.bottom() < name.bottom());
}

#[test]
// TRLC-LINKS: REQ-FW-259, REQ-FW-258
fn the_state_of_a_sound_stands_in_line_with_its_name() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.wait(500);
    u.app.select((GUITAR, 0));
    let middle = |text: &str| {
        let r = text_place(&u, text);
        2 * r.y + r.h
    };
    let line = ["Green Drive", "Drive", "Main  1 / 2"].map(middle);
    // twice the middle: two pixels at most between letters of two sizes
    let apart = line.iter().max().unwrap() - line.iter().min().unwrap();
    assert!(apart <= 4, "{line:?}");
}

#[test]
// TRLC-LINKS: REQ-FW-354
fn the_name_of_a_faded_note_is_dimmed() {
    let mut u = Unit::new();
    u.app.open(Page::Tuner);
    let mut color = |readings: &[(f32, f32)]| {
        u.hears(readings);
        let mut l = List::default();
        crate::ui::draw(&mut l, &u.app);
        let name = |(_, c, s)| matches!(s, Shape::Text(_, "A")).then_some(c);
        let found = l.shapes().find_map(name);
        found
    };
    assert_eq!(color(&[(445.0, 0.98); 2]), Some(TEXT));
    assert_eq!(color(&[(0.0, 0.0); 2]), Some(TEXT3));
}
