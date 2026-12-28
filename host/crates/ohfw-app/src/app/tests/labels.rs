// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The words and signs on the unit's pages say what happens: controls and choices are found by
//! their name, as a player does, and the sound or the preset is looked at.
use super::*;
use crate::engine::wire::played;
use crate::library::Use;
use crate::midi::{Msg, Port, VelocityCurve};
use ohfw_screen::{icon, Canvas, List, HEIGHT, WIDTH};

// TRLC-LINKS: REQ-FW-259
fn screen(u: &Unit) -> List {
    let mut l = List::default();
    crate::ui::draw(&mut l, &u.app);
    l
}

/// Which of `words` the display shows.
// TRLC-LINKS: REQ-FW-259
fn shown<'a>(u: &Unit, words: &[&'a str]) -> Vec<&'a str> {
    let l = screen(u);
    words.iter().copied().filter(|w| l.shows(w)).collect()
}

/// Turn the control `label` of `page` by `d`.
// TRLC-LINKS: REQ-FW-061
fn turn(u: &mut Unit, (page, label): (Page, &str), d: i32) {
    u.app.open(page);
    let ui = panel::ui(&u.app, page).0;
    let k = ui.pages[0].items.iter().position(|i| i.label == label);
    u.app.encoder(Enc::Knob(k.unwrap() as u8), d);
}

/// Turn the menu `label` of `page` until it says `choice`.
// TRLC-LINKS: REQ-FW-061, REQ-FW-259
fn choose(u: &mut Unit, at: (Page, &str), choice: &str) {
    turn(u, at, -99);
    let says = |u: &Unit| {
        let (ui, values) = panel::ui(&u.app, at.0);
        let k = ui.pages[0].items.iter().position(|i| i.label == at.1);
        let item = &ui.pages[0].items[k.unwrap()];
        item.choices[item.choice(values[k.unwrap()])].0.clone()
    };
    for _ in 0..20 {
        if says(u) == choice {
            return;
        }
        turn(u, at, 1);
    }
    panic!("no {choice} in {}", at.1);
}

/// Part and loudness of the notes that reach the DSPs.
// TRLC-LINKS: REQ-FW-002
fn notes(u: &mut Unit) -> Vec<(u32, f32)> {
    let sent = u.wait(10).concat();
    let on = sent.into_iter().filter(|m| m.op == op::NOTE_ON);
    on.map(|m| (m.operands[1], f32::from_bits(m.operands[3])))
        .collect()
}

#[test]
// TRLC-LINKS: REQ-FW-002, REQ-FW-259
fn each_velocity_curve_sounds_as_its_name_says() {
    let mut u = Unit::new();
    u.add(KEYS, &samples::PIANO);
    u.wait(20);
    u.app.settings.velocity = VelocityCurve::Linear;
    let mut loudness = |curve| {
        choose(&mut u, (Page::Keys, "Velocity"), curve);
        [32, 96].map(|vel| {
            let (ch, note) = (0, 60);
            u.app.midi_in(Port::Din, Msg::NoteOn { ch, note, vel });
            notes(&mut u)[0].1
        })
    };
    let linear = [32.0 / 127.0, 96.0 / 127.0];
    assert_eq!(loudness("Linear"), linear);
    let soft = loudness("Soft");
    assert!(soft[0] > linear[0] && soft[1] > linear[1], "{soft:?}");
    let hard = loudness("Hard");
    assert!(hard[0] < linear[0] && hard[1] < linear[1], "{hard:?}");
    let fixed = loudness("Fixed");
    assert_eq!(fixed[0], fixed[1]);
}

#[test]
// TRLC-LINKS: REQ-FW-268, REQ-FW-259
fn the_guitar_plays_the_part_that_the_menu_names() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::TRACKER);
    u.add(KEYS, &samples::PIANO);
    u.add(DRUMS, &samples::DRUMS);
    u.wait(500);
    let mut parts = |choice| -> Vec<u32> {
        choose(&mut u, (Page::Route, "Guitar plays"), choice);
        u.wait(500);
        u.app.source_event(0, (played::NOTE_ON, 64, 0.5));
        notes(&mut u).into_iter().map(|n| n.0).collect()
    };
    assert_eq!(parts("Keys"), [KEYS as u32]);
    assert_eq!(parts("Drums"), [DRUMS as u32]);
    assert_eq!(parts("Nothing"), []);
}

#[test]
// TRLC-LINKS: REQ-FW-268, REQ-FW-259
fn the_guitar_plays_midi_out_on_the_channel_that_the_menu_names() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::TRACKER);
    let mut channels = |choice| -> Vec<u8> {
        choose(&mut u, (Page::Route, "MIDI out"), choice);
        u.wait(500);
        u.app.take_out();
        u.app.source_event(0, (played::NOTE_ON, 64, 0.5));
        let sent = u.app.take_out().midi.into_iter();
        let channel = |m| match m {
            Msg::NoteOn { ch, .. } => Some(ch + 1),
            _ => None,
        };
        sent.filter_map(|m| channel(m.1)).collect()
    };
    assert_eq!(channels("1"), [1]);
    assert_eq!(channels("10"), [10]);
    assert_eq!(channels("16"), [16]);
    assert_eq!(channels("Off"), []);
}

/// What the controls of the unit's pages stand for in the preset and the settings.
// TRLC-LINKS: REQ-FW-259
fn state(u: &Unit) -> Vec<(&'static str, f32)> {
    let (a, p) = (&u.app, &u.app.preset);
    let mixer = |part: u8| p.mixer[part as usize];
    alloc::vec![
        ("Guitar", mixer(GUITAR).level_db),
        ("Keys", mixer(KEYS).level_db),
        ("Drums", mixer(DRUMS).level_db),
        ("Guitar pan", mixer(GUITAR).pan),
        ("Keys pan", mixer(KEYS).pan),
        ("Drums pan", mixer(DRUMS).pan),
        ("Tempo", a.time.bpm),
        ("Metronome", a.time.metronome as u8 as f32),
        ("Click level", a.settings.metronome_level as f32),
        ("Octave", p.keys.octave as f32),
        ("Bend range", p.keys.bend as f32),
        ("Swing", p.drums.swing as f32),
        ("Steps", a.pattern().len as f32),
        ("Lane", a.seq.lane as f32),
    ]
}

/// The names of what changes in a new unit when the control `label` of `page` is turned.
// TRLC-LINKS: REQ-FW-061, REQ-FW-259
fn changed_by(page: Page, label: &str) -> Vec<&'static str> {
    let mut u = Unit::new();
    let old = state(&u);
    // the steps start at their most
    turn(&mut u, (page, label), if label == "Steps" { -2 } else { 2 });
    let new = state(&u);
    let changed = old.iter().zip(&new).filter(|(a, b)| a.1 != b.1);
    changed.map(|(a, _)| a.0).collect()
}

#[test]
// TRLC-LINKS: REQ-FW-061, REQ-FW-259, REQ-FW-004, REQ-FW-072
fn each_knob_changes_what_its_label_names_and_nothing_else() {
    let u = Unit::new();
    let known: Vec<_> = state(&u).into_iter().map(|s| s.0).collect();
    let mut turned = 0;
    for page in [Page::Mixer, Page::Tempo, Page::Keys, Page::Sequencer] {
        let ui = panel::ui(&u.app, page).0;
        let labels = ui.pages[0].items.iter().map(|i| i.label.as_str());
        for label in labels.filter(|l| known.contains(l)) {
            assert_eq!(changed_by(page, label), [label]);
            turned += 1;
        }
    }
    assert_eq!(turned, known.len() + 1, "the tempo is on two pages");
}

#[test]
// TRLC-LINKS: REQ-FW-256, REQ-FW-257, REQ-FW-259
fn a_fault_and_a_missing_sound_have_their_own_signs() {
    let signs = |u: &Unit| {
        let l = screen(u);
        ["warning", "missing"].map(|n| l.shows(&String::from(icon(n).unwrap())))
    };
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.wait(500);
    u.app.open(Page::Home);
    u.app.message = None;
    assert_eq!(signs(&u), [false, false]);
    u.app.readings.faults.push((GUITAR, 0));
    assert_eq!(signs(&u), [true, false]);
    let id = u.app.preset.parts[0][0].module.id;
    u.app.delete_item(&id, &mut u.files).unwrap();
    u.wait(500);
    u.app.message = None;
    assert_eq!(u.app.use_at((GUITAR, 0)), Use::Missing);
    assert_eq!(signs(&u), [false, true]);
}

#[test]
// TRLC-LINKS: REQ-FW-070, REQ-FW-259
fn the_tuner_says_where_the_string_is() {
    let mut u = Unit::new();
    u.app.open(Page::Tuner);
    let mut says = |hz: f32| {
        u.hears(&[(hz, 0.98); 5]);
        shown(&u, &["Too low", "In tune", "Too high"])
    };
    assert_eq!(says(438.0), ["Too low"]);
    assert_eq!(says(440.0), ["In tune"]);
    assert_eq!(says(442.0), ["Too high"]);
}

/// The needle lies left of the middle for a string that is too low, right for one too high.
#[test]
// TRLC-LINKS: REQ-FW-070
fn the_needle_points_to_the_side_of_the_error() {
    let mut u = Unit::new();
    let mut marked = |cents: f32| {
        u.app.open(Page::Tuner);
        u.hears(&[(from_a(cents), 0.98); 5]);
        let mut fb = alloc::vec![0u16; WIDTH * HEIGHT];
        screen(&u).draw(&mut Canvas::new(&mut fb, WIDTH));
        // the scale 100 pixels to each side of its middle, against its empty end
        let at = |x: usize| fb[344 * WIDTH + x];
        [WIDTH / 2 - 100, WIDTH / 2 + 100].map(|x| at(x) != at(WIDTH / 2 + 290))
    };
    assert_eq!(marked(-20.0), [true, false]);
    assert_eq!(marked(20.0), [false, true]);
}

#[test]
// TRLC-LINKS: REQ-FW-003, REQ-FW-259
fn the_order_of_the_patterns_is_told_from_one() {
    let mut u = Unit::new();
    u.app.open(Page::Sequencer);
    u.app.show_pattern(1);
    let words = ["Pattern 1", "Pattern 2 repeats", "Order 1 2"];
    assert_eq!(shown(&u, &words), ["Pattern 2 repeats"]);
    u.app.preset.drums.chain = [0, 1].into();
    assert_eq!(shown(&u, &words), ["Order 1 2"]);
}

#[test]
// TRLC-LINKS: REQ-FW-074, REQ-FW-259
fn the_looper_says_what_it_does() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.wait(10);
    u.app.open(Page::Looper);
    let words = ["Empty", "Recording", "Playing", "Overdubbing", "Stopped"];
    for (n, word) in (0..).zip(words) {
        u.app.report(1, (msg::LOOPER, &[n, 0, 0]));
        assert_eq!(shown(&u, &words), [word]);
    }
}

#[test]
// TRLC-LINKS: REQ-FW-085, REQ-FW-259
fn the_drive_page_says_who_has_the_drive() {
    let mut u = Unit::new();
    u.app.open(Page::Drive);
    let words = ["The computer has the drive", "Copy files from a computer"];
    assert_eq!(shown(&u, &words), words[1..]);
    u.app.drive_mode = true;
    assert_eq!(shown(&u, &words), words[..1]);
}

#[test]
// TRLC-LINKS: REQ-FW-266, REQ-FW-259
fn the_title_says_that_the_sounds_are_off() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.wait(500);
    assert_eq!(shown(&u, &["Sounds off", "Loading"]), [""; 0]);
    u.app.library.safe_start = true;
    assert_eq!(shown(&u, &["Sounds off", "Loading"]), ["Sounds off"]);
}

#[test]
// TRLC-LINKS: REQ-FW-257, REQ-FW-259, REQ-FW-060
fn the_home_page_says_how_the_selected_sound_plays() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.wait(500);
    let words = ["Made trouble: bypassed", "Bypassed", "Muted"];
    assert_eq!(shown(&u, &words), [""; 0]);
    u.app.preset.mixer[GUITAR as usize].mute = true;
    assert_eq!(shown(&u, &words), ["Muted"]);
    u.press(Control::Fs(0));
    assert!(!u.app.preset.is_on((GUITAR, 0)));
    u.app.message = None;
    assert_eq!(shown(&u, &words), ["Bypassed", "Muted"]);
    u.app.readings.faults.push((GUITAR, 0));
    u.app.preset.mixer[GUITAR as usize].mute = false;
    assert_eq!(shown(&u, &words), ["Made trouble: bypassed"]);
}

#[test]
// TRLC-LINKS: REQ-FW-259
fn the_selected_part_stands_out_on_the_home_page() {
    let mut u = Unit::new();
    // near the right end of its row, where no sound is
    let light = |u: &Unit, part: u8| {
        let mut fb = alloc::vec![0u16; WIDTH * HEIGHT];
        screen(u).draw(&mut Canvas::new(&mut fb, WIDTH));
        fb[(94 + 64 * part as usize) * WIDTH + WIDTH - 12]
    };
    for part in [GUITAR, DRUMS] {
        u.app.nav.sel = (part, 0);
        let all = [GUITAR, KEYS, DRUMS].map(|p| light(&u, p));
        let other = all[KEYS as usize];
        let differ: Vec<bool> = all.iter().map(|c| *c != other).collect();
        assert_eq!(differ, [part == GUITAR, false, part == DRUMS]);
    }
}

#[test]
// TRLC-LINKS: REQ-FW-061, REQ-FW-003
fn the_pattern_after_the_last_one_is_new_and_belongs_to_the_preset() {
    let mut u = Unit::new();
    u.add(DRUMS, &samples::DRUMS);
    u.app.save_preset(3);
    u.wait(500);
    let n = u.app.preset.drums.patterns.len();
    u.app.show_pattern(n as u8 - 1);
    assert!(!u.app.dirty, "the last one is there");
    u.app.show_pattern(n as u8);
    assert!(u.app.dirty);
    assert_eq!(u.app.preset.drums.patterns.len(), n + 1);
    assert_eq!(count(&u.wait(100), op::PATTERN_SET), 2, "both DSPs");
}
