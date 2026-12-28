// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! What a file from a stranger can do on the unit, and what it cannot.
use super::loading::plays;
use super::*;
use crate::format::Settings;
use crate::library::Use;
use crate::module::Signer;

/// How often each DSP is started again within `ms`.
// TRLC-LINKS: REQ-FW-410
fn starts(u: &mut Unit, ms: u64) -> [usize; 2] {
    let sent = u.wait(ms);
    sent.map(|m| m.iter().filter(|m| m.op == op::HELLO).count())
}

// TRLC-LINKS: REQ-FW-410
fn id_of(u: &Unit, title: &str) -> ItemId {
    let mut items = u.app.library.items().iter();
    items.find(|i| i.title == title).unwrap().id
}

/// A unit with a sound that has both DSPs.
// TRLC-LINKS: REQ-FW-410
fn with_whole_unit() -> Unit {
    let mut files = fixture::library();
    let m = fixture::module(&samples::REVERB);
    files.add(crate::files::Kind::Module, &fixture::whole_unit(m, "Both"));
    let mut u = Unit::with(files);
    u.press(Control::JoyPush);
    u.choose("Both");
    u.until_loaded();
    u.wait(20);
    assert_eq!(plays(&u), [true]);
    u
}

#[test]
// TRLC-LINKS: REQ-FW-410
fn a_deleted_sound_leaves_no_dsp_that_has_run_it() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.wait(20);
    let dsp = u.app.engine.now.route.nodes((GUITAR, 0)).unwrap().slots[0].0;
    // it does not have to play any more
    u.app.load_preset(5);
    assert_eq!(starts(&mut u, 500), [0, 0], "another preset");
    let id = id_of(&u, samples::DRIVE.name);
    u.app.delete_item(&id, &mut u.files).unwrap();
    let mut once = [0, 0];
    once[dsp] = 1;
    assert_eq!(starts(&mut u, 500), once);
    u.add(GUITAR, &samples::GATE);
    assert_eq!(starts(&mut u, 500), [0, 0]);
    assert_eq!(plays(&u), [true], "the unit goes on");
}

#[test]
// TRLC-LINKS: REQ-FW-410
fn a_deleted_impulse_response_starts_nothing_again() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.wait(20);
    let id = id_of(&u, "Bright 2x12");
    u.app.delete_item(&id, &mut u.files).unwrap();
    assert_eq!(starts(&mut u, 500), [0, 0]);
}

#[test]
// TRLC-LINKS: REQ-FW-410, REQ-FW-266
fn a_sound_held_back_leaves_neither_dsp_as_it_was() {
    let mut u = with_whole_unit();
    u.app.stopped(0);
    u.app.report(0, (msg::HELLO, &[0; 8]));
    assert_eq!(u.message(), "Both stopped the engine: held back");
    assert_eq!(starts(&mut u, 500)[1], 1, "the other one ran it too");
    assert_eq!(u.app.settings.held.len(), 1, "no other sound is suspected");
    assert_eq!(starts(&mut u, 500), [0, 0]);
}

#[test]
// TRLC-LINKS: REQ-FW-410, REQ-FW-250
fn a_sound_that_the_computer_deleted_is_noticed_when_the_drive_is_back() {
    let mut u = with_whole_unit();
    let file = u.app.library.get(&id_of(&u, "Both")).unwrap().file.clone();
    u.app.library.clear();
    assert_eq!(starts(&mut u, 500), [0, 0], "it plays on meanwhile");
    u.app.rescan();
    assert_eq!(starts(&mut u, 500), [0, 0], "the sound is still there");
    u.app.library.clear();
    u.files.files.retain(|(f, _)| f.name != file.name);
    u.app.rescan();
    assert_eq!(starts(&mut u, 500), [1, 1]);
}

#[test]
// TRLC-LINKS: REQ-FW-410, REQ-FW-301
fn after_three_stops_the_dsp_that_went_on_starts_again_too() {
    let mut u = with_whole_unit();
    // one stop with another preset, so that not this preset alone is the suspect
    let p = u.app.preset.clone();
    let others = [Preset::empty("Other"), p.clone(), p];
    for p in others {
        u.app.use_preset(p);
        u.until_loaded();
        u.app.nav.added = None;
        u.wait(2_000);
        u.app.stopped(0);
        u.app.report(0, (msg::HELLO, &[0; 8]));
        u.wait(10);
    }
    assert!(u.app.library.safe_start);
    u.wait(50);
    assert!(u.app.engine.has_run(1).is_empty(), "a new start");
}

/// A drive sound: title, name of its module, version, and the seed of its maker's key (0: not signed).
#[derive(Clone, Copy)]
struct Made(&'static str, &'static str, &'static str, u8);

/// The sound that most tests here begin with.
const FIRST: Made = Made("Growl", "org.one.growl", "1.0.0", 0);

impl Made {
    // TRLC-LINKS: REQ-FW-413, REQ-FW-414
    fn file(self) -> Vec<u8> {
        let Made(title, module, version, seed) = self;
        let mut m = fixture::module(&samples::DRIVE);
        m.provenance.title = title.into();
        m.presets = None;
        m.meta.set("module", module);
        m.meta.set("version", version);
        let m = if seed > 0 {
            fixture::signed(m, seed)
        } else {
            m
        };
        fixture::file(&m)
    }
}

/// A unit with these sounds, none of which was allowed.
// TRLC-LINKS: REQ-FW-413, REQ-FW-414
fn with(sounds: &[Made]) -> Unit {
    let mut files = MemFiles::default();
    for s in sounds {
        files.add(crate::files::Kind::Module, &s.file());
    }
    let mut u = Unit::with(files);
    u.app.settings.allowed.clear();
    u.app.reload();
    u.wait(20);
    u
}

/// What the unit says of its sounds, in the order of the library.
// TRLC-LINKS: REQ-FW-413, REQ-FW-414
fn uses(u: &Unit) -> Vec<Use> {
    let modules = u.app.library.modules();
    let used = modules.map(|(i, _)| u.app.library.usable(&i.id, &u.app.settings));
    used.collect()
}

/// Lines of the list that is open.
// TRLC-LINKS: REQ-FW-415, REQ-FW-418
fn lines(u: &Unit) -> Vec<String> {
    u.app.rows().into_iter().map(|r| r.title).collect()
}

/// The user chooses the sound in the picker and answers.
// TRLC-LINKS: REQ-FW-414, REQ-FW-415
fn pick(u: &mut Unit, title: &str, answer: &str) {
    u.app.open(Page::Home);
    u.app.select((GUITAR, 0));
    u.press(Control::JoyPush);
    u.choose(title);
    assert_eq!(u.app.nav.page, Page::Allow);
    u.choose(answer);
    u.wait(50);
}

#[test]
// TRLC-LINKS: REQ-FW-414, REQ-FW-415
fn a_sound_without_a_signature_plays_when_the_user_allows_it() {
    let mut u = with(&[FIRST, Made("Purr", "org.one.purr", "1.0.0", 0)]);
    assert_eq!(uses(&u), [Use::Unsigned; 2]);
    pick(&mut u, "Growl", "Keep it off");
    assert_eq!(
        u.app.nav.page,
        Page::Picker,
        "back where the question came from"
    );
    assert!(plays(&u).is_empty());
    pick(&mut u, "Growl", "Allow this sound");
    assert_eq!(plays(&u), [true]);
    assert_eq!(uses(&u), [Use::Ready, Use::Unsigned]);
}

#[test]
// TRLC-LINKS: REQ-FW-414
fn a_preset_plays_no_sound_that_was_not_allowed() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.app.settings.allowed.clear();
    u.app.reload();
    u.wait(1_000);
    assert_eq!(plays(&u), [false]);
    u.press(Control::Action);
    u.choose("Allow this sound");
    u.choose("Allow this sound");
    u.wait(50);
    assert_eq!(plays(&u), [true]);
}

#[test]
// TRLC-LINKS: REQ-FW-415
fn every_way_to_allow_a_sound_says_what_a_sound_is() {
    let mut u = with(&[Made("Growl", "org.one.growl", "1.0.0", 1)]);
    let says = |u: &Unit| {
        assert_eq!(u.app.nav.page, Page::Allow);
        let rows = u.app.rows();
        let program = rows.iter().find(|r| r.title == "A sound is a program");
        let detail = program.map(|r| r.detail.clone()).unwrap();
        assert_eq!(detail, "It can do anything on this unit, also be very loud");
    };
    u.press(Control::JoyPush);
    u.choose("Growl");
    says(&u);
    let all = [
        "Growl",
        "A sound is a program",
        "Keep it off",
        "Allow this sound",
        "Allow all sounds of its maker",
    ];
    assert_eq!(lines(&u), all);
    u.app.open(Page::Library);
    u.choose("Growl");
    u.choose("Allow this sound");
    says(&u);
    u.choose("Keep it off");
    assert_eq!(u.app.nav.page, Page::Item);
    pick(&mut u, "Growl", "Allow this sound");
    u.app.settings = Settings::default();
    u.app.reload();
    u.press(Control::Action);
    u.choose("Allow this sound");
    says(&u);
}

#[test]
// TRLC-LINKS: REQ-FW-415, REQ-FW-253
fn a_maker_is_trusted_only_by_a_choice_of_its_own() {
    let sounds = ["Growl", "Purr"].map(|t| Made(t, "org.one.growl", "1.0.0", 1));
    let mut u = with(&sounds);
    pick(&mut u, "Growl", "Allow this sound");
    assert_eq!(uses(&u), [Use::Ready, Use::UnknownKey]);
    let mut u = with(&sounds);
    pick(&mut u, "Growl", "Allow all sounds of its maker");
    assert_eq!(uses(&u), [Use::Ready; 2]);
    assert_eq!(plays(&u), [true]);
}

/// The first sound of the library is held back.
// TRLC-LINKS: REQ-FW-413, REQ-FW-417
fn hold_first(u: &mut Unit) -> ItemId {
    let first = u.app.library.items()[0].as_held();
    u.app.settings.hold(first);
    first.id
}

#[test]
// TRLC-LINKS: REQ-FW-413
fn a_changed_file_of_a_sound_held_back_asks_too() {
    let held = Made("Growl", "org.one.growl", "1.0.0", 1);
    let others = [
        (Made("Growl", "org.two.other", "1.0.0", 1), Use::Namesake),
        (Made("GR-OWL ", "org.two.other", "1.0.0", 1), Use::Namesake),
        (Made("Howl", "org.one.growl", "1.0.1", 1), Use::Namesake),
        (Made("Howl", "org.one.growl", "1.0.1", 0), Use::Namesake),
        (Made("Howl", "org.one.howl", "1.0.0", 1), Use::Ready),
    ];
    for (other, want) in others {
        let mut u = with(&[held]);
        u.app.settings.allow_key(key_of(&u, 0));
        hold_first(&mut u);
        let mut files = MemFiles::default();
        files.add(crate::files::Kind::Module, &other.file());
        u.files = files;
        u.app.rescan();
        u.wait(100);
        assert_eq!(uses(&u), [want], "{} {}", other.0, other.1);
        // allowed by itself it plays, and the one that is held back stays so
        let id = u.app.library.items()[0].id;
        u.app.permit(&[id]);
        assert_eq!(uses(&u), [Use::Ready]);
        assert_eq!(u.app.settings.held.len(), 1);
    }
}

// TRLC-LINKS: REQ-FW-413, REQ-FW-418
fn key_of(u: &Unit, n: usize) -> [u8; 32] {
    let m = u.app.library.items()[n].module().unwrap();
    m.signer.key().unwrap()
}

#[test]
// TRLC-LINKS: REQ-FW-413, REQ-FW-415
fn the_question_names_a_maker_whose_sound_was_held_back() {
    let warning = "Another sound of this maker was held back";
    for (seed, warns) in [(1, true), (2, false), (0, false)] {
        let mut u = with(&[
            Made("Growl", "org.one.growl", "1.0.0", 1),
            Made("Purr", "org.one.purr", "1.0.0", seed),
        ]);
        hold_first(&mut u);
        u.app.open(Page::Library);
        u.choose("Purr");
        u.choose("Allow this sound");
        assert_eq!(lines(&u).contains(&warning.into()), warns, "{seed}");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-417, REQ-FW-266
fn a_sound_allowed_again_does_not_bring_its_maker() {
    type Allow = fn(&mut Unit, ItemId);
    let ways: [Allow; 2] = [
        |u, id| assert!(u.app.permit(&[id])),
        |u, _| pick(u, "Growl", "Allow this sound"),
    ];
    for allow in ways {
        let mut u = with(&[
            Made("Growl", "org.one.growl", "1.0.0", 1),
            Made("Purr", "org.one.purr", "1.0.0", 1),
        ]);
        let id = hold_first(&mut u);
        assert_eq!(uses(&u), [Use::Held, Use::UnknownKey]);
        allow(&mut u, id);
        assert_eq!(uses(&u), [Use::Ready, Use::UnknownKey]);
        assert!(u.app.settings.keys.is_empty() && u.app.settings.held.is_empty());
    }
}

#[test]
// TRLC-LINKS: REQ-FW-418, REQ-FW-410
fn trusted_makers_are_forgotten_and_nothing_else() {
    let mut u = with(&[
        Made("Growl", "org.one.growl", "1.0.0", 1),
        Made("Howl", "org.one.howl", "1.0.0", 2),
        Made("Purr", "org.one.purr", "1.0.0", 0),
    ]);
    u.app.settings.brightness = 35;
    pick(&mut u, "Purr", "Allow this sound");
    for (place, title) in [(1, "Howl"), (2, "Growl")] {
        u.app.select((GUITAR, place));
        u.press(Control::JoyPush);
        u.choose(title);
        u.choose("Allow all sounds of its maker");
        u.wait(50);
    }
    assert_eq!(uses(&u), [Use::Ready; 3]);
    assert_eq!(plays(&u), [true; 3], "{}", u.message());
    let mut want = u.app.settings.clone();
    u.app.open(Page::Settings);
    u.choose("Trusted makers");
    assert_eq!(lines(&u).len(), 4);
    u.choose(&Signer::Key(key_of(&u, 1)).text());
    want.keys.remove(0);
    assert_eq!(u.app.settings, want);
    assert_eq!(uses(&u), [Use::Ready, Use::UnknownKey, Use::Ready]);
    u.wait(1_000);
    assert_eq!(plays(&u), [true, false, true], "{}", u.message());
    let growl = id_of(&u, "Growl");
    let ran = |u: &Unit| [0, 1].map(|dsp| u.app.engine.has_run(dsp).contains(&growl));
    assert_ne!(ran(&u), [false; 2]);
    u.choose("Trust no maker");
    want.keys.clear();
    assert_eq!(u.app.settings, want);
    assert_eq!(uses(&u), [Use::UnknownKey, Use::UnknownKey, Use::Ready]);
    u.wait(1_000);
    assert_eq!(ran(&u), [false; 2], "a new start");
    u.choose("Forget the allowed sounds");
    want.allowed.clear();
    assert_eq!(u.app.settings, want);
    assert!(lines(&u).is_empty());
}

#[test]
// TRLC-LINKS: REQ-FW-415, REQ-FW-414, REQ-FW-413
fn one_yes_with_their_number_allows_all_sounds_that_wait() {
    let mut u = with(&[
        Made("Growl", "org.one.growl", "1.0.0", 0),
        Made("Howl", "org.one.howl", "1.0.0", 1),
        Made("Purr", "org.one.purr", "1.0.0", 0),
        Made("Yelp", "org.one.yelp", "1.0.0", 0),
    ]);
    hold_first(&mut u);
    u.app.open(Page::Library);
    u.choose("3 sounds wait for you");
    let all = [
        "3 sounds wait",
        "A sound is a program",
        "Keep it off",
        "Allow all 3 sounds",
    ];
    assert_eq!(lines(&u), all);
    // one that comes while the question stands is not among them
    let late = Made("Bark", "org.one.bark", "1.0.0", 0).file();
    u.files.add(crate::files::Kind::Module, &late);
    u.app.rescan();
    assert_eq!(lines(&u), all, "the drive is being read");
    u.wait(500);
    u.choose("Allow all 3 sounds");
    let (r, no) = (Use::Ready, Use::Unsigned);
    assert_eq!(uses(&u), [no, Use::Held, r, r, r]);
    assert!(u.app.settings.keys.is_empty());
    assert!(
        !lines(&u)[0].contains("wait"),
        "one is left, and is asked about by itself"
    );
}

#[test]
// TRLC-LINKS: REQ-FW-414, REQ-FW-097
fn the_list_of_allowed_sounds_is_kept_and_a_damaged_one_allows_nothing() {
    let mut u = with(&[FIRST, Made("Purr", "org.one.purr", "1.0.0", 0)]);
    let ids: Vec<_> = u.app.library.items().iter().map(|i| i.id).collect();
    let more: Vec<ItemId> = (0..200).map(|n| [n; 16]).collect();
    u.app.settings.allowed = more;
    assert!(u.app.permit(&ids));
    let mut kept = RamPersist::default();
    for (slot, b) in store::allowed_slots(&u.app.settings.allowed) {
        kept.save(slot, &b);
    }
    assert_eq!(store::settings(&mut kept).allowed, u.app.settings.allowed);
    // the part with these two is damaged: they wait, and nothing else is allowed in their place
    let last = kept.0.values_mut().last().unwrap();
    last[20] ^= 1;
    let left = store::settings(&mut kept).allowed;
    assert_eq!(left.len(), 128);
    u.app.settings.allowed = left;
    assert_eq!(uses(&u), [Use::Unsigned; 2]);
    u.app.factory_reset();
    assert!(u.app.settings.allowed.is_empty());
}

#[test]
// TRLC-LINKS: REQ-FW-414, REQ-FW-418, REQ-FW-413
fn a_backup_brings_no_trust() {
    let mut u = with(&[FIRST, Made("Howl", "org.one.howl", "1.0.0", 1)]);
    let mut kept = RamPersist::default();
    let mut s = Settings::default();
    s.allow_key(key_of(&u, 1));
    kept.save(0, &crate::format::encode_settings(&s));
    let ids: Vec<_> = u.app.library.items().iter().map(|i| i.id).collect();
    for (slot, b) in store::allowed_slots(&ids) {
        kept.save(slot, &b);
    }
    let held = hold_first(&mut u);
    volume::put_back(&mut u.app, kept);
    assert_eq!(uses(&u), [Use::Held, Use::UnknownKey]);
    assert!(u.app.settings.is_held(&held), "nor is a hold forgotten");
}

/// The unit at power-on with footswitch 1 held.
// TRLC-LINKS: REQ-FW-412
fn started_safely(files: MemFiles) -> Unit {
    let app = App::new(Box::new(RamPersist::default()), 0);
    let mut u = Unit { app, files };
    u.app.start_safely();
    u.app.rescan();
    u.start_dsps();
    u
}

#[test]
// TRLC-LINKS: REQ-FW-412, REQ-FW-304
fn a_safe_start_reads_no_file_until_the_sounds_are_turned_on() {
    let mut u = started_safely(fixture::library());
    u.wait(2_000);
    assert_eq!(u.files.reads, 0);
    assert_eq!(u.app.use_at((GUITAR, 0)), Use::Missing);
    u.app.open(Page::Library);
    let rows = u.app.rows();
    assert_eq!(rows[0].title, "Turn the sounds on");
    assert_eq!(rows.len(), 1);
    u.choose("Turn the sounds on");
    u.wait(2_000);
    assert!(u.files.reads > 0);
    assert_eq!(u.app.library.items().len(), samples::ALL.len() + 2);
    u.allow_unsigned();
    u.add(GUITAR, &samples::DRIVE);
    assert_eq!(plays(&u), [true]);
}

#[test]
// TRLC-LINKS: REQ-FW-412, REQ-FW-085
fn the_drive_that_comes_back_is_not_read_after_a_safe_start_either() {
    let mut u = started_safely(fixture::library());
    u.app.library.clear();
    u.app.rescan();
    u.wait(1_000);
    assert_eq!(u.files.reads, 0);
}

#[test]
// TRLC-LINKS: REQ-FW-411
fn long_names_are_cut_when_a_file_is_read() {
    let mut m = fixture::module(&samples::DRIVE);
    m.provenance.title = alloc::format!("A\n{}", "\u{1F3B8}".repeat(3_000));
    let mut files = MemFiles::default();
    files.add(crate::files::Kind::Module, &fixture::file(&m));
    let u = Unit::with(files);
    let title = &u.app.library.items()[0].title;
    assert_eq!(title.chars().count(), 48);
    assert!(title.starts_with("A\u{1F3B8}"), "{title:?}");
}

/// The versions of one sound, by two makers who are trusted; the preset has only its name.
// TRLC-LINKS: REQ-FW-416, REQ-FW-276
fn only_a_name() -> (Unit, [Signer; 2]) {
    let growl = |version, seed| Made("Growl", "org.one.growl", version, seed);
    let mut u = with(&[
        growl("1.0.0", 1),
        growl("1.2.0", 1),
        growl("1.9.0", 2),
        growl("2.0.0", 1),
    ]);
    let keys = [0, 2].map(|n| key_of(&u, n));
    keys.into_iter().for_each(|k| u.app.settings.allow_key(k));
    u.press(Control::JoyPush);
    u.choose("Growl");
    u.wait(50);
    assert_eq!(plays(&u), [true]);
    let block = u.app.preset.block_mut((GUITAR, 0)).unwrap();
    (block.module.id, block.module.version) = ([0; 16], [1, 0, 0]);
    u.app.reload();
    u.wait(1_000);
    (u, keys.map(Signer::Key))
}

#[test]
// TRLC-LINKS: REQ-FW-416, REQ-FW-276
fn a_name_brings_no_sound_but_a_choice_for_each_maker() {
    let (mut u, makers) = only_a_name();
    assert_eq!(plays(&u), [false], "the name alone plays nothing");
    u.press(Control::Action);
    let offers = u.app.rows().into_iter();
    let offers = offers.filter(|r| r.title.starts_with("Use "));
    let mut offers: Vec<_> = offers.map(|r| (r.title, r.detail)).collect();
    offers.sort();
    let [one, two] = makers.map(|m| alloc::format!("In the library. {}", m.text()));
    let want = [("Use version 1.2.0", one), ("Use version 1.9.0", two)];
    assert_eq!(offers, want.map(|(t, d)| (String::from(t), d)));
}

#[test]
// TRLC-LINKS: REQ-FW-416, REQ-FW-276
fn the_choice_puts_exactly_that_file_into_the_block() {
    let (mut u, [one, _]) = only_a_name();
    u.press(Control::Action);
    u.choose("Use version 1.2.0");
    u.wait(50);
    let id = u.app.preset.block((GUITAR, 0)).unwrap().module.id;
    let m = u.app.library.get(&id).and_then(|i| i.module()).unwrap();
    assert_eq!((m.version, m.signer), ([1, 2, 0], one));
    assert_eq!(plays(&u), [true]);
}
