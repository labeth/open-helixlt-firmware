// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! A song with refused presets, pedals and controllers: what plays goes on as it was, and what the
//! player holds or has set counts for the next preset.
use super::loading::store;
use super::*;
use crate::engine::LooperState;
use crate::files::Kind;
use crate::fixture::{module, whole_unit};
use crate::midi::{Msg, Port};

const DRIVE: At = (GUITAR, 0);

/// A drive plays as preset 0, with two snapshots that differ and tempo 100. Preset 1 is never taken: it has a
/// sound for the whole unit beside another one, and tempo 200.
// TRLC-LINKS: REQ-FW-459
fn stage() -> Unit {
    let mut files = fixture::library();
    files.add(Kind::Module, &whole_unit(module(&samples::PIANO), "Grand"));
    let mut u = Unit::with(files);
    store(&mut u, 0, &[&samples::DRIVE]);
    let mut p = u.app.preset.clone();
    let grand = u.app.library.items().iter().find(|i| i.title == "Grand");
    let open = crate::library::Open::read(grand.unwrap(), &mut u.files);
    p.insert((KEYS, 0), open.unwrap().block());
    p.tempo = 200.0;
    assert!(u.app.store_preset(1, &p));
    u.app.turn_tempo(100.0);
    u.app.select_snapshot(2);
    u.app.toggle_block(DRIVE);
    u.app.save_preset(0);
    u.wait(500);
    u
}

/// The channel that controls the unit, 16 for the musician.
const CONTROL: u8 = 15;

fn control(cc: u8, value: u8) -> Msg {
    let ch = CONTROL;
    Msg::Control { ch, cc, value }
}

/// The preset that came last was refused.
// TRLC-LINKS: REQ-FW-453
fn assert_refused(u: &Unit) {
    let why = u.message();
    assert!(why.starts_with("Grand uses the whole unit"), "{why}");
    assert_eq!(u.app.preset_index, 0);
}

/// These messages of a computer or a pedal board come at once.
// TRLC-LINKS: REQ-FW-459
fn come(u: &mut Unit, all: &[Msg]) {
    u.app.settings.routing.pc_receive = true;
    all.iter().for_each(|m| u.app.midi_in(Port::Din, m.clone()));
}

/// The operations that change what plays, of all that was sent.
// TRLC-LINKS: REQ-FW-453
fn changes(sent: &[Vec<DspMsg>; 2]) -> Vec<u8> {
    let quiet = [op::ALL_NOTES_OFF, op::LEVELS];
    let all = sent.iter().flatten().map(|m| m.op);
    all.filter(|o| !quiet.contains(o)).collect()
}

const NEXT: Msg = Msg::Program {
    ch: CONTROL,
    program: 1,
};

#[test]
// TRLC-LINKS: REQ-FW-453
fn a_refused_preset_with_its_snapshot_leaves_what_plays_as_it_was() {
    let mut u = stage();
    let was = u.app.preset.clone();
    come(&mut u, &[NEXT, control(69, 1)]);
    u.app.set_metronome(false);
    let sent = u.wait(500);
    assert_refused(&u);
    assert_eq!(u.app.preset, was);
    assert_eq!(
        (u.app.preset_index, u.app.tempo(), u.app.time.bpm),
        (0, 100.0, 100.0)
    );
    let strips = 2 * 3 * 3 * 4;
    let ops = changes(&sent);
    assert!(ops.len() < strips, "{ops:?}");
    let other = ops
        .iter()
        .filter(|o| **o != op::PARAM_SET && **o != op::COMMAND);
    assert_eq!(other.count(), 0, "{ops:?}");
}

#[test]
// TRLC-LINKS: REQ-FW-453
fn a_snapshot_and_a_tapped_tempo_come_back_when_the_next_preset_is_refused() {
    let mut u = stage();
    come(&mut u, &[control(69, 2)]);
    u.app.set_tempo(133.0);
    come(&mut u, &[control(69, 0), NEXT]);
    u.wait(500);
    assert_refused(&u);
    assert_eq!((u.app.preset.snapshot, u.app.time.bpm), (0, 133.0));
    assert!(u.app.is_heard(DRIVE), "snapshot 1 has the drive on");
}

#[test]
// TRLC-LINKS: REQ-FW-453
fn what_was_turned_and_not_saved_is_there_after_a_refused_preset() {
    let mut u = stage();
    u.app.turn_tempo(105.0);
    u.app.toggle_block(DRIVE);
    let edited = u.app.preset.clone();
    come(&mut u, &[NEXT]);
    u.wait(500);
    assert_refused(&u);
    assert!(u.app.dirty);
    assert_eq!((&u.app.preset, u.app.tempo()), (&edited, edited.tempo));
}

#[test]
// TRLC-LINKS: REQ-FW-453
fn a_step_of_a_song_changes_nothing_before_its_preset_plays() {
    let mut u = stage();
    store(&mut u, 3, &[&samples::DRIVE]);
    u.app.load_preset(0);
    u.wait(500);
    u.app.songs[0].tempo = 97.0;
    let step = &mut u.app.songs[0].steps;
    (step[0].preset, step[0].snapshot) = (0, 2);
    (step[1].preset, step[1].snapshot) = (3, 0);
    u.app.start_song(0);
    u.wait(500);
    u.press(Control::Fs(1));
    let sent = u.wait(500);
    for m in &sent {
        let begin = m.iter().position(|m| m.op == op::GRAPH_BEGIN).unwrap();
        let early = m[..begin].iter().map(|m| m.op);
        let early: Vec<u8> = early.filter(|o| *o != op::ALL_NOTES_OFF).collect();
        assert!(
            !early.contains(&op::BYPASS) && !early.contains(&op::PARAM_SET),
            "{early:?}"
        );
    }
    assert_eq!(
        (u.app.preset_index, u.app.preset.snapshot, u.app.time.bpm),
        (3, 0, 97.0)
    );
}

#[test]
// TRLC-LINKS: REQ-FW-453
fn the_pattern_that_was_shown_plays_on_when_a_preset_is_refused() {
    let mut u = stage();
    u.app.show_pattern(1);
    u.wait(10);
    come(&mut u, &[NEXT]);
    let sent = u.wait(500);
    assert_refused(&u);
    assert_eq!(count(&sent, op::CHAIN_SET), 0);
    assert_eq!((u.app.seq.pattern, u.app.engine.shown), (1, 1));
}

// ------------------------------------------------------------ pedals

/// The level that the strip of a part was sent last.
// TRLC-LINKS: REQ-FW-454
fn level(u: &Unit, part: u8, sent: &[Vec<DspMsg>; 2]) -> Option<f32> {
    let slot = u.app.engine.now.route.strips[part as usize].unwrap();
    let is_level = |m: &&DspMsg| m.op == op::PARAM_SET && m.target == slot && m.operands[1] == 0;
    let last = sent[1].iter().rev().find(is_level);
    last.map(|m| f32::from_bits(m.operands[2]))
}

/// A unit with a pedal at the heel that turns the guitar down.
// TRLC-LINKS: REQ-FW-454
fn turned_down() -> Unit {
    let mut u = stage();
    u.app.preset.pedals[0] = Pedal {
        target: PedalTarget::Level(GUITAR),
        heel: 0.1,
        toe: 1.0,
    };
    u.app.save_preset(0);
    u.app.save_preset(4);
    come(&mut u, &[control(1, 127), control(1, 0)]);
    u.wait(10);
    u
}

#[test]
// TRLC-LINKS: REQ-FW-454
fn the_volume_pedal_counts_after_a_load_the_tuner_and_the_mixer() {
    type Way = fn(&mut Unit);
    let ways: [(&str, Way); 4] = [
        ("load", |u| {
            come(
                u,
                &[Msg::Program {
                    ch: CONTROL,
                    program: 4,
                }],
            )
        }),
        ("tuner", |u| {
            come(u, &[control(68, 0)]);
            u.wait(100);
            come(u, &[control(68, 0)]);
        }),
        ("mixer", |u| u.app.set_pan(GUITAR, 10.0)),
        ("refused", |u| come(u, &[NEXT])),
    ];
    for (name, way) in ways {
        let mut u = turned_down();
        way(&mut u);
        let sent = u.wait(500);
        let db = level(&u, GUITAR, &sent);
        assert!(
            db.is_some_and(|db| (db + 20.0).abs() < 0.1),
            "{name}: {db:?}"
        );
    }
}

#[test]
// TRLC-LINKS: REQ-FW-454
fn a_pedal_at_the_heel_counts_from_the_first_reading() {
    let mut u = stage();
    u.app.preset.pedals[0].target = PedalTarget::Level(GUITAR);
    u.app.pedal(0, 0.0);
    let sent = u.wait(10);
    assert!(level(&u, GUITAR, &sent).unwrap() < -50.0);
}

#[test]
// TRLC-LINKS: REQ-FW-454
fn a_control_under_a_pedal_keeps_its_place_in_another_snapshot() {
    let mut u = stage();
    u.app.select_snapshot(0);
    u.app.preset.pedals[0].target = PedalTarget::Param(DRIVE, 0);
    u.app.set_param(DRIVE, 0, 0.0);
    come(&mut u, &[control(1, 127)]);
    let top = u.app.open_at(DRIVE).unwrap().ui.pages[0].items[0].at(1.0);
    u.wait(10);
    come(&mut u, &[control(69, 2)]);
    let sent = u.wait(10).concat();
    let moved = sent.iter().rev().find(|m| m.op == op::PARAM_SET);
    assert_eq!(moved.map(|m| f32::from_bits(m.operands[2])), Some(top));
}

#[test]
// TRLC-LINKS: REQ-FW-454, REQ-FW-065
fn a_control_that_loses_its_pedal_has_the_value_of_the_preset() {
    let mut u = stage();
    u.app.select_snapshot(0);
    u.app.preset.pedals[0].target = PedalTarget::Param(DRIVE, 0);
    come(&mut u, &[control(1, 127)]);
    u.app.encoder(Enc::Knob(1), 1);
    u.press(Control::Action);
    u.wait(10);
    u.choose("Pedal 1 moves");
    let sent = u.wait(10);
    assert_eq!(u.app.preset.pedals[0].target, PedalTarget::Param(DRIVE, 1));
    // `choose` has waited itself
    let is_first = |m: &&DspMsg| m.op == op::PARAM_SET && m.operands[1] == 0;
    assert_eq!(sent.iter().flatten().filter(is_first).count(), 0);
}

// ------------------------------------------------------------ keys, controllers and the looper

#[test]
// TRLC-LINKS: REQ-FW-462
fn the_sustain_pedal_holds_over_a_change_of_the_preset_and_of_the_octave() {
    let pedal = |value| Msg::Control {
        ch: 0,
        cc: 64,
        value,
    };
    let ways: [fn(&mut Unit); 2] = [|u| u.app.load_preset(3), |u| u.app.set_octave(1)];
    for way in ways {
        let mut u = Unit::new();
        u.add(KEYS, &samples::PIANO);
        u.app.save_preset(3);
        u.wait(500);
        come(&mut u, &[pedal(127)]);
        way(&mut u);
        u.wait(500);
        let (ch, vel) = (0, 100);
        come(
            &mut u,
            &[
                Msg::NoteOn { ch, note: 60, vel },
                Msg::NoteOff { ch, note: 60, vel },
            ],
        );
        assert_eq!(count(&u.wait(10), op::NOTE_OFF), 0, "the pedal holds it");
        come(&mut u, &[pedal(0)]);
        assert_ne!(count(&u.wait(10), op::NOTE_OFF), 0);
    }
}

/// The looper commands of controller `cc` with this value.
// TRLC-LINKS: REQ-FW-459
fn looped(u: &mut Unit, cc: u8, value: u8) -> Vec<[u32; 2]> {
    come(u, &[control(cc, value)]);
    let sent = u.wait(10);
    let all = sent[1].iter().filter(|m| m.op == op::COMMAND);
    all.map(|m| [m.operands[1], m.operands[2]]).collect()
}

#[test]
// TRLC-LINKS: REQ-FW-459
fn the_looper_controllers_do_what_their_value_says_in_every_state() {
    let table = [
        (60, 127, [1, 0]),
        (60, 0, [2, 0]),
        (61, 64, [3, 0]),
        (61, 63, [4, 0]),
        (65, 127, [7, 1]),
        (65, 0, [7, 0]),
        (66, 127, [8, 1]),
        (66, 0, [8, 0]),
    ];
    for state in [LooperState::Playing, LooperState::Stopped] {
        for (cc, value, want) in table {
            let mut u = stage();
            u.app.engine.now.looper = state;
            assert_eq!(looped(&mut u, cc, value), [want], "{cc} {value} {state:?}");
            assert_eq!(looped(&mut u, cc, value), [want], "again");
        }
    }
}

#[test]
// TRLC-LINKS: REQ-FW-460
fn a_cleared_loop_runs_forwards_at_full_speed_again() {
    let mut u = stage();
    u.app.set_fs_mode(FsMode::Looper);
    u.press(Control::Fs(4));
    u.press(Control::Fs(6));
    let lit = |u: &Unit| [4, 6].map(|n| u.app.leds()[n].color != 0);
    let turned = |u: &mut Unit, switches| {
        u.app.report(1, (msg::LOOPER, &[2, 0, 0, 0, switches]));
    };
    turned(&mut u, 3);
    assert_eq!(lit(&u), [true; 2]);
    u.wait(10);
    u.app.looper(LooperCmd::Clear);
    let sent = u.wait(10);
    let words = sent[1].iter().filter(|m| m.op == op::COMMAND);
    let words: Vec<_> = words.map(|m| [m.operands[1], m.operands[2]]).collect();
    assert_eq!(words, [[6, 0], [7, 0], [8, 0]]);
    turned(&mut u, 0);
    assert_eq!(lit(&u), [false; 2]);
}

#[test]
// TRLC-LINKS: REQ-FW-463
fn a_report_of_the_loop_before_does_not_count_for_the_next_preset() {
    let mut u = stage();
    let report = |u: &mut Unit| {
        let words = [2, 1.0f32.to_bits(), 2.0f32.to_bits(), 0];
        u.app.report(1, (msg::LOOPER, &words));
    };
    report(&mut u);
    assert_eq!(u.app.loop_state(), LooperState::Playing);
    u.app.load_preset(3);
    u.until_loaded();
    report(&mut u);
    u.wait(100);
    assert_eq!(u.app.loop_state(), LooperState::Empty);
    assert_eq!(u.app.readings.looper, (0.0, 0.0));
    u.app.set_fs_mode(FsMode::Looper);
    u.press(Control::Fs(0));
    let sent = u.wait(10);
    let record = sent[1].iter().find(|m| m.op == op::COMMAND).unwrap();
    assert_eq!(record.operands[1], 1, "the first push records");
}

#[test]
// TRLC-LINKS: REQ-FW-461
fn every_step_of_a_long_song_is_reached_by_foot_and_back() {
    let mut u = stage();
    let step = u.app.songs[0].steps[0].clone();
    u.app.songs[0].steps = (0..23)
        .map(|n| SongStep {
            label: alloc::format!("S{n}"),
            preset: 0,
            ..step.clone()
        })
        .collect();
    u.app.start_song(0);
    let mut go = |n: usize| {
        let label = alloc::format!("S{n}");
        let at = u.app.feet().iter().position(|f| f.label == label);
        u.press(Control::Fs(at.unwrap() as u8));
        assert_eq!(u.app.song, Some((0, n)));
        let lit = u.app.feet().into_iter().find(|f| f.label == label);
        assert_ne!(lit.unwrap().led.color, 0);
    };
    (1..23).for_each(&mut go);
    (0..22).rev().for_each(&mut go);
}
