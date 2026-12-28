// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
use super::*;
use crate::app::loader::Job;
use crate::files::Kind;
use crate::library::Use;

/// Store a preset with these guitar sounds as number `n`.
// TRLC-LINKS: REQ-FW-012
pub fn store(u: &mut Unit, n: u16, sounds: &[&Sample]) {
    u.app.load_preset(n);
    u.wait(10);
    for s in sounds {
        u.add(GUITAR, s);
    }
    u.app.save_preset(n);
    u.wait(10);
}

#[test]
// TRLC-LINKS: REQ-FW-001, REQ-FW-260
fn a_preset_plays_its_modules_after_a_restart() {
    let mut u = Unit::new();
    store(&mut u, 2, &[&samples::DRIVE]);
    u.app.nav.added = None;
    u.app.stopped(0);
    u.wait(10);
    u.start_dsps();
    let m = u.wait(10);
    assert!(count(&m, op::GRAPH_END) >= 2);
    assert_eq!(u.app.settings.last_preset, 2);
    assert!(u.app.open_at((GUITAR, 0)).is_some());
}

#[test]
// TRLC-LINKS: REQ-FW-263
fn a_sound_that_does_not_fit_is_refused_and_the_preset_plays_on() {
    let mut files = fixture::library();
    let mut heavy = fixture::module(&samples::REVERB);
    heavy.provenance.title = "Heavy".into();
    heavy.cycles = soundpack::limits::LARGE.cycles * 2 / 3;
    files.add(Kind::Module, &fixture::file(&heavy));
    let mut u = Unit::with(files);
    let heavy = Sample {
        name: "Heavy",
        ..samples::REVERB
    };
    u.add(GUITAR, &heavy);
    assert_eq!(u.message(), "");
    u.add(GUITAR, &heavy);
    assert_eq!(u.sounds()[0].len(), 2);
    u.add(GUITAR, &heavy);
    assert_eq!(u.sounds()[0].len(), 2);
    assert!(u.message().contains("remove a sound"), "{}", u.message());
}

#[test]
// TRLC-LINKS: REQ-FW-263, REQ-FW-271
fn a_preset_that_cannot_play_leaves_the_old_one() {
    let mut files = fixture::library();
    let whole = fixture::whole_unit(fixture::module(&samples::PIANO), "Grand");
    files.add(Kind::Module, &whole);
    let mut u = Unit::with(files);
    store(&mut u, 0, &[&samples::DRIVE]);
    let grand = Sample {
        name: "Grand",
        ..samples::PIANO
    };
    u.add(KEYS, &grand);
    assert!(u.message().starts_with("Grand uses the whole unit"));
    assert!(u.sounds()[1].is_empty());
    let mut p = u.app.preset.clone();
    let grand = u.app.library.items().iter().find(|i| i.title == "Grand");
    let open = crate::library::Open::read(grand.unwrap(), &mut u.files);
    p.insert((KEYS, 0), open.unwrap().block());
    u.app.store_preset(1, &p);
    u.app.load_preset(1);
    u.wait(100);
    assert_eq!((u.app.preset_index, u.app.settings.last_preset), (0, 0));
    assert_eq!(u.sounds()[0], [samples::DRIVE.name]);
}

#[test]
// TRLC-LINKS: REQ-FW-263, REQ-FW-090
fn a_preset_that_was_just_saved_is_the_one_to_go_back_to() {
    let mut files = fixture::library();
    let whole = fixture::whole_unit(fixture::module(&samples::PIANO), "Grand");
    files.add(Kind::Module, &whole);
    let mut u = Unit::with(files);
    u.add(GUITAR, &samples::DRIVE);
    u.wait(500);
    u.app.save_preset(4);
    let grand = u.app.library.items().iter().find(|i| i.title == "Grand");
    let open = crate::library::Open::read(grand.unwrap(), &mut u.files);
    let mut p = u.app.preset.clone();
    p.insert((KEYS, 0), open.unwrap().block());
    u.app.store_preset(1, &p);
    u.app.load_preset(1);
    u.wait(100);
    assert_eq!((u.app.preset_index, u.app.dirty), (4, false));
}

#[test]
// TRLC-LINKS: REQ-FW-256
fn a_missing_module_keeps_its_values_and_comes_back() {
    let mut u = Unit::new();
    store(&mut u, 0, &[&samples::DRIVE]);
    u.app.encoder(Enc::Knob(0), 5);
    let v = u.app.preset.values((GUITAR, 0));
    let all = core::mem::take(&mut u.files);
    u.app.rescan();
    u.wait(500);
    assert_eq!(u.app.use_at((GUITAR, 0)), Use::Missing);
    assert_eq!(u.app.preset.values((GUITAR, 0)), v);
    u.files = all;
    u.app.rescan();
    u.wait(5000);
    assert!(u.app.open_at((GUITAR, 0)).is_some());
    assert_eq!(u.app.preset.values((GUITAR, 0)), v);
}

#[test]
// TRLC-LINKS: REQ-FW-254, REQ-FW-256
fn a_deleted_sound_stops_and_is_shown_as_missing() {
    let mut u = Unit::new();
    store(&mut u, 0, &[&samples::DRIVE, &samples::GATE]);
    let id = u.app.preset.block((GUITAR, 0)).unwrap().module.id;
    u.app.delete_item(&id, &mut u.files).unwrap();
    u.wait(500);
    let uses = [0, 1].map(|i| u.app.use_at((GUITAR, i)) == Use::Missing);
    assert_eq!(uses, [true, false]);
    assert_eq!(plays(&u), [false, true]);
}

#[test]
// TRLC-LINKS: REQ-FW-092, REQ-FW-062
fn a_step_of_a_song_names_the_preset_that_it_loads() {
    let mut u = Unit::new();
    let presets = [7, 2, 11];
    for n in presets {
        u.app.load_preset(n);
        u.app.preset.name = alloc::format!("Mine {n}");
        u.app.save_preset(n);
    }
    let step = |preset| SongStep {
        label: "Verse".into(),
        preset,
        snapshot: 0,
    };
    u.app.songs[0].steps = presets.map(step).into();
    u.app.open(Page::Songs);
    u.press(Control::JoyPush);
    for (at, preset) in presets.into_iter().enumerate() {
        u.app.nav.list = at;
        u.press(Control::JoyPush);
        let row = u.app.rows().remove(at);
        let (named, number) = (row.detail, row.value);
        assert_eq!(named, u.app.preset.name, "step {at}");
        let loaded = u.app.preset_index;
        assert_eq!(
            (loaded, number),
            (preset, alloc::format!("{:03}", loaded + 1))
        );
    }
}

/// Whether each sound of the guitar is in the graph.
// TRLC-LINKS: REQ-FW-256
pub fn plays(u: &Unit) -> Vec<bool> {
    let blocks = &u.app.engine.now.route.parts[GUITAR as usize];
    blocks.iter().map(|b| !b.slots.is_empty()).collect()
}

#[test]
// TRLC-LINKS: REQ-FW-276
fn another_version_is_offered_for_a_missing_module() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::IRCAB);
    u.app.encoder(Enc::Knob(0), 5);
    let b = u.app.preset.block_mut((GUITAR, 0)).unwrap();
    assert_eq!(b.data.len(), 1, "the sound has a cabinet");
    b.stereo = true;
    let mut wanted = b.clone();
    b.module.id = [9; 16];
    u.press(Control::Action);
    u.choose("Use version 1.0.0");
    wanted.on = true;
    assert_eq!(u.app.use_at((GUITAR, 0)), Use::Ready);
    // values, cabinet and input are those of the version before
    assert_eq!(u.app.preset.block((GUITAR, 0)), Some(&wanted));
}

#[test]
// TRLC-LINKS: REQ-FW-264
fn the_next_preset_is_loaded_ahead() {
    let mut u = Unit::new();
    store(&mut u, 5, &[&samples::DRIVE]);
    store(&mut u, 6, &[&samples::REVERB]);
    u.app.load_preset(4);
    u.wait(10);
    u.app.load_preset(5);
    u.wait(10);
    let m = u.wait(400);
    assert_eq!(u.app.loader.guessed(), Some((6, true)));
    assert!(count(&m, op::RES_BEGIN) > 0);
    u.app.load_preset(6);
    let m = u.wait(10);
    assert_eq!(count(&m, op::RES_BEGIN), 0, "it is there already");
    assert!(count(&m, op::GRAPH_END) > 0);
}

#[test]
// TRLC-LINKS: REQ-FW-264
fn the_guess_follows_the_list_and_the_direction() {
    let mut u = Unit::new();
    u.app.load_preset(5);
    u.wait(300);
    assert_eq!(u.app.loader.guessed(), Some((6, true)));
    u.app.load_preset(4);
    u.wait(300);
    assert_eq!(u.app.loader.guessed(), Some((3, true)));
    u.press(Control::Preset);
    u.app.encoder(Enc::Joy, 5);
    u.wait(100);
    assert_eq!(u.app.loader.guessed(), Some((9, false)), "still turning");
    u.wait(200);
    assert_eq!(u.app.loader.guessed(), Some((9, true)));
}

#[test]
// TRLC-LINKS: REQ-FW-264, REQ-FW-092
fn in_a_song_the_next_step_is_loaded_ahead() {
    let mut u = Unit::new();
    u.app.songs[0].steps[1].preset = 17;
    u.app.open(Page::Songs);
    u.press(Control::JoyPush);
    u.wait(300);
    assert_eq!(u.app.loader.guessed(), Some((17, true)));
}

#[test]
// TRLC-LINKS: REQ-FW-266
fn a_module_that_stops_a_dsp_is_held_back() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.app.stopped(1);
    assert!(u.message().contains("starts again"), "{}", u.message());
    u.start_dsps();
    assert!(u.message().contains("held back"), "{}", u.message());
    u.wait(10);
    assert_eq!(u.app.use_at((GUITAR, 0)), Use::Held);
    assert_eq!(plays(&u), [false]);
    u.press(Control::Action);
    u.choose("Allow this sound");
    u.choose("Allow this sound");
    u.wait(500);
    assert_eq!(plays(&u), [true]);
}

#[test]
// TRLC-LINKS: REQ-FW-308
fn a_dsp_that_stays_down_leaves_the_sounds_of_the_other() {
    let mut u = Unit::new();
    u.add(KEYS, &samples::PIANO);
    u.wait(500);
    let piano = &u.app.engine.now.route.parts[KEYS as usize][0];
    assert!(piano.slots.iter().all(|s| s.0 == 1), "{piano:?}");
    u.app.stopped(0);
    u.app.not_started(0);
    assert!(!u.message().contains("no audio"), "{}", u.message());
    u.wait(10);
    u.app.engine.note_on(KEYS, 60, 1.0);
    let [_, sent] = u.wait(10);
    assert!(sent.iter().any(|m| m.op == op::NOTE_ON));
    assert_eq!(u.app.use_at((KEYS, 0)), Use::Ready, "not the suspect");
    u.app.not_started(1);
    assert!(u.message().contains("no audio"), "{}", u.message());
}

#[test]
// TRLC-LINKS: REQ-FW-266
fn a_module_that_does_not_play_is_not_suspected() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    let id = u.app.preset.parts[0][0].module.id;
    u.app.load_preset(1);
    u.wait(10);
    u.app.stopped(1);
    assert!(u.message().contains("starts again"), "{}", u.message());
    assert_eq!(u.app.library.usable(&id, &u.app.settings), Use::Ready);
}

#[test]
// TRLC-LINKS: REQ-FW-001
fn a_number_past_the_end_is_the_last_preset() {
    let mut u = Unit::new();
    u.app.load_preset(u16::MAX);
    assert_eq!(u.app.preset_index, PRESETS - 1);
}

#[test]
// TRLC-LINKS: REQ-FW-265
fn a_safe_start_plays_no_module() {
    let mut u = Unit::new();
    store(&mut u, 0, &[&samples::DRIVE]);
    u.app.library.safe_start = true;
    u.app.reload();
    u.wait(10);
    assert_eq!(u.app.use_at((GUITAR, 0)), Use::SafeStart);
    assert!(u.app.open_at((GUITAR, 0)).is_none());
    assert_eq!(u.sounds()[0], [samples::DRIVE.name]);
}

#[test]
// TRLC-LINKS: REQ-FW-132, REQ-FW-257
fn a_module_that_takes_too_long_is_shown_bypassed() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.wait(10);
    let (dsp, slot) = u.app.engine.now.route.nodes((GUITAR, 0)).unwrap().slots[0];
    u.fault((dsp, slot), 1);
    assert!(u.message().ends_with("took too long: bypassed"));
    assert_eq!(u.app.readings.faults, [(GUITAR, 0)]);
    assert_eq!(count(&u.wait(10), op::BYPASS), 1);
}

#[test]
// TRLC-LINKS: REQ-FW-269
fn loading_is_shown_only_when_it_takes_long() {
    let mut u = Unit::new();
    u.app.reload();
    u.app.service(&mut u.files);
    u.app.tick(u.app.now + 200_000);
    u.app.service(&mut u.files);
    assert!(!u.app.shows_loading());
    u.app.tick(u.app.now + 100_000);
    assert!(u.app.shows_loading());
    u.wait(20);
    assert!(!u.app.shows_loading());
}

/// Storage that refuses every write.
#[derive(Debug)]
struct Broken;
impl Persist for Broken {
    // TRLC-LINKS: REQ-FW-094
    fn load(&mut self, _: u16) -> Option<Vec<u8>> {
        None
    }
    // TRLC-LINKS: REQ-FW-094
    fn save(&mut self, _: u16, _: &[u8]) -> bool {
        false
    }
    // TRLC-LINKS: REQ-FW-094
    fn service(&mut self) -> bool {
        false
    }
}

#[test]
// TRLC-LINKS: REQ-FW-094, REQ-FW-090
fn a_failed_save_is_said_and_the_edit_stays() {
    let mut app = App::new(Box::new(Broken), 0);
    app.set_level(0, -3.0);
    app.save_preset(0);
    assert_eq!(app.message.as_ref().unwrap().0, "Save failed");
    assert!(app.dirty);
    app.message = None;
    app.service_storage();
    app.message.take().unwrap();
    app.service_storage();
    assert!(app.message.is_none(), "it is said once");
}

#[test]
// TRLC-LINKS: REQ-FW-097, REQ-FW-012
fn a_reset_deletes_presets_and_settings() {
    let mut u = Unit::new();
    store(&mut u, 3, &[&samples::DRIVE]);
    u.app.settings.brightness = 30;
    u.app.factory_reset();
    assert_eq!(u.app.settings.brightness, 100);
    assert!(u.app.names[3].is_empty() && !u.app.names[0].is_empty());
    assert!(u.app.preset_at(3).is_none() && u.app.preset_at(999).is_none());
}

#[test]
// TRLC-LINKS: REQ-FW-279
fn a_refused_sound_that_was_loaded_twice_still_gives_way() {
    let mut files = MemFiles::default();
    let whole = fixture::whole_unit(fixture::module(&samples::PIANO), "Grand");
    files.add(Kind::Module, &whole);
    let grand = Sample {
        name: "Grand",
        ..samples::PIANO
    };
    let mut u = Unit::with(files);
    u.add(KEYS, &grand);
    u.app.reload();
    u.wait(1000);
    let slot = u.app.engine.now.route.nodes((KEYS, 0)).unwrap().slots[0].1;
    let refusal = [u.app.engine.now.route.tag(slot), op::NODE_ADD as u32, 3];
    u.app.report(0, (msg::ACK, &refusal));
    u.wait(1000);
    assert!(u.sounds()[1].is_empty(), "the empty preset is back");
    assert!(!u.app.dirty, "it has no edits to lose");
}

#[test]
// TRLC-LINKS: REQ-FW-279
fn when_one_part_of_a_whole_unit_sound_is_refused_the_old_preset_plays_again() {
    for d in [0, 1] {
        let mut files = MemFiles::default();
        let whole = fixture::whole_unit(fixture::module(&samples::PIANO), "Grand");
        files.add(Kind::Module, &whole);
        files.add(
            Kind::Module,
            &fixture::file(&fixture::module(&samples::DRIVE)),
        );
        let mut u = Unit::with(files);
        store(&mut u, 0, &[&samples::DRIVE]);
        let mut p = Preset::empty("Grand");
        let grand = u.app.library.items().iter().find(|i| i.title == "Grand");
        let open = crate::library::Open::read(grand.unwrap(), &mut u.files);
        p.insert((KEYS, 0), open.unwrap().block());
        u.app.store_preset(1, &p);
        u.app.load_preset(1);
        u.wait(1000);
        let slot = u.app.engine.now.route.nodes((KEYS, 0)).unwrap().slots[d].1;
        let refusal = [u.app.engine.now.route.tag(slot), op::NODE_ADD as u32, 3];
        u.app.report(d, (msg::ACK, &refusal));
        assert_eq!(u.message(), "Grand could not be loaded");
        u.wait(100);
        assert_eq!(u.app.preset_index, 0, "refused by processor {}", d + 1);
        assert_eq!(u.sounds()[0], [samples::DRIVE.name]);
        assert!(u.app.engine.now.route.nodes((KEYS, 0)).is_none());
    }
}

#[test]
// TRLC-LINKS: REQ-FW-269
fn the_time_until_both_processors_play_is_known() {
    let mut u = Unit::new();
    store(&mut u, 0, &[&samples::DRIVE]);
    u.app.readings.load_time = None;
    u.app.load_preset(0);
    u.app.tick(u.app.now + 30_000);
    u.until_loaded();
    crate::bench::drain(&mut u.app.engine, &mut u.files);
    u.app.report(0, (msg::GRAPH_LIVE, &[0, 0]));
    assert_eq!(u.app.readings.load_time, None);
    u.app.tick(u.app.now + 10_000);
    u.app.report(1, (msg::GRAPH_LIVE, &[0, 0]));
    assert_eq!(u.app.readings.load_time, Some(40_000));
}

#[test]
// TRLC-LINKS: REQ-FW-256, REQ-FW-274, REQ-FW-007
fn another_sound_takes_over_nothing_of_the_old_one() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    let at = (GUITAR, 0);
    u.app.set_param(at, 0, 1.0);
    u.app.select_snapshot(1);
    u.app.set_param(at, 0, 0.25);
    let find = |i: &&crate::module::Item| i.title == samples::REVERB.name;
    let id = u.app.library.items().iter().find(find).unwrap().id;
    u.app.loader.jobs.push_back(Job::Place {
        id,
        at,
        replace: true,
    });
    u.wait(20);
    assert_eq!(u.sounds()[0], [samples::REVERB.name]);
    let fresh: Vec<f32> = u
        .app
        .open_at(at)
        .unwrap()
        .params
        .iter()
        .map(|p| p.default)
        .collect();
    for n in 0..SNAPSHOTS as u8 {
        u.app.select_snapshot(n);
        assert_eq!(u.app.preset.values(at), fresh, "snapshot {n}");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-001, REQ-FW-091
fn a_preset_that_was_just_loaded_is_not_edited() {
    let mut u = Unit::new();
    store(&mut u, 0, &[&samples::DRIVE]);
    store(&mut u, 1, &[&samples::GATE]);
    for load in [1, 0, 0] {
        u.app.set_param((GUITAR, 0), 0, 0.5);
        assert!(u.app.dirty);
        u.app.load_preset(load);
        assert!(!u.app.dirty, "at once");
        u.wait(50);
        assert!(!u.app.dirty, "when it plays");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-250
fn a_library_that_cannot_be_read_is_said() {
    let mut u = Unit::new();
    u.files.away = true;
    u.app.rescan();
    u.wait(1);
    assert_eq!(
        u.message(),
        "The library cannot be read: check the drive with a computer"
    );
}
