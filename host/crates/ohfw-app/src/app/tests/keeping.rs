// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! What SAVE keeps, what it refuses, and what comes up after power-off.
use super::loading::store;
use super::*;
use crate::app::store::{fits, TOO_LARGE};
use crate::preset::tests::block;

/// A preset with as much in it as the limits in the code allow, but for the values of its sounds: these have
/// `values` controls each.
// TRLC-LINKS: REQ-FW-456
fn largest(values: usize) -> Preset {
    let mut p = Preset::empty("The largest preset there");
    for (part, n) in (0u8..).zip(MAX_BLOCKS) {
        for i in 0..n as u8 {
            let mut b = block(part * 12 + i, values);
            b.module.name = alloc::format!("org.openhelix.modulation.long-{part}-{i:02}");
            assert!(p.insert((part, i), b));
        }
    }
    p.snapshot = 1;
    for k in 0..MAX_SNAP_VALUES / (SNAPSHOTS - 1) {
        let at = (GUITAR, (k % MAX_BLOCKS[0]) as u8);
        assert!(p.set_value(at, (k / MAX_BLOCKS[0]) as u8, 99.0));
    }
    let mut full = Pattern::empty(MAX_STEPS as u8);
    full.vel = [[100; MAX_STEPS]; LANES];
    p.drums.patterns = alloc::vec![full; MAX_PATTERNS];
    p.drums.chain = alloc::vec![0; MAX_SONG_CHAIN];
    p
}

#[test]
// TRLC-LINKS: REQ-FW-456
fn a_preset_that_is_too_large_is_told_at_the_change_and_at_save() {
    let mut u = Unit::new();
    let p = largest(12);
    assert!(!fits(&p));
    let few = Preset {
        drums: Preset::empty("").drums,
        ..p.clone()
    };
    assert!(fits(&few), "without the patterns it can be stored");
    u.app.use_preset(few);
    u.wait(500);
    u.app.message = None;
    // the player adds patterns until it is told
    let mut told = 0;
    while u.app.message.is_none() && told < MAX_PATTERNS * LANES * MAX_STEPS {
        let pattern = (told / (LANES * MAX_STEPS)) as u8;
        if told % (LANES * MAX_STEPS) == 0 {
            u.app.show_pattern(pattern);
            u.app.set_steps(MAX_STEPS as u8);
        }
        u.app.seq.lane = (told / MAX_STEPS % LANES) as u8;
        u.app.seq.step = (told % MAX_STEPS) as u8;
        u.app.toggle_step();
        u.app.service(&mut u.files);
        told += 1;
    }
    assert_eq!(u.message(), TOO_LARGE);
    assert!(!fits(&u.app.preset));
    assert!(u.app.playing().problems.contains(&TOO_LARGE.into()));
    u.app.message = None;
    u.app.save_preset(3);
    assert_eq!((u.message().as_str(), u.app.dirty), (TOO_LARGE, true));
    assert!(u.app.preset_at(3).is_none());
}

#[test]
// TRLC-LINKS: REQ-FW-456, REQ-FW-011
fn what_fits_comes_back_and_what_does_not_is_never_cut() {
    let mut u = Unit::new();
    for values in [4, 12, 24, 40] {
        let p = largest(values);
        let is_stored = u.app.store_preset(5, &p);
        assert_eq!(is_stored, fits(&p));
        if is_stored {
            assert_eq!(u.app.preset_at(5), Some(p));
        }
    }
}

#[test]
// TRLC-LINKS: REQ-FW-458
fn a_preset_saved_to_another_place_comes_up_after_power_off() {
    let mut u = Unit::new();
    store(&mut u, 2, &[&samples::DRIVE]);
    u.app.save_preset(9);
    u.app.read_store();
    assert_eq!(
        (u.app.preset_index, u.app.names[9].as_str()),
        (9, "New Preset")
    );
}

#[test]
// TRLC-LINKS: REQ-FW-464
fn a_reset_ends_the_song() {
    let mut u = Unit::new();
    u.app.start_song(0);
    u.app.factory_reset();
    assert_eq!(u.app.song, None);
    u.wait(100);
    u.press(Control::Fs(1));
    assert_eq!(u.app.preset_index, 0, "the first preset of the bank");
}

#[test]
// TRLC-LINKS: REQ-FW-453, REQ-FW-090
fn a_save_while_a_preset_loads_does_not_make_it_the_one_that_plays() {
    let mut files = fixture::library();
    let whole = fixture::whole_unit(fixture::module(&samples::PIANO), "Grand");
    files.add(crate::files::Kind::Module, &whole);
    let mut u = Unit::with(files);
    store(&mut u, 0, &[&samples::DRIVE]);
    let grand = u.app.library.items().iter().find(|i| i.title == "Grand");
    let open = crate::library::Open::read(grand.unwrap(), &mut u.files);
    let mut p = u.app.preset.clone();
    p.insert((KEYS, 0), open.unwrap().block());
    u.app.store_preset(1, &p);
    u.app.load_preset(1);
    u.app.save_preset(2);
    u.wait(500);
    assert_eq!((u.app.preset_index, u.sounds()[1].len()), (0, 0));
    assert_eq!(u.app.settings.last_preset, 0);
}

#[test]
// TRLC-LINKS: REQ-FW-465, REQ-FW-062
fn add_a_sound_that_is_cancelled_selects_what_was_selected() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.add(GUITAR, &samples::REVERB);
    let ways: [fn(&mut Unit); 2] = [|u| u.app.back(), |u| u.press(Control::Home)];
    for leave in ways {
        u.app.open(Page::Home);
        u.app.select((GUITAR, 0));
        u.app.add_sound();
        assert_eq!(u.app.nav.page, Page::Picker);
        leave(&mut u);
        assert_eq!((u.app.nav.page, u.app.nav.sel), (Page::Home, (GUITAR, 0)));
    }
}

#[test]
// TRLC-LINKS: REQ-FW-002, REQ-FW-062
fn the_keys_page_shows_what_the_preset_has() {
    let mut u = Unit::new();
    u.app.open(Page::Keys);
    u.app.preset.keys.velocity = crate::midi::VelocityCurve::Fixed(33);
    let shown = |u: &Unit, k: usize| panel::ui(&u.app, Page::Keys).1[k];
    assert_eq!(shown(&u, 1), 3.0, "fixed");
    (0..30).for_each(|_| u.app.encoder(Enc::Knob(2), -1));
    let p = u.app.preset.clone();
    u.app.store_preset(6, &p);
    assert_eq!(u.app.preset_at(6).unwrap().keys, p.keys);
    assert_eq!(shown(&u, 2), 1.0);
}
