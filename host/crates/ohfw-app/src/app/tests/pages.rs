// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! What the pages show, and what their lines and knobs change.
use super::*;
use crate::app::panel;
use crate::app::Sys;
use crate::midi::{ChannelSel, Routing, VelocityCurve};

#[test]
// TRLC-LINKS: REQ-FW-250
fn the_size_of_an_item_is_never_shown_too_small() {
    let sizes = [1, 1024, 1025, 2048, 2049].map(crate::app::pages::kilobytes);
    assert_eq!(sizes, ["1 KB", "1 KB", "2 KB", "2 KB", "3 KB"]);
}

/// Title and value of each line of the page.
// TRLC-LINKS: REQ-FW-259
fn lines(u: &Unit) -> Vec<(String, String)> {
    let rows = u.app.rows().into_iter();
    rows.map(|r| (r.title, r.value)).collect()
}

/// The value of the line called `title`.
// TRLC-LINKS: REQ-FW-259
fn value(u: &Unit, title: &str) -> String {
    let found = lines(u).into_iter().find(|l| l.0 == title);
    found.unwrap_or_else(|| panic!("no {title}")).1
}

/// Turn the value of the line called `title` with its knob.
// TRLC-LINKS: REQ-FW-061
fn turn(u: &mut Unit, title: &str, d: i32) {
    u.app.nav.list = lines(u).iter().position(|l| l.0 == title).unwrap();
    u.app.encoder(Enc::Knob(5), d);
}

#[test]
// TRLC-LINKS: REQ-FW-078, REQ-FW-079, REQ-FW-062
fn the_channels_go_from_all_to_16_and_round() {
    type Of = fn(&Routing) -> ChannelSel;
    let channels: [(&str, Of); 3] = [
        ("Control channel", |r| r.control_channel),
        ("Keys channel", |r| r.keys_channel),
        ("Drum channel", |r| r.drum_channel),
    ];
    for (title, of) in channels {
        let mut u = Unit::new();
        u.app.open(Page::Midi);
        while value(&u, title) != "All" {
            turn(&mut u, title, -1);
        }
        assert_eq!(of(&u.app.settings.routing), ChannelSel::Omni);
        turn(&mut u, title, 1);
        assert_eq!(value(&u, title), "1");
        assert_eq!(of(&u.app.settings.routing), ChannelSel::Ch(0));
        turn(&mut u, title, -2);
        assert_eq!(value(&u, title), "16");
        assert_eq!(of(&u.app.settings.routing), ChannelSel::Ch(15));
    }
}

#[test]
// TRLC-LINKS: REQ-FW-077, REQ-FW-078, REQ-FW-062, REQ-FW-093
fn each_midi_switch_has_its_own_setting() {
    type Of = fn(&Routing) -> bool;
    let switches: [(&str, Of); 6] = [
        ("Program change in", |r| r.pc_receive),
        ("Clock in", |r| r.clock_receive),
        ("Clock out", |r| r.clock_send),
        ("DIN thru", |r| r.din_thru),
        ("DIN to USB", |r| r.din_to_usb),
        ("USB to DIN", |r| r.usb_to_din),
    ];
    let mut u = Unit::new();
    u.app.open(Page::Midi);
    for (title, of) in switches {
        let old = u.app.settings.routing;
        u.choose(title);
        let new = u.app.settings.routing;
        let changed = switches.iter().filter(|s| s.1(&old) != s.1(&new));
        assert!(changed.map(|s| s.0).eq([title]));
        assert_eq!(value(&u, title), if of(&new) { "On" } else { "Off" });
    }
}

#[test]
// TRLC-LINKS: REQ-FW-093, REQ-FW-067, REQ-FW-062
fn the_settings_change_and_go_round() {
    let mut u = Unit::new();
    u.app.open(Page::Settings);
    u.app.settings.brightness = 90;
    let title = "Display brightness";
    let shown = |u: &mut Unit, d| {
        turn(u, title, d);
        value(u, title)
    };
    assert_eq!(
        [1, 1, -1].map(|d| shown(&mut u, d)),
        ["100 %", "10 %", "100 %"]
    );
    assert!(u.app.take_out().sys.contains(&Sys::Brightness(100)));
    u.app.settings.velocity = VelocityCurve::Linear;
    let title = "Velocity curve";
    let mut shown = |d| {
        turn(&mut u, title, d);
        value(&u, title)
    };
    let names = VelocityCurve::ALL.map(|c| c.name());
    assert_eq!(
        [1, 1, 1, 1, -1].map(&mut shown),
        [1, 2, 3, 0, 3].map(|n| names[n])
    );
}

#[test]
// TRLC-LINKS: REQ-FW-062, REQ-FW-259
fn every_line_of_the_menu_opens_the_page_it_names() {
    let mut u = Unit::new();
    u.app.open(Page::Menu);
    let mut titles: Vec<String> = lines(&u).into_iter().map(|l| l.0).collect();
    assert_eq!(titles.remove(0), "Volume", "it opens nothing");
    for t in &titles {
        u.app.open(Page::Menu);
        u.choose(t);
        assert_ne!(u.app.nav.page, Page::Menu);
        assert_eq!(u.app.nav.page.info().title, t);
        let up = [Page::Menu, Page::Home];
        assert!(up.contains(&u.app.nav.page.info().back), "{t}");
    }
    assert_eq!(titles.len(), 13);
}

#[test]
// TRLC-LINKS: REQ-FW-001, REQ-FW-007, REQ-FW-062
fn lists_begin_at_what_is_in_use() {
    let mut u = Unit::new();
    u.app.load_preset(9);
    u.app.select_snapshot(3);
    for (page, at) in [(Page::Presets, 9), (Page::Snapshots, 3)] {
        u.app.open(page);
        assert_eq!(u.app.nav.list, at);
        let rows = u.app.rows();
        let marked = rows.iter().enumerate().filter(|r| r.1.marked);
        assert!(marked.map(|r| r.0).eq([at]));
    }
    u.app.open(Page::Presets);
    assert_eq!(u.app.row().unwrap().value, "010");
    u.app.encoder(Enc::Joy, 2);
    u.press(Control::JoyPush);
    assert_eq!(u.app.preset_index, 11);
    u.app.open(Page::Snapshots);
    u.app.encoder(Enc::Joy, 99);
    assert_eq!(u.app.nav.list, SNAPSHOTS - 1);
    u.app.encoder(Enc::Joy, -99);
    assert_eq!(u.app.nav.list, 0);
}

/// The value a page's knob `k` shows.
// TRLC-LINKS: REQ-FW-259
fn shown(u: &Unit, k: usize) -> f32 {
    panel::ui(&u.app, u.app.nav.page).1[k]
}

/// Turn knob `k` of `page` far down and far up; what it shows.
// TRLC-LINKS: REQ-FW-061
fn ends(u: &mut Unit, page: Page, k: u8) -> [f32; 2] {
    u.app.open(page);
    [-9999, 9999].map(|d| {
        u.app.encoder(Enc::Knob(k), d);
        shown(u, k as usize)
    })
}

#[test]
// TRLC-LINKS: REQ-FW-061, REQ-FW-259, REQ-FW-004, REQ-FW-072
fn every_knob_of_the_units_pages_reaches_both_ends() {
    let mut u = Unit::new();
    let pages: [(Page, &[[f32; 2]]); 5] = [
        (
            Page::Mixer,
            &[
                [-60.0, 12.0],
                [-60.0, 12.0],
                [-60.0, 12.0],
                [-100.0, 100.0],
                [-100.0, 100.0],
                [-100.0, 100.0],
            ],
        ),
        (Page::Tempo, &[[30.0, 300.0], [0.0, 1.0], [0.0, 100.0]]),
        (Page::Keys, &[[-3.0, 3.0], [0.0, 3.0], [1.0, 24.0]]),
        (Page::Route, &[[0.0, 2.0], [0.0, 16.0]]),
        (Page::Sequencer, &[[30.0, 300.0], [0.0, 75.0]]),
    ];
    for (page, knobs) in pages {
        for (k, want) in (0..).zip(knobs) {
            assert_eq!(ends(&mut u, page, k), *want, "{page:?} knob {k}");
        }
    }
}

#[test]
// TRLC-LINKS: REQ-FW-061, REQ-FW-004, REQ-FW-002, REQ-FW-268
fn the_knobs_change_what_they_say() {
    let mut u = Unit::new();
    for (page, k) in [
        (Page::Mixer, 1),
        (Page::Mixer, 5),
        (Page::Keys, 0),
        (Page::Keys, 1),
        (Page::Keys, 2),
        (Page::Route, 0),
        (Page::Route, 1),
    ] {
        ends(&mut u, page, k);
    }
    let p = &u.app.preset;
    let mixer = p.mixer.map(|s| (s.level_db, s.pan));
    assert_eq!(mixer, [(0.0, 0.0), (12.0, 0.0), (0.0, 1.0)]);
    assert_eq!((p.keys.octave, p.keys.bend), (3, 24));
    assert_eq!(p.keys.velocity, VelocityCurve::ALL[3]);
    assert_eq!((p.source.plays, p.source.channel), (Some(DRUMS), 16));
}

#[test]
// TRLC-LINKS: REQ-FW-062, REQ-FW-004, REQ-FW-073
fn pushing_a_knob_mutes_a_part_or_turns_a_switch() {
    let mut u = Unit::new();
    u.app.open(Page::Mixer);
    u.press(Control::KnobPush(0));
    u.press(Control::KnobPush(5));
    let mute = |u: &Unit| u.app.preset.mixer.map(|s| s.mute);
    assert_eq!(mute(&u), [true, false, true]);
    u.press(Control::KnobPush(3));
    assert_eq!(mute(&u), [false, false, true]);
    u.app.open(Page::Tempo);
    let states = [1, 1, 0].map(|k| {
        u.press(Control::KnobPush(k));
        u.app.time.metronome
    });
    assert_eq!(states, [true, false, false]);
}

#[test]
// TRLC-LINKS: REQ-FW-062
fn another_class_begins_at_its_first_sound() {
    let mut u = Unit::new();
    u.app.open(Page::Picker);
    u.app.move_row(3);
    assert_eq!(u.app.nav.list, 3);
    u.app.turn_class(1);
    assert_eq!(u.app.nav.list, 0);
}
