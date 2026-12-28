// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Where things stand on the page of the tuner and on that of the patterns.
use super::*;
use crate::scenes;
use alloc::collections::BTreeMap;
use ohfw_screen::{Font, List, Rect, Shape};

const WIDTH: i32 = 800;

/// What a page draws: the place, and the font and the text of what is written.
type Drawn = Vec<(Rect, Option<(Font, String)>)>;

/// The pages with these names.
// TRLC-LINKS: REQ-FW-259
fn pages(names: &[&str]) -> BTreeMap<String, Drawn> {
    let mut all = BTreeMap::new();
    scenes::all(&mut |u, name| {
        if !names.contains(&name) {
            return;
        }
        let mut l = List::default();
        crate::ui::draw(&mut l, &u.app);
        let one = |(r, _, s): (Rect, _, Shape)| match s {
            Shape::Text(f, t) => (r, Some((f, String::from(t)))),
            _ => (r, None),
        };
        all.insert(String::from(name), l.shapes().map(one).collect());
    });
    assert_eq!(all.len(), names.len());
    all
}

// TRLC-LINKS: REQ-FW-070
fn written(page: &Drawn, wanted: impl Fn(Font, &str) -> bool) -> Rect {
    let is = |w: &Option<(Font, String)>| w.as_ref().is_some_and(|(f, t)| wanted(*f, t));
    page.iter().find(|(_, w)| is(w)).expect("it is written").0
}

#[test]
// TRLC-LINKS: REQ-FW-070, REQ-FW-259
fn the_note_is_in_the_middle_and_its_octave_beside_it() {
    for (name, page) in pages(&["20-tuner", "21-tuner-in-tune", "21-tuner-fades"]) {
        let note = written(&page, |f, _| f == Font::Xxl);
        assert!((note.x + note.right() - WIDTH).abs() <= 1, "{name}");
        let is_octave = |f, t: &str| f == Font::L && t.parse::<i32>().is_ok();
        let gap = written(&page, is_octave).x - note.right();
        assert!((10..30).contains(&gap), "{name}: {gap}");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-070, REQ-FW-259
fn the_lines_of_the_scale_are_as_far_to_the_left_as_to_the_right() {
    for (name, page) in pages(&["20-tuner-nothing", "20-tuner"]) {
        let lines = page.iter().map(|p| p.0).filter(|r| r.w == 2);
        let mut middles: Vec<i32> = lines.map(|r| 2 * r.x + r.w - WIDTH).collect();
        middles.sort_unstable();
        assert_eq!((middles.len(), middles[5]), (11, 0), "{name}");
        let is_even = |i: usize| (middles[i] + middles[10 - i]).abs() <= 2;
        assert!((0..5).all(is_even), "{name}: {middles:?}");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-003, REQ-FW-259
fn the_controls_of_a_pattern_are_below_its_last_lane() {
    let u = Unit::new();
    let last = u.app.lane_name(LANES - 1);
    let page = pages(&["23-sequencer"]).remove("23-sequencer").unwrap();
    let at = page
        .iter()
        .position(|(_, w)| w.as_ref().is_some_and(|w| w.1 == last));
    let mut rest = page[at.expect("the last lane")..].iter().map(|p| p.0);
    let lane = rest.next().unwrap();
    let below: Vec<Rect> = rest.filter(|r| r.y + r.h / 2 > lane.bottom()).collect();
    let gap = below.iter().map(|r| r.y - lane.bottom()).min();
    // apart from the lanes, as those are from the title
    assert!(gap.is_some_and(|g| g >= 10), "{gap:?}");
}
