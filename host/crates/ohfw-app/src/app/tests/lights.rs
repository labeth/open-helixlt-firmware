// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! What the lights and labels of the footswitches say.
use super::*;
use crate::app::leds::{Foot, Led};
use crate::engine::LooperState;

const RED: u32 = 0xFF0000;
const GREEN: u32 = 0x00FF00;
const YELLOW: u32 = 0xFFFF00;
const WHITE: u32 = 0xFFFFFF;

/// The ten switches of the mode, FS1 to FS5 and FS7 to FS11.
// TRLC-LINKS: REQ-FW-064
fn ten(u: &Unit) -> Vec<Foot> {
    let all = u.app.feet().into_iter().enumerate();
    all.filter(|(n, _)| *n != 5 && *n != 11)
        .map(|f| f.1)
        .collect()
}

/// Which of the ten are lit, and in which colour.
// TRLC-LINKS: REQ-FW-064
fn lit(u: &Unit) -> Vec<(usize, u32)> {
    let all = ten(u).into_iter().enumerate();
    let on = all.filter(|(_, f)| f.led != Led::OFF);
    on.map(|(k, f)| (k, f.led.color)).collect()
}

#[test]
// TRLC-LINKS: REQ-FW-064
fn a_colour_is_lit_in_the_nearest_one_the_panel_has() {
    assert_eq!(Led::on(0x80_7F_FF).color, 0xFF_00_FF);
    assert_eq!(Led::on(0x7F_80_00).color, 0x00_FF_00);
}

#[test]
// TRLC-LINKS: REQ-FW-064, REQ-FW-060
fn a_stomp_switch_is_lit_while_its_function_is_on() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.app.preset.fs = [FsFunc::None; 12];
    u.app.settings.has_amp = true;
    let cc = FsFunc::Cc {
        cc: 7,
        on: 1,
        off: 0,
    };
    for (n, f) in [
        (0, FsFunc::Block((GUITAR, 0))),
        (1, FsFunc::Snapshot(2)),
        (2, cc),
        (3, FsFunc::ExtAmp(2)),
        (4, FsFunc::Play),
    ] {
        u.app.preset.fs[n] = f;
    }
    let on = |u: &Unit| lit(u).into_iter().map(|l| l.0).collect::<Vec<_>>();
    assert_eq!(on(&u), [0]);
    for n in 1..5 {
        u.press(Control::Fs(n));
    }
    assert_eq!(on(&u), [0, 1, 2, 3, 4]);
    for n in [0, 2, 3, 4] {
        u.press(Control::Fs(n));
    }
    assert_eq!(on(&u), [1]);
}

#[test]
// TRLC-LINKS: REQ-FW-064, REQ-FW-060
fn the_labels_say_what_a_switch_does() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    let cc = FsFunc::Cc {
        cc: 7,
        on: 1,
        off: 0,
    };
    for (f, label) in [
        (FsFunc::Block((GUITAR, 0)), "Green Drive"),
        (FsFunc::Hold((GUITAR, 0), 1), "Hold Green Drive"),
        (FsFunc::Snapshot(2), "Snapshot 3"),
        (FsFunc::Looper(LooperCmd::Undo), "Undo"),
        (cc, "CC 7"),
        (FsFunc::Tap, "Tap"),
        (FsFunc::Tuner, "Tuner"),
        (FsFunc::PresetUp, "Preset up"),
        (FsFunc::PresetDown, "Preset down"),
        (FsFunc::ExtAmp(1), "Ext amp"),
        (FsFunc::Play, "Play drums"),
        (FsFunc::None, ""),
    ] {
        assert_eq!(u.app.fs_text(f), label);
    }
}

#[test]
// TRLC-LINKS: REQ-FW-064, REQ-FW-007
fn the_snapshot_in_use_is_lit() {
    let mut u = Unit::new();
    u.app.set_fs_mode(FsMode::Snapshot);
    u.app.select_snapshot(6);
    assert_eq!(lit(&u), [(6, GREEN)]);
    let feet = ten(&u);
    assert_eq!(feet[6].label, u.app.preset.snapshots[6].name);
    assert_eq!(feet[9].label, "");
}

#[test]
// TRLC-LINKS: REQ-FW-064
fn the_presets_of_the_bank_are_named_and_the_loaded_one_is_lit() {
    let mut u = Unit::new();
    u.app.set_fs_mode(FsMode::Preset);
    u.app.load_preset(12);
    u.app.names[8] = "Clean".into();
    assert_eq!(lit(&u), [(6, RED)]);
    let labels: Vec<String> = ten(&u).into_iter().map(|f| f.label).collect();
    assert_eq!(labels[..2], ["Bank up", "009 Clean"]);
    assert_eq!(labels[5], "Bank down");
    assert!(labels[9].starts_with("016"));
}

#[test]
// TRLC-LINKS: REQ-FW-064, REQ-FW-074
fn the_looper_shows_what_it_does() {
    let mut u = Unit::new();
    u.app.set_fs_mode(FsMode::Looper);
    for (state, want) in [
        (LooperState::Empty, &[][..]),
        (LooperState::Recording, &[(0, RED)]),
        (LooperState::Overdubbing, &[(0, YELLOW), (1, GREEN)]),
        (LooperState::Playing, &[(1, GREEN)]),
        (LooperState::Stopped, &[]),
    ] {
        u.app.engine.now.looper = state;
        assert_eq!(lit(&u), want, "{state:?}");
    }
    let labels = ten(&u).into_iter().map(|f| f.label);
    let commands = LooperCmd::ALL.iter().map(|c| c.name());
    assert!(labels.eq(commands.chain([""; 3])));
}

#[test]
// TRLC-LINKS: REQ-FW-064, REQ-FW-003, REQ-FW-270
fn the_sequencer_shows_steps_lane_and_play() {
    let mut u = Unit::new();
    u.add(DRUMS, &samples::DRUMS);
    u.app.set_steps(12);
    u.app.preset.drums.patterns[0].vel = [[0; MAX_STEPS]; LANES];
    u.app.preset.drums.patterns[0].vel[0][9] = 100;
    u.app.preset.drums.patterns[0].vel[0][13] = 100;
    u.app.set_fs_mode(FsMode::Sequencer);
    assert_eq!(lit(&u), [(4, RED)], "the lane");
    u.app.seq.step = 8;
    assert_eq!(lit(&u), [(1, RED), (4, RED)], "step 14 is behind the end");
    assert_eq!(ten(&u)[1].label, "Step 10");
    u.app.set_playing(true);
    u.app.readings.step = Some(8);
    assert_eq!(lit(&u), [(0, WHITE), (1, RED), (4, RED), (9, GREEN)]);
    assert_eq!(ten(&u)[9].label, "Stop");
    u.app.preset.drums.notes[0] = 3;
    assert_eq!(ten(&u)[4].label, "Note 3");
}

#[test]
// TRLC-LINKS: REQ-FW-064, REQ-FW-070
fn in_the_tuner_the_switches_are_a_scale() {
    let mut u = Unit::new();
    for (cents, at, color) in [
        (-49.0, 0, RED),
        (-20.0, 1, RED),
        (-2.9, 2, GREEN),
        (2.9, 2, GREEN),
        (3.1, 2, RED),
        (20.0, 3, RED),
        (49.0, 4, RED),
    ] {
        u.app.open(Page::Tuner);
        u.hears(&[(from_a(cents), 0.98); 5]);
        assert_eq!(lit(&u), [(at, color), (at + 5, color)], "{cents}");
    }
    assert_eq!(u.app.leds()[11], Led::on(WHITE));
}

#[test]
// TRLC-LINKS: REQ-FW-064, REQ-FW-072
fn the_tap_switch_blinks_with_the_beat() {
    let mut u = Unit::new();
    u.app.set_tempo(120.0);
    let tap = u.app.leds()[11];
    assert_eq!((tap.color, tap.blink), (RED, 500));
    for (m, color) in FsMode::ALL
        .into_iter()
        .zip([0x0000FF, GREEN, RED, YELLOW, WHITE])
    {
        u.app.set_fs_mode(m);
        let f = &u.app.feet()[5];
        assert_eq!((f.label.as_str(), f.led), (m.name(), Led::on(color)));
    }
}
