// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
use super::*;
use crate::files::Kind;
use soundpack::limits;

#[test]
// TRLC-LINKS: REQ-FW-062, REQ-FW-255
fn a_sound_is_added_with_the_joystick() {
    let mut u = Unit::new();
    u.press(Control::JoyPush);
    assert_eq!(u.app.nav.page, Page::Picker);
    u.choose(samples::DRIVE.name);
    assert_eq!(u.app.nav.page, Page::Home);
    assert_eq!(u.sounds()[0], [samples::DRIVE.name]);
    assert_eq!(u.app.preset.fs[0], FsFunc::Block((GUITAR, 0)));
    assert!(u.app.dirty);
}

#[test]
// TRLC-LINKS: REQ-FW-062
fn the_picker_offers_what_fits_the_place() {
    let mut u = Unit::new();
    let classes = |u: &mut Unit, at| {
        u.app.open(Page::Home);
        u.app.select(at);
        u.app.add_sound();
        let mut c: Vec<u32> = u.app.rows().iter().map(|r| r.class).collect();
        c.sort();
        c.dedup();
        c
    };
    assert_eq!(classes(&mut u, (KEYS, 0)), [11]);
    assert_eq!(classes(&mut u, (DRUMS, 0)), [12]);
    let guitar = classes(&mut u, (GUITAR, 0));
    assert!(guitar.contains(&14) && !guitar.contains(&11) && !guitar.contains(&12));
    u.add(KEYS, &samples::PIANO);
    let effects = classes(&mut u, (KEYS, 0));
    assert!(effects.contains(&8) && !effects.contains(&11) && !effects.contains(&14));
}

#[test]
// TRLC-LINKS: REQ-FW-062
fn turning_a_knob_searches_by_class_and_by_letter() {
    let mut u = Unit::new();
    u.press(Control::JoyPush);
    let all = u.app.rows();
    u.app.encoder(Enc::Knob(1), 1);
    let first = |i: usize| all[i].title.chars().next();
    let at = u.app.nav.list;
    assert!(at > 0 && first(at) != first(0) && first(at - 1) == first(0));
    u.app.encoder(Enc::Knob(1), -1);
    assert_eq!(u.app.nav.list, 0);
    u.app.encoder(Enc::Knob(0), 1);
    let rows = u.app.rows();
    assert!(rows.len() < all.len() && rows.iter().all(|r| r.class == rows[0].class));
    u.app.encoder(Enc::Knob(0), -1);
    assert_eq!(u.app.rows().len(), all.len());
}

#[test]
// TRLC-LINKS: REQ-FW-061, REQ-FW-010
fn a_knob_turns_the_control_above_it() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.wait(10);
    let c = u.app.open_at((GUITAR, 0)).unwrap().ui.pages[0].items[0].clone();
    let before = u.app.preset.value((GUITAR, 0), c.p);
    u.app.encoder(Enc::Knob(0), -3);
    let after = u.app.preset.value((GUITAR, 0), c.p);
    assert_eq!(after, c.turn(before, -3));
    assert_ne!(after, before);
    assert_eq!(u.app.nav.touched, Some(0));
    assert_eq!(count(&u.wait(10), op::PARAM_SET), 1);
}

#[test]
// TRLC-LINKS: REQ-FW-061, REQ-FW-062
fn knobs_without_a_control_do_nothing() {
    let mut u = Unit::new();
    u.app.encoder(Enc::Knob(0), 1);
    u.press(Control::KnobPush(3));
    u.press(Control::Bypass);
    assert_eq!(u.app.preset.blocks().count(), 0);
    assert!(!u.app.dirty);
}

#[test]
// TRLC-LINKS: REQ-FW-274, REQ-FW-062
fn a_sound_is_moved_replaced_and_removed() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::GATE);
    u.add(GUITAR, &samples::DRIVE);
    u.press(Control::Action);
    u.choose("Move left");
    assert_eq!(u.sounds()[0], [samples::DRIVE.name, samples::GATE.name]);
    assert_eq!(u.app.preset.fs[0], FsFunc::Block((GUITAR, 1)));
    u.press(Control::Action);
    u.choose("Replace");
    u.choose(samples::CHORUS.name);
    assert_eq!(u.sounds()[0], [samples::CHORUS.name, samples::GATE.name]);
    u.press(Control::Action);
    u.choose("Remove");
    assert_eq!(u.sounds()[0], [samples::GATE.name]);
}

#[test]
// TRLC-LINKS: REQ-FW-062
fn an_instrument_stays_at_the_first_place() {
    let mut u = Unit::new();
    u.add(KEYS, &samples::PIANO);
    u.add(KEYS, &samples::CHORUS);
    u.add(KEYS, &samples::REVERB);
    let moves = |u: &mut Unit, i| {
        u.app.open(Page::Home);
        u.app.select((KEYS, i));
        u.press(Control::Action);
        let rows = u.app.rows().into_iter();
        let moves = rows.filter(|r| r.title.starts_with("Move"));
        moves.map(|r| r.title).collect::<Vec<_>>()
    };
    assert!(moves(&mut u, 0).is_empty());
    assert_eq!(moves(&mut u, 1), ["Move right"]);
    assert_eq!(moves(&mut u, 2), ["Move left"]);
}

#[test]
// TRLC-LINKS: REQ-FW-272
fn a_sounds_own_presets_set_its_controls() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.press(Control::Action);
    u.choose("Ready-made settings");
    u.choose("Loud");
    let params = u.app.open_at((GUITAR, 0)).unwrap().params.clone();
    let top: Vec<f32> = params.iter().map(|q| q.max).collect();
    assert!(top.len() > 1);
    assert_eq!(u.app.preset.values((GUITAR, 0)), top);
    assert_eq!(u.app.nav.page, Page::Edit);
}

#[test]
// TRLC-LINKS: REQ-FW-261
fn a_data_control_chooses_an_item_of_the_library() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::IRCAB);
    let ui = u.app.open_at((GUITAR, 0)).unwrap().ui.clone();
    let is_data = |i: &ohfw_screen::ui::Item| i.param.data_kind().is_some();
    let k = ui.pages[0].items.iter().position(is_data).unwrap();
    u.press(Control::KnobPush(k as u8));
    assert_eq!(u.app.nav.page, Page::Items);
    let titles: Vec<String> = u.app.rows().into_iter().map(|r| r.title).collect();
    assert_eq!(titles.len(), u.app.library.of(Kind::Ir).count());
    u.choose(&titles[1]);
    let p = ui.pages[0].items[k].p;
    let chosen = u.app.preset.block((GUITAR, 0)).unwrap().item(p).unwrap();
    assert_eq!(chosen.name, titles[1]);
    u.app.encoder(Enc::Knob(k as u8), -1);
    let chosen = u.app.preset.block((GUITAR, 0)).unwrap().item(p).unwrap();
    assert_eq!(chosen.name, titles[0]);
}

/// A unit that plays a sound with a data control, and the parameter of that control.
// TRLC-LINKS: REQ-FW-261
fn with_items() -> (Unit, u8) {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::IRCAB);
    u.wait(3_000);
    let params = &u.app.open_at((GUITAR, 0)).unwrap().params;
    let k = params.iter().position(|q| q.data_kind().is_some());
    (u, k.unwrap() as u8)
}

#[test]
// TRLC-LINKS: REQ-FW-305
fn an_item_is_never_chosen_in_the_graph_that_plays() {
    type Way = fn(&mut Unit, u8);
    let at = (GUITAR, 0);
    let ways: [(&str, Way); 4] = [
        ("pedal", |u, k| {
            u.app.preset.pedals[0].target = PedalTarget::Param((GUITAR, 0), k);
            u.app.pedal(0, 0.9);
        }),
        ("footswitch", |u, k| {
            u.app.preset.fs[0] = FsFunc::Hold((GUITAR, 0), k);
            u.app.switch(Control::Fs(0), SwEv::Press);
        }),
        ("snapshot", |u, k| {
            u.app.preset.snapshot = 1;
            u.app.preset.set_value((GUITAR, 0), k, 1.0);
            u.app.preset.snapshot = 0;
            u.app.select_snapshot(1);
        }),
        ("preset of the sound", |u, k| {
            u.app.set_param((GUITAR, 0), k, 1.0)
        }),
    ];
    for (name, way) in ways {
        let sent = |other: bool| {
            let (mut u, k) = with_items();
            assert!(u.app.open_at(at).unwrap().params.len() > 1);
            way(&mut u, if other { (k == 0) as u8 } else { k });
            count(&u.wait(20), op::PARAM_SET)
        };
        assert_eq!(sent(false), 0, "{name}");
        assert!(sent(true) > 0, "{name} moves other parameters");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-306, REQ-FW-305
fn turning_through_items_loads_the_one_it_stops_at() {
    let (mut u, _) = with_items();
    let graphs = |u: &mut Unit, ms| count(&u.wait(ms), op::GRAPH_BEGIN);
    for d in [1, 1, -1] {
        u.app.encoder(Enc::Knob(0), d);
        assert_eq!(graphs(&mut u, 380), 0);
    }
    assert_eq!(graphs(&mut u, 100), 2);
    u.app.encoder(Enc::Knob(0), 1);
    u.press(Control::KnobPush(0));
    assert_eq!(graphs(&mut u, 100), 2, "a push loads it at once");
    assert_ne!(u.app.nav.page, Page::Items);
    assert_eq!(graphs(&mut u, 1_000), 0);
    u.press(Control::KnobPush(0));
    assert_eq!(u.app.nav.page, Page::Items);
}

#[test]
// TRLC-LINKS: REQ-FW-305, REQ-FW-065
fn a_pedal_is_not_offered_for_an_item() {
    let (mut u, _) = with_items();
    u.app.encoder(Enc::Knob(0), 1);
    u.press(Control::Action);
    assert!(u.app.rows().iter().all(|r| !r.title.starts_with("Pedal")));
}

#[test]
// TRLC-LINKS: REQ-FW-288, REQ-FW-263
fn an_item_that_does_not_fit_leaves_the_one_in_use() {
    let room = limits::free(0).max(limits::free(1)) - limits::SOUND;
    let small = limits::model_cycles(&fixture::nano()).unwrap();
    let m = fixture::capture(&samples::IRCAB, room - small);
    let mut files = MemFiles::default();
    files.add(Kind::Module, &fixture::file(&m));
    files.add(
        Kind::Model,
        &fixture::model_of("A small one", fixture::nano()),
    );
    files.add(
        Kind::Model,
        &fixture::model_of("B large one", fixture::feather()),
    );
    let mut u = Unit::with(files);
    u.add(GUITAR, &samples::IRCAB);
    let chosen = |u: &Unit| {
        let b = u.app.preset.block((GUITAR, 0)).unwrap();
        b.item(0).map(|d| d.name.clone())
    };
    u.app.encoder(Enc::Knob(0), 1);
    u.wait(500);
    assert_eq!(chosen(&u).as_deref(), Some("A small one"));
    u.app.encoder(Enc::Knob(0), 1);
    let sent = u.wait(500);
    assert!(u.message().contains("processor time"), "{}", u.message());
    assert_eq!(chosen(&u).as_deref(), Some("A small one"));
    assert_eq!(count(&sent, op::GRAPH_BEGIN), 0, "it plays on");
}

#[test]
// TRLC-LINKS: REQ-FW-254
fn deleting_an_item_names_the_presets_that_use_it_first() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.press(Control::Save);
    u.app.open(Page::Library);
    u.choose(samples::DRIVE.name);
    let used = |u: &Unit| u.app.rows().iter().any(|r| r.detail == "First Preset");
    assert!(used(&u));
    u.choose("Delete");
    assert_eq!(u.app.rows()[1].detail, "1 preset will miss it");
    u.choose("Keep it");
    assert_eq!(u.app.nav.page, Page::Item);
    u.choose("Delete");
    u.choose("Delete it");
    let id = u.app.preset.block((GUITAR, 0)).unwrap().module.id;
    assert!(u.app.library.get(&id).is_none());
    assert_eq!(u.app.use_at((GUITAR, 0)), crate::library::Use::Missing);
}

#[test]
// TRLC-LINKS: REQ-FW-254
fn a_sound_of_the_edited_preset_is_in_use_before_it_is_saved() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.app.open(Page::Library);
    u.choose(samples::DRIVE.name);
    u.choose("Delete");
    assert_eq!(u.app.rows()[1].detail, "1 preset will miss it");
}

#[test]
// TRLC-LINKS: REQ-FW-254
fn an_item_stays_when_the_drive_refuses_to_delete_it() {
    let mut u = Unit::new();
    let n = u.app.library.items().len();
    u.app.open(Page::Library);
    u.choose(samples::DRIVE.name);
    u.choose("Delete");
    u.files.away = true;
    u.choose("Delete it");
    assert_eq!(u.app.library.items().len(), n);
    assert_eq!(u.message(), "Delete failed");
}

#[test]
// TRLC-LINKS: REQ-FW-280
fn the_library_shows_files_that_failed_with_the_reason() {
    let mut files = fixture::library();
    files.add(Kind::Module, b"not a sound");
    let mut u = Unit::with(files);
    u.app.open(Page::Library);
    let rows = u.app.rows();
    let bad = rows.last().unwrap();
    assert!(bad.detail.starts_with("Damaged file"), "{}", bad.detail);
    assert!(bad.push.is_none());
}

#[test]
// TRLC-LINKS: REQ-FW-253
fn an_unknown_signature_is_shown_and_allowed_by_the_player() {
    let mut files = MemFiles::default();
    let m = fixture::signed(fixture::module(&samples::DRIVE), 3);
    files.add(Kind::Module, &fixture::file(&m));
    let mut u = Unit::with(files);
    u.press(Control::JoyPush);
    u.choose(samples::DRIVE.name);
    assert_eq!(u.app.nav.page, Page::Allow);
    assert!(u.sounds()[0].is_empty());
    u.app.open(Page::Library);
    u.choose(samples::DRIVE.name);
    assert!(u.app.rows().iter().any(|r| r.detail.starts_with("Key ")));
    u.choose("Allow this sound");
    u.choose("Allow this sound");
    u.add(GUITAR, &samples::DRIVE);
    assert_eq!(u.sounds()[0].len(), 1);
}

#[test]
// TRLC-LINKS: REQ-FW-065
fn a_pedal_moves_the_control_that_was_touched() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.app.encoder(Enc::Knob(0), 1);
    u.press(Control::Action);
    u.choose("Pedal 1 moves");
    u.wait(10);
    let kept = u.app.preset.value((GUITAR, 0), 0);
    u.app.pedal(0, 1.0);
    u.app.pedal(0, 1.001);
    assert_eq!(count(&u.wait(10), op::PARAM_SET), 1);
    assert_eq!(u.app.preset.value((GUITAR, 0), 0), kept);
}

#[test]
// TRLC-LINKS: REQ-FW-062, REQ-FW-259
fn every_page_can_be_opened_moved_through_and_left() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.app.open(Page::Menu);
    for n in 0..u.app.rows().len() {
        u.app.open(Page::Menu);
        u.app.nav.list = n;
        u.press(Control::JoyPush);
        assert_eq!(u.app.nav.page == Page::Menu, n == 0, "line {n}");
        for c in [Control::JoyDown, Control::PageRight, Control::JoyUp] {
            u.press(c);
        }
        for k in 0..6 {
            u.app.encoder(Enc::Knob(k), 1);
        }
        u.press(Control::Home);
        assert_eq!(u.app.nav.page, Page::Home);
    }
}

#[test]
// TRLC-LINKS: REQ-FW-275, REQ-FW-134
fn the_size_of_a_sound_is_told_before_it_is_added() {
    use crate::app::chain::load_text;
    use crate::engine::place::share;
    use crate::module::Size;
    use soundpack::limits;
    let u = Unit::new();
    let of = |s: &Sample| {
        let mut m = u.app.library.modules().map(|(_, m)| m);
        m.find(|m| m.name == s.module).unwrap().clone()
    };
    let mut m = of(&samples::DRIVE);
    let room = limits::free(0).max(limits::free(1));
    assert_eq!((share(room), share(room / 2)), (1000, 500));
    for (cycles, text) in [
        (room / 40, "2.5 %"),
        (room / 4, "25 %"),
        (0, "Load unknown"),
    ] {
        m.cycles = cycles;
        assert_eq!(load_text(&m), text);
    }
    m.size = Size::Large;
    assert_eq!(load_text(&m), "Own processor");
    m.size = Size::Unit;
    assert_eq!(load_text(&m), "Whole unit");
}

#[test]
// TRLC-LINKS: REQ-FW-062, REQ-FW-258
fn pushing_a_knob_flips_steps_or_holds_its_control() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.app.select((GUITAR, 0));
    u.app.open(Page::Edit);
    let value = |u: &Unit, k: usize| {
        let ui = &u.app.open_at((GUITAR, 0)).unwrap().ui;
        let c = &ui.pages[u.app.nav.page_no].items[k];
        u.app.shown_values((GUITAR, 0))[c.p as usize]
    };
    let mut push = |k: u8| {
        u.press(Control::KnobPush(k));
        value(&u, k as usize)
    };
    assert_eq!([5, 5].map(&mut push), [0.0, 1.0], "the switch flips");
    let menu = [3; 6].map(&mut push);
    assert_eq!(menu, [1.0, 2.0, 3.0, 4.0, 5.0, 0.0], "the list goes round");
    let old = value(&u, 0);
    u.press(Control::KnobPush(0));
    assert_eq!(value(&u, 0), old, "a knob has nothing to push");
    u.app.nav.page_no = 1;
    u.app.switch(Control::KnobPush(2), SwEv::Press);
    assert_eq!(value(&u, 2), 1.0);
    u.app.switch(Control::KnobPush(2), SwEv::Release);
    assert_eq!(value(&u, 2), 0.0);
}

#[test]
// TRLC-LINKS: REQ-FW-062, REQ-FW-356
fn a_button_is_let_go_when_the_panel_starts_again() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.wait(500);
    u.app.select((GUITAR, 0));
    u.app.nav.page_no = 1;
    let p = u.app.open_at((GUITAR, 0)).unwrap().ui.pages[1].items[2].p;
    let value = |u: &Unit| u.app.shown_values((GUITAR, 0))[p as usize];
    u.app.switch(Control::KnobPush(2), SwEv::Press);
    assert_eq!(value(&u), 1.0);
    u.app.panel_started();
    assert_eq!(value(&u), 0.0);
    // the late message changes nothing
    u.app.switch(Control::KnobPush(2), SwEv::Release);
    assert_eq!(value(&u), 0.0);
}

#[test]
// TRLC-LINKS: REQ-FW-062
fn another_sound_is_shown_from_its_first_page() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.add(GUITAR, &samples::GATE);
    u.app.nav.page_no = 1;
    u.app.select(u.app.nav.sel);
    assert_eq!(u.app.nav.page_no, 1, "the same sound");
    u.app.move_sel(-1);
    assert_eq!(u.app.nav.page_no, 0);
}

#[test]
// TRLC-LINKS: REQ-FW-062
fn a_push_goes_to_the_sound_and_back() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.app.open(Page::Home);
    let mut push = || {
        u.press(Control::JoyPush);
        u.app.nav.page
    };
    assert_eq!([push(), push()], [Page::Edit, Page::Home]);
}

#[test]
// TRLC-LINKS: REQ-FW-274, REQ-FW-061
fn the_sound_behind_a_removed_one_shows_its_first_page() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.add(GUITAR, &samples::GATE);
    u.app.select((GUITAR, 0));
    u.app.nav.page_no = 1;
    u.app.remove_block(0);
    assert_eq!((u.app.nav.sel, u.app.nav.page_no), ((GUITAR, 0), 0));
}

#[test]
// TRLC-LINKS: REQ-FW-291
fn a_sound_that_makes_the_signal_mono_says_so() {
    let mut u = Unit::new();
    for s in [&samples::CAB, &samples::CHORUS, &samples::IRCAB] {
        u.add(GUITAR, s);
    }
    u.wait(500);
    let mixed = |u: &Unit| [0, 1, 2].map(|i| u.app.is_mixed((GUITAR, i)));
    let stereo = |u: &Unit, i: u8| u.app.open_at((GUITAR, i)).unwrap().module.n_out == 2;
    assert_eq!(mixed(&u), [false, stereo(&u, 0), true]);
    let told = |u: &mut Unit, i: u8| {
        u.app.open(Page::Home);
        u.app.select((GUITAR, i));
        u.press(Control::Action);
        u.app.rows().iter().any(|r| r.title == "Mono input")
    };
    assert!(told(&mut u, 2) && !told(&mut u, 0));
    u.app.select((GUITAR, 2));
    for (page, text) in [(Page::Home, "mono"), (Page::Edit, "stays stereo after it")] {
        u.app.open(page);
        let mut l = ohfw_screen::List::default();
        crate::ui::draw(&mut l, &u.app);
        assert!(l.shows(text), "{text}");
    }
}

/// A chorus and an amplifier with one input and output that takes `cycles` after it.
// TRLC-LINKS: REQ-FW-299
fn amplifier_after_chorus(cycles: u32) -> Unit {
    let amp = Sample {
        name: "Mono Amp",
        module: "org.test.mono",
        io: (1, 1),
        cycles,
        ..samples::AMP
    };
    let mut files = fixture::library();
    files.add(Kind::Module, &fixture::file(&fixture::module(&amp)));
    let mut u = Unit::with(files);
    u.add(GUITAR, &samples::CHORUS);
    u.add(GUITAR, &amp);
    u.wait(500);
    u
}

/// Push the line of the selected sound's menu that begins with "Input"; what it said.
// TRLC-LINKS: REQ-FW-299
fn choose_input(u: &mut Unit) -> Option<(String, String)> {
    u.app.open(Page::Home);
    u.press(Control::Action);
    let rows = u.app.rows();
    let n = rows.iter().position(|r| r.title.starts_with("Input: "))?;
    let title = rows[n].title.clone();
    u.choose(&title);
    u.wait(500);
    Some((title, rows[n].detail.clone()))
}

#[test]
// TRLC-LINKS: REQ-FW-299
fn the_player_chooses_both_sides_of_an_amplifier() {
    let mut u = amplifier_after_chorus(30_000);
    let at = (GUITAR, 1);
    assert!(u.app.is_mixed(at));
    let (title, detail) = choose_input(&mut u).unwrap();
    assert_eq!(title, "Input: Mono");
    assert!(detail.starts_with("Stereo (runs twice): 1"), "{detail}");
    assert!(u.app.preset.block(at).unwrap().stereo && !u.app.is_mixed(at));
    let (title, detail) = choose_input(&mut u).unwrap();
    assert_eq!(title, "Input: Stereo (runs twice)");
    assert!(detail.ends_with("% less of a processor"), "{detail}");
    assert!(u.app.is_mixed(at));
}

#[test]
// TRLC-LINKS: REQ-FW-299
fn the_choice_stays_without_a_stereo_signal_and_is_not_offered() {
    let mut u = amplifier_after_chorus(30_000);
    choose_input(&mut u).unwrap();
    u.app.select((GUITAR, 0));
    assert_eq!(choose_input(&mut u), None, "a stereo sound has none");
    u.app.select((GUITAR, 0));
    u.app.remove_block(0);
    u.wait(500);
    assert!(u.app.preset.block((GUITAR, 0)).unwrap().stereo);
    assert_eq!(choose_input(&mut u), None);
}

#[test]
// TRLC-LINKS: REQ-FW-299, REQ-FW-263
fn both_sides_are_refused_where_they_do_not_fit() {
    let mut u = amplifier_after_chorus(limits::free(1) * 6 / 10);
    assert_eq!(u.message(), "");
    choose_input(&mut u).unwrap();
    assert!(
        u.message().contains("Too much processor time"),
        "{}",
        u.message()
    );
    let at = (GUITAR, 1);
    assert!(!u.app.preset.block(at).unwrap().stereo && u.app.is_mixed(at));
}

#[test]
// TRLC-LINKS: REQ-FW-060
fn a_footswitch_that_is_given_changes_the_preset() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    let block = FsFunc::Block((GUITAR, 0));
    assert_eq!(u.app.preset.fs[0], block);
    for given in [FsFunc::None, block] {
        u.app.save_preset(0);
        u.wait(10);
        assert!(!u.app.dirty);
        u.app.open(Page::Assign);
        u.app.nav.list = 0;
        u.press(Control::JoyPush);
        assert_eq!((u.app.preset.fs[0], u.app.dirty), (given, true));
    }
}

#[test]
// TRLC-LINKS: REQ-FW-255, REQ-FW-256
fn a_sound_to_replace_that_is_gone_is_not_replaced() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.wait(500);
    u.app.open(Page::Home);
    u.press(Control::Action);
    u.choose("Replace");
    // the preset changes under the list, as over MIDI
    u.app.preset.parts[GUITAR as usize].clear();
    u.choose(samples::CHORUS.name);
    assert_eq!(u.message(), "No room for another sound here");
    assert_eq!(u.sounds()[GUITAR as usize], [""; 0]);
}

#[test]
// TRLC-LINKS: REQ-FW-065, REQ-FW-062
fn a_pedal_is_offered_for_the_control_touched_last_only() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    let offered = |u: &mut Unit| {
        u.press(Control::Action);
        let found = u.app.rows().iter().any(|r| r.title.starts_with("Pedal 1"));
        u.app.open(Page::Home);
        found
    };
    assert!(!offered(&mut u));
    u.app.open(Page::Edit);
    u.app.encoder(Enc::Knob(0), 1);
    assert!(offered(&mut u));
    u.app.nav.touched = None;
    assert!(!offered(&mut u), "touched on an earlier visit");
}

#[test]
// TRLC-LINKS: REQ-FW-062, REQ-FW-090
fn a_button_that_was_held_is_off_again_wherever_it_is_let_go() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::REVERB);
    u.add(GUITAR, &samples::DRIVE);
    u.app.save_preset(3);
    let at = (GUITAR, 0);
    let freeze = |u: &Unit| u.app.shown_values(at)[5];
    let was = u.app.preset.clone();
    for away in [Control::JoyRight, Control::Menu] {
        u.app.select(at);
        u.app.switch(Control::KnobPush(5), SwEv::Press);
        assert_eq!((freeze(&u), u.app.dirty), (1.0, false));
        assert_eq!(u.app.preset, was);
        u.press(away);
        u.wait(100);
        u.app.switch(Control::KnobPush(5), SwEv::Release);
        assert_eq!((freeze(&u), u.app.dirty), (0.0, false));
        assert_eq!(count(&u.wait(100), op::PARAM_SET), 1);
        u.app.open(Page::Home);
    }
}

#[test]
// TRLC-LINKS: REQ-FW-062, REQ-FW-001
fn a_button_that_was_held_leaves_the_next_preset_alone() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::REVERB);
    u.app.select((GUITAR, 0));
    u.app.switch(Control::KnobPush(5), SwEv::Press);
    u.wait(10);
    u.app.load_preset(1);
    let sent = u.wait(500);
    let before = |m: &&DspMsg| m.op != op::GRAPH_BEGIN;
    let old = sent.iter().flat_map(|m| m.iter().take_while(before));
    let off = old.filter(|m| m.op == op::PARAM_SET);
    let off: Vec<_> = off.map(|m| m.operands[1..3].to_vec()).collect();
    assert_eq!(off, [[5, 0]], "off in the graph that may play on");
    u.app.switch(Control::KnobPush(5), SwEv::Release);
    assert_eq!(count(&u.wait(100), op::PARAM_SET), 0);
}

#[test]
// TRLC-LINKS: REQ-FW-455
fn a_button_that_is_held_over_a_change_of_the_snapshot_stays_in_none() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::REVERB);
    let at = (GUITAR, 0);
    u.app.select(at);
    u.app.toggle_block(at);
    u.app.select_snapshot(1);
    u.app.toggle_block(at);
    u.wait(10);
    u.app.switch(Control::KnobPush(5), SwEv::Press);
    u.app.select_snapshot(0);
    u.app.switch(Control::KnobPush(5), SwEv::Release);
    let last = u.wait(10).concat().into_iter().rev();
    let last = last
        .into_iter()
        .find(|m| m.op == op::PARAM_SET && m.operands[1] == 5);
    assert_eq!(f32::from_bits(last.unwrap().operands[2]), 0.0);
    for n in [0, 1] {
        u.app.select_snapshot(n);
        assert_eq!(u.app.preset.value(at, 5), 0.0, "snapshot {n}");
    }
}
