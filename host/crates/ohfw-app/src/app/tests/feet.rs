// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Every function of a footswitch, and the switches of each mode.
use super::*;
use crate::app::{Dest, Sys};
use crate::engine::wire::{op, LooperState};
use crate::midi::Msg;

/// A unit with a drive and drums whose first footswitch has the function `f`.
// TRLC-LINKS: REQ-FW-060
fn with(f: FsFunc) -> Unit {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.add(DRUMS, &samples::DRUMS);
    u.wait(20);
    u.app.preset.fs[0] = f;
    u.app.take_out();
    u
}

/// Press the first footswitch; what the DSPs hear of operation `o`, without the tag.
// TRLC-LINKS: REQ-FW-060
fn press(u: &mut Unit, o: u8) -> Vec<Vec<u32>> {
    u.press(Control::Fs(0));
    heard(u, o)
}

// TRLC-LINKS: REQ-FW-060
fn heard(u: &mut Unit, o: u8) -> Vec<Vec<u32>> {
    let all = u.wait(10).concat();
    let mine = all.into_iter().filter(|m| m.op == o);
    mine.map(|m| m.operands[1..].to_vec()).collect()
}

/// The values a control was moved to.
// TRLC-LINKS: REQ-FW-060
fn values(u: &mut Unit) -> Vec<f32> {
    let all = heard(u, op::PARAM_SET);
    all.iter().map(|o| f32::from_bits(o[1])).collect()
}

const DRIVE: At = (GUITAR, 0);

#[test]
// TRLC-LINKS: REQ-FW-060
fn a_block_turns_off_and_on() {
    let mut u = with(FsFunc::Block(DRIVE));
    assert_eq!(press(&mut u, op::BYPASS), [[1]]);
    assert!(!u.app.preset.is_on(DRIVE));
    assert_eq!(press(&mut u, op::BYPASS), [[0]]);
}

#[test]
// TRLC-LINKS: REQ-FW-060
fn a_held_control_is_at_the_top_until_the_switch_is_let_go() {
    for mode in [FsMode::Stomp, FsMode::Snapshot, FsMode::Sequencer] {
        let mut u = with(FsFunc::Hold(DRIVE, 0));
        let (value, top) = (u.app.preset.value(DRIVE, 0), {
            let open = u.app.open_at(DRIVE).unwrap();
            open.params[0].max
        });
        assert!(value < top);
        u.app.switch(Control::Fs(0), SwEv::Press);
        assert_eq!(values(&mut u), [top]);
        u.app.set_fs_mode(mode);
        u.app.switch(Control::Fs(0), SwEv::Release);
        assert_eq!(values(&mut u), [value], "let go in {mode:?}");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-060, REQ-FW-007
fn a_snapshot_is_recalled() {
    let mut u = with(FsFunc::Snapshot(5));
    u.press(Control::Fs(0));
    assert_eq!(u.app.preset.snapshot, 5);
}

#[test]
// TRLC-LINKS: REQ-FW-060, REQ-FW-074
fn each_looper_command_reaches_the_looper() {
    let want: [&[u32]; 7] = [
        &[1, 0],
        &[3, 0],
        &[9, 0],
        &[5, 0],
        &[7, 1],
        &[8, 1],
        &[6, 0],
    ];
    for (c, want) in LooperCmd::ALL.into_iter().zip(want) {
        let mut u = with(FsFunc::Looper(c));
        assert_eq!(press(&mut u, op::COMMAND), [want], "{c:?}");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-060, REQ-FW-074
fn record_and_play_go_on_from_the_state_of_the_loop() {
    use LooperState::*;
    for (state, record, play) in [
        (Empty, 1, 3),
        (Recording, 3, 4),
        (Playing, 2, 4),
        (Overdubbing, 3, 4),
        (Stopped, 1, 3),
    ] {
        for (c, want) in [
            (LooperCmd::RecordOverdub, record),
            (LooperCmd::PlayStop, play),
        ] {
            let mut u = with(FsFunc::Looper(c));
            u.app.engine.now.looper = state;
            assert_eq!(press(&mut u, op::COMMAND), [[want, 0]], "{c:?} {state:?}");
        }
    }
}

#[test]
// TRLC-LINKS: REQ-FW-060, REQ-FW-064
fn a_controller_goes_out_with_two_values_in_turn() {
    let mut u = with(FsFunc::Cc {
        cc: 80,
        on: 100,
        off: 7,
    });
    u.press(Control::Fs(0));
    u.press(Control::Fs(0));
    let sent = u.app.take_out().midi;
    let want = [100, 7].map(|value| {
        (
            Dest::Both,
            Msg::Control {
                ch: 15,
                cc: 80,
                value,
            },
        )
    });
    assert_eq!(sent, want);
}

#[test]
// TRLC-LINKS: REQ-FW-060, REQ-FW-064
fn a_controller_starts_with_its_first_value_in_a_new_preset() {
    let mut u = with(FsFunc::Cc {
        cc: 80,
        on: 100,
        off: 7,
    });
    u.press(Control::Fs(0));
    assert_eq!(u.app.foot.cc_on, 1);
    u.app.load_preset(1);
    assert_eq!(u.app.foot.cc_on, 0);
}

#[test]
// TRLC-LINKS: REQ-FW-060, REQ-FW-072, REQ-FW-070
fn tap_and_tuner() {
    let mut u = with(FsFunc::Tap);
    for _ in 0..4 {
        u.press(Control::Fs(0));
        u.wait(400);
    }
    assert!((u.app.time.bpm - 150.0).abs() < 1.0, "{}", u.app.time.bpm);
    let mut u = with(FsFunc::Tuner);
    u.press(Control::Fs(0));
    assert_eq!(u.app.nav.page, Page::Tuner);
    u.press(Control::Fs(0));
    assert_eq!(u.app.nav.page, Page::Home);
}

#[test]
// TRLC-LINKS: REQ-FW-060
fn presets_go_up_and_down_and_round_the_ends() {
    let last = PRESETS - 1;
    for (f, from, to) in [
        (FsFunc::PresetUp, 4, 5),
        (FsFunc::PresetUp, last, 0),
        (FsFunc::PresetDown, 4, 3),
        (FsFunc::PresetDown, 0, last),
    ] {
        let mut u = Unit::new();
        u.app.load_preset(from);
        u.app.preset.fs[0] = f;
        u.press(Control::Fs(0));
        assert_eq!(u.app.preset_index, to, "{f:?} from {from}");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-060
fn the_amp_contacts_close_and_open() {
    let mut u = with(FsFunc::ExtAmp(2));
    u.app.settings.has_amp = true;
    u.press(Control::Fs(0));
    u.press(Control::Fs(0));
    assert_eq!(contacts(&mut u), [2, 0]);
}

/// What the contacts of the EXT AMP jack were told.
// TRLC-LINKS: REQ-FW-390
fn contacts(u: &mut Unit) -> Vec<u8> {
    let sys = u.app.take_out().sys.into_iter();
    let told = sys.filter_map(|s| match s {
        Sys::ExtAmp(m) => Some(m),
        _ => None,
    });
    told.collect()
}

#[test]
// TRLC-LINKS: REQ-FW-390
fn the_amp_contacts_stay_open_for_a_pedal() {
    let mut u = with(FsFunc::ExtAmp(3));
    u.press(Control::Fs(0));
    assert_eq!((contacts(&mut u), u.app.foot.ext_amp), (Vec::new(), 0));
    assert!(u.message().contains("set to a pedal"), "{}", u.message());
}

#[test]
// TRLC-LINKS: REQ-FW-390
fn closed_amp_contacts_open_when_the_jack_gets_a_pedal() {
    let ways: [fn(&mut Unit); 2] = [
        |u| {
            u.app.open(Page::Pedals);
            u.choose("EXT AMP jack");
        },
        |u| u.app.factory_reset(),
    ];
    for way in ways {
        let mut u = with(FsFunc::ExtAmp(3));
        u.app.settings.has_amp = true;
        u.press(Control::Fs(0));
        way(&mut u);
        assert_eq!(contacts(&mut u), [3, 0]);
        assert!(!u.app.settings.has_amp);
    }
}

#[test]
// TRLC-LINKS: REQ-FW-060, REQ-FW-003
fn the_drums_start_and_stop() {
    let mut u = with(FsFunc::Play);
    let first = press(&mut u, op::TRANSPORT)[0][0];
    let second = press(&mut u, op::TRANSPORT)[0][0];
    assert_eq!((first & 1, second & 1), (1, 0));
}

#[test]
// TRLC-LINKS: REQ-FW-060
fn a_switch_without_a_function_does_nothing() {
    let mut u = with(FsFunc::None);
    let before = u.app.preset.clone();
    u.press(Control::Fs(0));
    assert!(u.wait(10).concat().is_empty());
    assert_eq!(u.app.preset, before);
}

// ------------------------------------------------------------ the modes

/// The unit in sequencer mode with a pattern of 16 steps.
// TRLC-LINKS: REQ-FW-003
fn sequencer() -> Unit {
    let mut u = with(FsFunc::None);
    u.app.set_fs_mode(FsMode::Sequencer);
    u.app.set_steps(16);
    u
}

/// The steps of the lane that sound.
// TRLC-LINKS: REQ-FW-003
fn steps(u: &Unit) -> Vec<usize> {
    let lane = u.app.pattern().vel[u.app.seq.lane as usize];
    (0..16).filter(|s| lane[*s] > 0).collect()
}

#[test]
// TRLC-LINKS: REQ-FW-003, REQ-FW-060
fn eight_switches_are_the_steps_of_the_half_that_is_shown() {
    for half in [0, 8] {
        for (n, step) in [0, 1, 2, 3, 6, 7, 8, 9].into_iter().zip(0..) {
            let mut u = sequencer();
            u.app.seq.step = half as u8;
            let before = steps(&u);
            u.press(Control::Fs(n));
            let after = steps(&u);
            let changed = |s: &usize| before.contains(s) != after.contains(s);
            let changed: Vec<usize> = (0..16).filter(changed).collect();
            assert_eq!(changed, [half + step], "footswitch {n}");
        }
    }
}

#[test]
// TRLC-LINKS: REQ-FW-003, REQ-FW-060
fn the_fifth_switches_are_lane_half_and_play() {
    let mut u = sequencer();
    u.app.switch(Control::Fs(4), SwEv::Hold);
    assert_eq!(u.app.seq.lane, LANES as u8 - 1, "the one before the first");
    u.app.switch(Control::Fs(4), SwEv::Tap);
    assert_eq!(u.app.seq.lane, 0);
    u.app.switch(Control::Fs(10), SwEv::Hold);
    assert_eq!(u.app.seq.step, 8);
    u.app.switch(Control::Fs(10), SwEv::Hold);
    assert_eq!((u.app.seq.step, u.app.engine.transport.play), (0, false));
}

#[test]
// TRLC-LINKS: REQ-FW-060, REQ-FW-074
fn in_looper_mode_the_switches_are_the_commands() {
    let mut u = with(FsFunc::None);
    u.app.switch(Control::Fs(5), SwEv::Hold);
    assert_eq!(u.app.foot.mode, FsMode::Looper);
    let ops: Vec<u32> = [0, 1, 2, 3, 4, 6, 7, 8]
        .into_iter()
        .flat_map(|n| {
            u.press(Control::Fs(n));
            heard(&mut u, op::COMMAND)
        })
        .map(|o| o[0])
        .collect();
    assert_eq!(ops, [1, 3, 9, 5, 7, 8, 6]);
    u.app.switch(Control::Fs(5), SwEv::Hold);
    assert_eq!(u.app.foot.mode, FsMode::Stomp);
}

#[test]
// TRLC-LINKS: REQ-FW-060, REQ-FW-091
fn the_mode_switch_goes_round_and_the_sequencer_needs_drums() {
    let round = |u: &mut Unit| -> Vec<FsMode> {
        let next = |_| {
            u.press(Control::Fs(5));
            u.app.foot.mode
        };
        (0..5).map(next).collect()
    };
    use FsMode::*;
    let mut u = with(FsFunc::None);
    assert_eq!(round(&mut u), [Snapshot, Preset, Looper, Sequencer, Stomp]);
    assert_eq!(
        round(&mut Unit::new())[..4],
        [Snapshot, Preset, Looper, Stomp]
    );
}

#[test]
// TRLC-LINKS: REQ-FW-060
fn a_bank_has_eight_presets_and_two_switches_for_the_next_banks() {
    use crate::app::foot::bank_preset;
    let of = |cur| -> Vec<u16> { (0..10).map(|k| bank_preset(cur, k)).collect() };
    let last = PRESETS - 8;
    assert_eq!(of(3), [8, 0, 1, 2, 3, last, 4, 5, 6, 7]);
    assert_eq!(of(last)[0], 0);
}

#[test]
// TRLC-LINKS: REQ-FW-060
fn touch_selects_and_the_toe_switches_what_the_pedal_moves() {
    let mut u = with(FsFunc::Block(DRIVE));
    assert_eq!(u.app.nav.sel, (DRUMS, 0));
    u.app.open(Page::Menu);
    u.app.switch(Control::Touch(0), SwEv::Press);
    assert_eq!((u.app.nav.sel, u.app.nav.page), (DRIVE, Page::Home));
    u.app.preset.pedals[0].target = PedalTarget::Param(DRIVE, 0);
    u.app.switch(Control::Toe, SwEv::Press);
    assert!(!u.app.preset.is_on(DRIVE));
    u.app.preset.pedals[0].target = PedalTarget::None;
    u.app.switch(Control::Toe, SwEv::Press);
    assert_eq!(u.app.nav.page, Page::Tuner);
}
