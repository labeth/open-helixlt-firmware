// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! What the keys part and the control channel make of each MIDI message.
use super::*;
use crate::app::Dest;
use crate::engine::wire::{op, played};
use crate::engine::LooperState;
use crate::midi::{ChannelSel, Msg, Port, VelocityCurve};

const PIANO: At = (KEYS, 0);

/// A unit with keys on channel 1 and drums on channel 10; 16 is the control channel.
// TRLC-LINKS: REQ-FW-002
fn keyboard() -> Unit {
    let mut u = Unit::new();
    u.add(KEYS, &samples::PIANO);
    u.add(DRUMS, &samples::DRUMS);
    u.app.preset.keys.velocity = VelocityCurve::Linear;
    u.app.settings.velocity = VelocityCurve::Linear;
    u.wait(20);
    u
}

/// What the DSPs hear of `m`: operation, and operands without the tag.
// TRLC-LINKS: REQ-FW-002
fn play(u: &mut Unit, m: Msg) -> Vec<(u8, Vec<u32>)> {
    u.app.midi_in(Port::Din, m);
    let all = u.wait(10).concat();
    let live = all.into_iter().filter(|m| m.op != op::TRANSPORT);
    live.map(|m| (m.op, m.operands[1..].to_vec())).collect()
}

// TRLC-LINKS: REQ-FW-079
fn cc(ch: u8, cc: u8, value: u8) -> Msg {
    Msg::Control { ch, cc, value }
}

#[test]
// TRLC-LINKS: REQ-FW-002, REQ-FW-061
fn a_key_sounds_in_its_octave_with_its_velocity() {
    let mut u = keyboard();
    let (ch, note) = (0, 60);
    let full = 1.0f32.to_bits();
    let on = play(&mut u, Msg::NoteOn { ch, note, vel: 127 });
    assert_eq!(on, [(op::NOTE_ON, [1, 60, full].into())]);
    let off = play(&mut u, Msg::NoteOff { ch, note, vel: 0 });
    assert_eq!(off, [(op::NOTE_OFF, [1, 60].into())]);
    u.app.set_octave(-2);
    u.wait(10);
    let on = play(&mut u, Msg::NoteOn { ch, note, vel: 127 });
    assert_eq!(on, [(op::NOTE_ON, [1, 36, full].into())]);
}

#[test]
// TRLC-LINKS: REQ-FW-002, REQ-FW-098
fn bend_and_controllers_reach_the_instrument() {
    let mut u = keyboard();
    u.app.preset.keys.bend = 7;
    let f = |x: f32| x.to_bits();
    let bend = |value| Msg::PitchBend { ch: 0, value };
    assert_eq!(
        play(&mut u, bend(0)),
        [(op::PITCHBEND, [1, f(-7.0)].into())]
    );
    assert_eq!(
        play(&mut u, bend(12288)),
        [(op::PITCHBEND, [1, f(3.5)].into())]
    );
    let touch = Msg::ChannelAftertouch { ch: 0, value: 127 };
    for (m, number) in [
        (cc(0, 1, 127), 1),
        (cc(0, 11, 127), 11),
        (cc(0, 64, 127), 64),
        (cc(0, 74, 127), 74),
        (touch, 128),
    ] {
        let want = (op::CONTROL, [1, number, f(1.0)].into());
        assert_eq!(play(&mut u, m), [want], "{number}");
    }
    assert!(play(&mut u, cc(0, 122, 127)).is_empty());
}

#[test]
// TRLC-LINKS: REQ-FW-002
fn all_notes_off_ends_the_notes_and_the_pedal() {
    let mut u = keyboard();
    play(&mut u, cc(0, 64, 127));
    assert_eq!(
        play(&mut u, cc(0, 123, 0)),
        [
            (op::ALL_NOTES_OFF, [1].into()),
            (op::CONTROL, [1, 64, 0].into())
        ],
        "the pedal is up for the instrument too"
    );
    let off = Msg::NoteOff {
        ch: 0,
        note: 60,
        vel: 0,
    };
    assert_eq!(play(&mut u, off).len(), 1, "no pedal holds it");
}

#[test]
// TRLC-LINKS: REQ-FW-002
fn a_key_that_is_down_outlasts_the_pedal() {
    let mut u = keyboard();
    let on = Msg::NoteOn {
        ch: 0,
        note: 60,
        vel: 90,
    };
    play(&mut u, on.clone());
    play(&mut u, cc(0, 64, 127));
    let off = Msg::NoteOff {
        ch: 0,
        note: 60,
        vel: 0,
    };
    play(&mut u, off);
    play(&mut u, on);
    let up = play(&mut u, cc(0, 64, 0));
    assert!(up.iter().all(|(o, _)| *o != op::NOTE_OFF), "{up:?}");
}

#[test]
// TRLC-LINKS: REQ-FW-009, REQ-FW-002
fn each_channel_plays_its_own_part() {
    let mut u = keyboard();
    let on = |ch| Msg::NoteOn {
        ch,
        note: 40,
        vel: 127,
    };
    u.app.settings.routing.keys_channel = ChannelSel::Ch(2);
    assert!(play(&mut u, on(3)).is_empty());
    assert_eq!(play(&mut u, on(2))[0].1[0], KEYS as u32);
    assert_eq!(play(&mut u, on(9))[0].1[0], DRUMS as u32);
    let off = Msg::NoteOff {
        ch: 9,
        note: 40,
        vel: 0,
    };
    assert_eq!(play(&mut u, off), [(op::NOTE_OFF, [2, 40].into())]);
}

#[test]
// TRLC-LINKS: REQ-FW-079, REQ-FW-074
fn controllers_60_to_66_are_the_looper() {
    for (n, want) in [(60, 1), (61, 3), (62, 9), (63, 5), (65, 7), (66, 8)] {
        let mut u = keyboard();
        let m = play(&mut u, cc(15, n, 127));
        assert_eq!((m.len(), m[0].0, m[0].1[0]), (1, op::COMMAND, want), "{n}");
    }
    let mut u = keyboard();
    for _ in 0..4 {
        u.app.midi_in(Port::Din, cc(15, 64, 127));
        u.app.midi_in(Port::Din, cc(15, 64, 0));
        u.wait(400);
    }
    assert!((u.app.time.bpm - 150.0).abs() < 1.0, "{}", u.app.time.bpm);
}

#[test]
// TRLC-LINKS: REQ-FW-079, REQ-FW-007
fn the_control_channel_steps_through_snapshots() {
    let mut u = keyboard();
    let mut go = |value| {
        u.app.midi_in(Port::Din, cc(15, 69, value));
        u.app.preset.snapshot
    };
    let last = SNAPSHOTS as u8 - 1;
    assert_eq!([9, 8, 8, 9, 5, 99].map(&mut go), [last, 0, 1, 0, 5, 5]);
}

#[test]
// TRLC-LINKS: REQ-FW-079, REQ-FW-060
fn the_control_channel_presses_the_footswitches() {
    let mut u = keyboard();
    u.app.set_fs_mode(FsMode::Snapshot);
    let mut press = |n| {
        u.app.midi_in(Port::Din, cc(15, n, 0));
        u.app.preset.snapshot
    };
    assert_eq!([49, 50, 53, 54, 56].map(&mut press), [0, 1, 4, 5, 7]);
    for (value, mode) in (0..).zip(FsMode::ALL) {
        u.app.midi_in(Port::Din, cc(15, 71, value));
        assert_eq!(u.app.foot.mode, mode);
    }
}

#[test]
// TRLC-LINKS: REQ-FW-079, REQ-FW-313
fn a_controller_that_leaves_the_tuner_acts_the_next_time() {
    let mut u = keyboard();
    u.app.set_fs_mode(FsMode::Snapshot);
    u.app.set_tuner(true);
    let mut press = |n| {
        u.app.midi_in(Port::Din, cc(15, n, 127));
        (u.app.nav.page == Page::Tuner, u.app.preset.snapshot)
    };
    assert_eq!([50, 50].map(&mut press), [(false, 0), (false, 1)]);
}

#[test]
// TRLC-LINKS: REQ-FW-079
fn controllers_59_67_and_68_are_toe_looper_mode_and_tuner() {
    let mut u = keyboard();
    let mut go = |(n, value)| {
        u.app.midi_in(Port::Din, cc(15, n, value));
        (u.app.nav.page == Page::Tuner, u.app.foot.mode)
    };
    let (stomp, looper) = (FsMode::Stomp, FsMode::Looper);
    let seen = [(68, 0), (68, 0), (59, 0), (59, 0), (67, 127), (67, 0)].map(&mut go);
    let tuner = [true, false, true, false, false, false];
    let modes = [stomp, stomp, stomp, stomp, looper, stomp];
    assert_eq!(seen.map(|s| s.0), tuner);
    assert_eq!(seen.map(|s| s.1), modes);
}

#[test]
// TRLC-LINKS: REQ-FW-079, REQ-FW-065
fn the_control_channel_moves_the_pedals() {
    let mut u = keyboard();
    u.app.preset.pedals[0].target = PedalTarget::Param(PIANO, 0);
    let top = u.app.open_at(PIANO).unwrap().params[0].max;
    let m = play(&mut u, cc(15, 1, 127));
    let moved: Vec<f32> = m.iter().map(|(_, o)| f32::from_bits(o[1])).collect();
    assert_eq!((moved, m[0].0), ([top].into(), op::PARAM_SET));
}

#[test]
// TRLC-LINKS: REQ-FW-079
fn a_program_change_needs_the_setting() {
    let mut u = keyboard();
    let program = Msg::Program { ch: 15, program: 7 };
    u.app.settings.routing.pc_receive = false;
    u.app.midi_in(Port::Din, program.clone());
    assert_eq!(u.app.preset_index, 0);
    u.app.settings.routing.pc_receive = true;
    u.app.midi_in(Port::Din, program);
    assert_eq!(u.app.preset_index, 7);
}

#[test]
// TRLC-LINKS: REQ-FW-076, REQ-FW-003
fn a_received_clock_starts_and_stops_the_drums() {
    let mut u = keyboard();
    u.app.settings.routing.clock_receive = true;
    let mut after = |m| {
        u.app.midi_in(Port::Din, m);
        u.app.engine.transport.play
    };
    assert_eq!(
        [Msg::Start, Msg::Stop, Msg::Continue].map(&mut after),
        [true, false, true]
    );
    u.app.settings.routing.clock_receive = false;
    u.app.midi_in(Port::Din, Msg::Stop);
    assert!(u.app.engine.transport.play);
    assert_eq!(u.app.engine.now.looper, LooperState::Empty);
}

#[test]
// TRLC-LINKS: REQ-FW-079, REQ-FW-098
fn the_control_channel_does_not_play_the_keys() {
    let mut u = keyboard();
    let on = Msg::NoteOn {
        ch: 15,
        note: 60,
        vel: 90,
    };
    assert!(play(&mut u, on.clone()).is_empty());
    assert!(play(&mut u, cc(15, 11, 127)).is_empty());
    u.app.settings.routing.keys_channel = ChannelSel::Ch(15);
    assert_eq!(play(&mut u, on)[0].0, op::NOTE_ON);
    assert_eq!(play(&mut u, cc(15, 11, 127))[0].0, op::CONTROL);
    assert!(play(&mut u, cc(15, 68, 0))
        .iter()
        .all(|m| m.0 != op::CONTROL));
}

#[test]
// TRLC-LINKS: REQ-FW-268
fn what_the_guitar_plays_goes_out_as_midi() {
    let mut u = keyboard();
    u.app.set_source_channel(3);
    let ch = 2;
    let on = |vel| Msg::NoteOn { ch, note: 60, vel };
    let bend = |value| Msg::PitchBend { ch, value };
    for (event, want) in [
        ((played::NOTE_ON, 60, 1.0), on(127)),
        ((played::NOTE_ON, 60, 0.001), on(1)),
        (
            (played::NOTE_OFF, 60, 0.0),
            Msg::NoteOff {
                ch,
                note: 60,
                vel: 0,
            },
        ),
        ((played::BEND, 0, 1.0), bend(12288)),
        ((played::BEND, 0, 9.0), bend(16383)),
        ((played::BEND, 0, 0.0), bend(8192)),
        ((played::CONTROL, 11, 1.0), cc(ch, 11, 127)),
    ] {
        u.app.take_out();
        u.app.source_event(0, event);
        assert_eq!(u.app.take_out().midi, [(Dest::Both, want)], "{event:?}");
    }
    u.app.set_source_channel(0);
    u.app.source_event(0, (played::NOTE_ON, 60, 1.0));
    assert!(u.app.take_out().midi.is_empty(), "off");
}

#[test]
// TRLC-LINKS: REQ-FW-078
fn received_messages_go_on_over_the_bridges() {
    let mut u = keyboard();
    let r = &mut u.app.settings.routing;
    (r.din_thru, r.din_to_usb, r.usb_to_din) = (true, false, true);
    let m = cc(4, 11, 3);
    u.app.take_out();
    u.app.midi_in(Port::Usb, m.clone());
    u.app.midi_in(Port::Din, m.clone());
    let sent = u.app.take_out().midi;
    assert_eq!(sent, [(Dest::Din, m.clone()), (Dest::Din, m.clone())]);
    u.app.settings.routing.din_thru = false;
    u.app.settings.routing.din_to_usb = true;
    u.app.midi_in(Port::Din, m.clone());
    assert_eq!(u.app.take_out().midi, [(Dest::Usb, m)]);
}

#[test]
// TRLC-LINKS: REQ-FW-009, REQ-FW-002
fn drums_and_keys_have_a_velocity_curve_each() {
    let mut u = keyboard();
    let hit = |u: &mut Unit, ch| {
        let on = play(
            u,
            Msg::NoteOn {
                ch,
                note: 40,
                vel: 64,
            },
        );
        f32::from_bits(on[0].1[2])
    };
    let [soft, hard] = [VelocityCurve::Soft, VelocityCurve::Hard].map(|c| c.apply(64));
    u.app.settings.velocity = VelocityCurve::Soft;
    u.app.preset.keys.velocity = VelocityCurve::Hard;
    assert_eq!([hit(&mut u, 9), hit(&mut u, 0)], [soft, hard]);
}

#[test]
// TRLC-LINKS: REQ-FW-079, REQ-FW-060
fn controllers_49_to_58_are_the_footswitches_in_every_mode() {
    let switches = (0..5).chain(6..11);
    for (mode, (n, fs)) in FsMode::ALL
        .into_iter()
        .flat_map(|m| (49..).zip(switches.clone()).map(move |s| (m, s)))
    {
        let after = |act: &dyn Fn(&mut Unit)| {
            let mut u = stage::stage();
            u.app.set_fs_mode(mode);
            let before = stage::state(&u.app);
            act(&mut u);
            stage::changes((&before, &stage::state(&u.app)))
        };
        let midi = after(&|u| u.app.midi_in(Port::Din, cc(15, n, 127)));
        let foot = after(&|u| u.press(Control::Fs(fs)));
        assert_eq!(midi, foot, "{mode:?}: controller {n}");
    }
}

/// Two notes of the source on DSP 1 sound on MIDI channel 3.
// TRLC-LINKS: REQ-FW-404, REQ-FW-405
fn guitar_sounds() -> Unit {
    let mut u = keyboard();
    u.app.set_source_channel(3);
    u.wait(20);
    for (kind, note) in [
        (played::NOTE_ON, 60),
        (played::NOTE_ON, 64),
        (played::NOTE_ON, 67),
        (played::NOTE_OFF, 64),
    ] {
        u.app.source_event(0, (kind, note, 1.0));
    }
    u.app.take_out();
    u
}

/// The ends of the notes that sound in [`guitar_sounds`].
// TRLC-LINKS: REQ-FW-404, REQ-FW-405
fn its_ends() -> [(Dest, Msg); 2] {
    let (ch, vel) = (2, 0);
    [60, 67].map(|note| (Dest::Both, Msg::NoteOff { ch, note, vel }))
}

#[test]
// TRLC-LINKS: REQ-FW-404
fn when_the_source_ends_all_its_notes_they_end_everywhere() {
    let mut u = guitar_sounds();
    u.app.preset.source.plays = Some(KEYS);
    u.app.reload();
    u.wait(20);
    u.app.take_out();
    let piano = (0..2).find(|d| u.app.engine.now.route.has_part(*d, KEYS));
    let from = 1 - piano.unwrap();
    u.app.source_event(from, (played::NOTE_ON, 60, 1.0));
    u.app.source_event(from, (played::NOTE_ON, 67, 1.0));
    u.app.take_out();
    u.app.source_event(from, (played::ALL_OFF, 0, 0.0));
    assert_eq!(u.app.take_out().midi, its_ends(), "and nothing else");
    let sent = &u.wait(10)[1 - from];
    assert_eq!(sent.last().unwrap(), &DspMsg::new(op::ALL_NOTES_OFF, &[1]));
    u.app.source_event(from, (played::ALL_OFF, 0, 0.0));
    let sent = u.app.take_out().midi;
    assert!(sent.iter().all(|m| *m == (Dest::Both, Msg::Clock)), "once");
}

#[test]
// TRLC-LINKS: REQ-FW-405
fn notes_on_midi_out_end_when_their_source_is_gone() {
    type Go = fn(&mut Unit);
    let gone: [(&str, Go); 3] = [
        ("another preset", |u| {
            u.app.load_preset(9);
            u.wait(100);
        }),
        ("a stop", |u| u.app.stopped(0)),
        ("another channel", |u| u.app.set_source_channel(0)),
    ];
    for (what, go) in gone {
        let mut u = guitar_sounds();
        go(&mut u);
        let sent = u.app.take_out().midi;
        let ends: Vec<_> = sent
            .into_iter()
            .filter(|m| m.1.channel() == Some(2))
            .collect();
        assert_eq!(ends, its_ends(), "{what}");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-405, REQ-FW-268
fn until_the_change_the_source_plays_by_the_preset_that_plays() {
    let mut u = guitar_sounds();
    u.app.load_preset(9);
    u.app.source_event(0, (played::NOTE_ON, 70, 1.0));
    u.app.source_event(0, (played::NOTE_OFF, 70, 0.0));
    let on_channel = |m: &(Dest, Msg)| m.1.channel() == Some(2);
    assert_eq!(
        u.app
            .take_out()
            .midi
            .iter()
            .filter(|m| on_channel(m))
            .count(),
        2
    );
}
