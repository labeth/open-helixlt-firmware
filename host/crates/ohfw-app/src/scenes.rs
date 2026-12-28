// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The pages of the unit in typical and in troubled states: pictures of them are looked at on
//! the PC (`ohfw-xtask preview`), and a test notices when one of them changes.
use crate::app::pedals::Input;
use crate::app::{App, FsMode, NoStore, Page};
use crate::bench::Unit;
use crate::controls::{Control, Enc};
use crate::engine::wire::{buf, msg, op};
use crate::files::Kind;
use crate::fixture;
use crate::preset::{At, DRUMS, GUITAR, KEYS};
use alloc::boxed::Box;
use ohfw_screen::samples::{self, Sample};

/// Takes a picture of the unit and gives it a name.
type Shot<'a> = &'a mut dyn FnMut(&Unit, &str);

/// Go through all pages.
// TRLC-LINKS: REQ-FW-259
pub fn all(shot: Shot) {
    let mut u = band();
    sounds(&mut u, shot);
    lists(&mut u, shot);
    tools(&mut u, shot);
    trouble(&mut u, shot);
    limited(shot);
    controls(shot);
    choices(shot);
    unfinished(shot);
    answers(shot);
    feet(shot);
    off(shot);
    failing(shot);
    waits(shot);
}

/// A unit with a preset that plays guitar, keys and drums.
// TRLC-LINKS: REQ-FW-259
fn band() -> Unit {
    let mut u = Unit::new();
    let chain = [
        &samples::TRACKER,
        &samples::GATE,
        &samples::DRIVE,
        &samples::AMP,
        &samples::IRCAB,
        &samples::CHORUS,
        &samples::REVERB,
    ];
    for s in chain {
        u.add(GUITAR, s);
    }
    u.add(KEYS, &samples::PIANO);
    u.add(KEYS, &samples::DELAY);
    u.add(DRUMS, &samples::DRUMS);
    u.app.preset.name = "Wide Lead".into();
    u.app.toggle_block((GUITAR, 5));
    u.wait(3000);
    u
}

/// Home and the page of a sound.
// TRLC-LINKS: REQ-FW-259, REQ-FW-258
fn sounds(u: &mut Unit, shot: Shot) {
    u.app.open(Page::Home);
    u.app.select((GUITAR, 2));
    u.app.encoder(Enc::Knob(0), 4);
    shot(u, "01-home");
    u.app.select((GUITAR, 5));
    shot(u, "02-home-bypassed");
    u.app.select((KEYS, 0));
    shot(u, "03-home-keys");
    u.app.select((KEYS, 2));
    shot(u, "04-home-free");
    u.app.select((GUITAR, 4));
    u.app.open(Page::Edit);
    shot(u, "05-sound");
    u.app.encoder(Enc::Knob(0), 1);
    shot(u, "05-sound-item");
    u.app.select((GUITAR, 5));
    u.app.open(Page::Edit);
    shot(u, "05-sound-mono");
}

/// The list pages.
// TRLC-LINKS: REQ-FW-259
fn lists(u: &mut Unit, shot: Shot) {
    u.app.open(Page::Home);
    u.app.select((GUITAR, 2));
    u.app.add_sound();
    shot(u, "06-picker");
    u.app.turn_class(2);
    shot(u, "07-picker-class");
    let pages = [
        (Page::Actions, "08-actions"),
        (Page::Assign, "09-assign"),
        (Page::Presets, "10-presets"),
        (Page::Library, "11-library"),
        (Page::Menu, "12-menu"),
        (Page::Settings, "13-settings"),
        (Page::Midi, "14-midi"),
        (Page::Snapshots, "15-snapshots"),
    ];
    u.app.select((GUITAR, 2));
    for (page, name) in pages {
        u.app.open(page);
        u.app.move_row(1);
        shot(u, name);
    }
    u.app.open(Page::Library);
    u.choose(samples::DRIVE.name);
    shot(u, "16-item");
    let ends = [
        (Page::Actions, "08-actions-end"),
        (Page::Menu, "12-menu-end"),
        (Page::Midi, "14-midi-end"),
    ];
    for (page, name) in ends {
        u.app.open(page);
        u.app.move_row(20);
        shot(u, name);
    }
}

/// The choice of an amplifier's input, its refusal, a message of two lines, and the one that
/// stays while the outputs are silent.
// TRLC-LINKS: REQ-FW-259, REQ-FW-299, REQ-FW-300, REQ-FW-331
fn choices(shot: Shot) {
    shot(&stereo_amplifier(60_000), "17-input");
    let mut u = stereo_amplifier(150_000);
    shot(&u, "18-input-refused");
    let order = "move Wide Stereo Chorus 1980 behind Small Bass Amplifier";
    let text = alloc::format!("Too much processor time (112 %): {order}");
    u.app.toast(&text);
    shot(&u, "19-long-message");
    for _ in 0..4 {
        u.app.report(1, (msg::GUARD, &[2, 0]));
        u.wait(500);
    }
    u.app.message = None;
    shot(&u, "19-silenced");
}

/// Lists that a page or another list leads to, and the questions.
// TRLC-LINKS: REQ-FW-259, REQ-FW-261, REQ-FW-272, REQ-FW-092, REQ-FW-312
fn answers(shot: Shot) {
    let mut u = band();
    u.app.select((GUITAR, 4));
    u.app.open(Page::Edit);
    u.press(Control::KnobPush(0));
    shot(&u, "60-items");
    u.app.select((GUITAR, 2));
    u.app.open_actions();
    u.choose("Ready-made settings");
    shot(&u, "61-sound-presets");
    u.app.open(Page::Library);
    u.choose(samples::DRIVE.name);
    u.choose("Delete");
    shot(&u, "62-delete");
    u.app.open(Page::Restore);
    shot(&u, "63-restore");
    u.app.open(Page::Backup);
    shot(&u, "63-write-backup");
    u.app.open(Page::Reset);
    shot(&u, "64-reset");
    u.app.open(Page::Songs);
    shot(&u, "65-songs");
    u.choose("First Song");
    u.app.song_step(1);
    shot(&u, "66-song");
    let mut u = Unit::new();
    u.app.names[0].clear();
    u.app.open(Page::Restore);
    shot(&u, "67-offer-backup");
    let mut none = Unit::new();
    none.app = App::new(Box::new(NoStore), 0);
    shot(&none, "68-nothing-stored");
}

/// Home with the footswitches in each mode, and a snapshot of a preset that was changed.
// TRLC-LINKS: REQ-FW-259, REQ-FW-064
fn feet(shot: Shot) {
    let mut u = band();
    u.app.select((GUITAR, 1));
    u.app.save_preset(9);
    u.app.toggle_mute(KEYS);
    u.app.select_snapshot(2);
    u.app.message = None;
    let modes = [
        (FsMode::Snapshot, "70-snapshots"),
        (FsMode::Preset, "71-presets"),
        (FsMode::Looper, "72-looper"),
        (FsMode::Sequencer, "73-steps"),
    ];
    for (mode, name) in modes {
        u.app.set_fs_mode(mode);
        shot(&u, name);
    }
}

/// A sound that was held back, a preset that is loaded.
// TRLC-LINKS: REQ-FW-259, REQ-FW-266, REQ-FW-269, REQ-FW-065
fn waits(shot: Shot) {
    let mut u = band();
    u.app.select((GUITAR, 1));
    let id = u.app.sel_block().map(|b| b.module.id);
    u.app.reload();
    u.app.service(&mut u.files);
    u.app.now += 1_000_000;
    shot(&u, "90-loading");
    let gate = id
        .and_then(|id| u.app.library.get(&id))
        .map(|i| i.as_held());
    gate.into_iter().for_each(|g| u.app.settings.hold(g));
    u.app.reload();
    u.wait(3000);
    shot(&u, "91-held-back");
    u.app.open(Page::Library);
    u.choose(samples::GATE.name);
    shot(&u, "92-held-back-item");
    u.choose("Allow this sound");
    shot(&u, "96-allow");
    u.app.settings.allow_key([0x5A; 32]);
    u.app.open(Page::Makers);
    shot(&u, "97-makers");
    u.app.settings.allowed.clear();
    u.app.open(Page::Library);
    shot(&u, "98-waiting");
    u.press(Control::JoyPush);
    shot(&u, "99-allow-all");
    pedals(shot);
}

/// The page on which the pedals are found, the question before full level, and a unit that is quiet.
// TRLC-LINKS: REQ-FW-391, REQ-FW-395, REQ-FW-396
fn pedals(shot: Shot) {
    let mut u = band();
    u.app.settings.knobs[0] = Some(Input {
        channel: 0,
        heel: 21,
        toe: 988,
    });
    u.app.open(Page::Pedals);
    u.choose("Find pedal 2");
    (0..50).for_each(|_| u.app.read_inputs([502, 1019, 3]));
    shot(&u, "93-pedals");
    u.app.open(Page::FullLevel);
    shot(&u, "94-full-level");
    u.app.outputs_are(true);
    u.app.open(Page::Home);
    shot(&u, "95-held-low");
    u.app.turn_volume((0, -30));
    u.app.open(Page::Menu);
    shot(&u, "95-volume");
}

/// A preset that stops a DSP again and again, and DSPs that play nothing at all.
// TRLC-LINKS: REQ-FW-338, REQ-FW-339
fn failing(shot: Shot) {
    let mut u = band();
    u.app.nav.added = None;
    for name in ["85-stopped", "", "86-failing", "87-no-sound"] {
        u.app.stopped(0);
        u.start_dsps();
        u.wait(300);
        if !name.is_empty() {
            shot(&u, name);
        }
    }
    u.wait(12_000);
    u.app.open(Page::Menu);
    shot(&u, "88-failing-menu");
    refused(shot);
}

/// A DSP refuses a sound, and one fails its self-test.
// TRLC-LINKS: REQ-FW-376, REQ-FW-379
fn refused(shot: Shot) {
    let mut u = band();
    let drive = (GUITAR, 2);
    let nodes = u.app.engine.now.route.nodes(drive);
    let node = nodes.and_then(|n| n.slots.first().copied());
    let (dsp, slot) = node.unwrap_or_default();
    u.app.select(drive);
    let tag = u.app.engine.now.route.tag(slot);
    u.app
        .report(dsp, (msg::ACK, &[tag, op::NODE_ADD.into(), 3]));
    u.wait(300);
    shot(&u, "89-refused");
    u.app.stopped(0);
    u.app.report(0, (msg::HELLO, &[1, 1, 32, 48_000, 0, 8]));
    u.wait(3000);
    shot(&u, "89-self-test");
}

/// While the sounds are off, while the library is read, and with nothing in the library.
// TRLC-LINKS: REQ-FW-259, REQ-FW-265, REQ-FW-269
fn off(shot: Shot) {
    let mut u = band();
    u.app.select((GUITAR, 1));
    u.app.library.safe_start = true;
    u.app.reload();
    u.wait(3000);
    shot(&u, "80-sounds-off");
    u.app.open(Page::Menu);
    shot(&u, "81-sounds-off-menu");
    u.app.library.safe_start = false;
    u.app.open(Page::Drive);
    u.app.drive_mode = true;
    u.app.rescan();
    shot(&u, "82-reading");
    let mut u = Unit::with(fixture::MemFiles::default());
    shot(&u, "83-empty");
    u.app.open(Page::Library);
    shot(&u, "84-empty-library");
    u.press(Control::Home);
    u.press(Control::JoyPush);
    shot(&u, "85-empty-picker");
}

/// A sound that does not reach its goals yet: its page and the lists.
// TRLC-LINKS: REQ-FW-259, REQ-FW-307
fn unfinished(shot: Shot) {
    let mut tracker = fixture::module(&samples::TRACKER);
    tracker.unfinished = true;
    let mut files = fixture::MemFiles::default();
    files.add(Kind::Module, &fixture::file(&tracker));
    let mut u = Unit::with(files);
    u.add(GUITAR, &samples::TRACKER);
    u.wait(3000);
    u.app.open(Page::Edit);
    shot(&u, "34-unfinished");
    u.app.add_sound();
    shot(&u, "35-unfinished-picker");
}

/// The menu of an amplifier behind a chorus, whose input was just set to stereo.
// TRLC-LINKS: REQ-FW-299
fn stereo_amplifier(cycles: u32) -> Unit {
    let amp = Sample {
        cycles,
        ..samples::AMP
    };
    let mut files = fixture::MemFiles::default();
    for s in [&samples::CHORUS, &amp] {
        files.add(Kind::Module, &fixture::file(&fixture::module(s)));
    }
    let mut u = Unit::with(files);
    u.add(GUITAR, &samples::CHORUS);
    u.add(GUITAR, &amp);
    u.wait(3000);
    u.app.open(Page::Actions);
    u.choose("Input: Mono");
    u.wait(100);
    u
}

/// The tools.
// TRLC-LINKS: REQ-FW-259, REQ-FW-070
fn tools(u: &mut Unit, shot: Shot) {
    u.app.open(Page::Tuner);
    shot(u, "20-tuner-nothing");
    u.hears(&[(109.2, 0.98); 2]);
    shot(u, "20-tuner");
    u.hears(&[(185.1, 0.98); 2]);
    shot(u, "21-tuner-in-tune");
    u.hears(&[(0.0, 0.0)]);
    shot(u, "21-tuner-fades");
    u.app.open(Page::Mixer);
    u.app.encoder(Enc::Knob(1), -7);
    u.app.toggle_mute(DRUMS);
    shot(u, "22-mixer");
    u.app.open(Page::Sequencer);
    u.app.set_fs_mode(FsMode::Sequencer);
    u.app.set_playing(true);
    u.app.report(1, (msg::STEP, &[5, 0, 5]));
    shot(u, "23-sequencer");
    u.app.set_fs_mode(FsMode::Looper);
    u.app.open(Page::Looper);
    shot(u, "24-looper-empty");
    u.app
        .report(1, (msg::LOOPER, &[3, 2.4_f32.to_bits(), 7.5_f32.to_bits()]));
    shot(u, "24-looper");
    let pages = [
        (Page::Tempo, "25-tempo"),
        (Page::Route, "26-route"),
        (Page::Keys, "27-keys"),
        (Page::Drive, "28-drive"),
    ];
    for (page, name) in pages {
        u.app.open(page);
        u.app.encoder(Enc::Knob(0), 1);
        shot(u, name);
    }
}

/// An output that is limited, and the amplifier that makes it so loud.
// TRLC-LINKS: REQ-FW-335
fn limited(shot: Shot) {
    const AMP: At = (GUITAR, 3);
    let mut u = band();
    let nodes = u.app.engine.now.route.nodes(AMP);
    let (amp, slot) = nodes.map_or((0, 0), |n| n.slots[0]);
    u.app.report(1, (msg::GUARD, &[1, 0]));
    u.wait(10);
    let level = [1, slot, 400f32.to_bits(), 400f32.to_bits()];
    u.app.report(amp, (msg::NODE_LEVELS, &level));
    u.app.report(1 - amp, (msg::NODE_LEVELS, &[0]));
    u.wait(10);
    let peak = [1, buf::BUS[0], 9f32.to_bits(), 0];
    u.app.report(1, (msg::METERS, &peak));
    u.app.select(AMP);
    shot(&u, "02-home-limited");
}

/// What the unit shows when something is wrong or needs a processor of its own.
// TRLC-LINKS: REQ-FW-256, REQ-FW-257, REQ-FW-267, REQ-FW-271
fn trouble(u: &mut Unit, shot: Shot) {
    u.app.set_fs_mode(FsMode::Stomp);
    u.app.open(Page::Home);
    if let Some(b) = u.app.preset.block_mut((GUITAR, 3)) {
        b.module.id = [9; 16];
    }
    u.app.reload();
    u.wait(3000);
    u.app.select((GUITAR, 3));
    let slot = u
        .app
        .engine
        .now
        .route
        .nodes((GUITAR, 6))
        .map(|n| n.slots[0]);
    if let Some((dsp, slot)) = slot {
        u.fault((dsp, slot), 1);
    }
    shot(u, "30-home-trouble");
    u.app.message = None;
    u.app.open(Page::Edit);
    shot(u, "31-missing");
    let piano = fixture::module(&samples::PIANO);
    let grand = fixture::whole_unit(piano, "Concert Grand");
    u.files.add(Kind::Module, &grand);
    u.files.add(Kind::Module, b"broken");
    u.app.rescan();
    u.wait(3000);
    u.allow_unsigned();
    u.app.open(Page::Home);
    u.app.select((KEYS, 0));
    let grand = Sample {
        name: "Concert Grand",
        ..samples::PIANO
    };
    u.app.open_actions();
    u.choose("Replace");
    shot(u, "32-picker-unit");
    u.choose(grand.name);
    u.wait(100);
    shot(u, "33-refused");
}

/// Every page of controls of the sample sounds.
// TRLC-LINKS: REQ-FW-259, REQ-FW-258
fn controls(shot: Shot) {
    for (n, s) in samples::ALL.iter().enumerate() {
        let mut u = Unit::new();
        let part = match s.class {
            10 | 11 => KEYS,
            12 => DRUMS,
            _ => GUITAR,
        };
        u.add(part, s);
        u.wait(3000);
        u.app.select((part, 0));
        u.app.open(Page::Edit);
        for page in 0..s.pages.len() {
            u.app.nav.page_no = page;
            shot(&u, &alloc::format!("{}-{}", 40 + n, page + 1));
        }
    }
}
