// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
use super::*;
use crate::engine::place::Tool;
use crate::engine::wire::{self, op, played};
use crate::engine::LooperState;
use crate::midi::{Msg, Port};

// TRLC-LINKS: REQ-FW-002
fn on(ch: u8, note: u8) -> Msg {
    Msg::NoteOn { ch, note, vel: 100 }
}
// TRLC-LINKS: REQ-FW-002
fn off(ch: u8, note: u8) -> Msg {
    Msg::NoteOff { ch, note, vel: 0 }
}
// TRLC-LINKS: REQ-FW-079
fn cc(ch: u8, cc: u8, value: u8) -> Msg {
    Msg::Control { ch, cc, value }
}

/// A unit that plays guitar, keys and drums.
// TRLC-LINKS: REQ-FW-004
fn band() -> Unit {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::GATE);
    u.add(KEYS, &samples::PIANO);
    u.add(DRUMS, &samples::DRUMS);
    u.wait(20);
    u
}

#[test]
// TRLC-LINKS: REQ-FW-002
fn the_sustain_pedal_holds_notes_until_it_is_let_go() {
    let mut u = band();
    u.app.midi_in(Port::Din, on(0, 60));
    u.app.midi_in(Port::Din, cc(0, 64, 127));
    u.app.midi_in(Port::Din, off(0, 60));
    let m = u.wait(10);
    assert_eq!((count(&m, op::NOTE_ON), count(&m, op::NOTE_OFF)), (1, 0));
    // a pedal that moves counts as down from the middle on
    let mut ends = |value| {
        u.app.midi_in(Port::Din, cc(0, 64, value));
        count(&u.wait(10), op::NOTE_OFF)
    };
    assert_eq!([64, 63].map(&mut ends), [0, 1]);
}

#[test]
// TRLC-LINKS: REQ-FW-009
fn the_drum_channel_plays_the_drums_with_its_own_notes() {
    let mut u = band();
    u.app.midi_in(Port::Usb, on(9, 49));
    let m = u.wait(10);
    let hit = m.iter().flatten().find(|m| m.op == op::NOTE_ON).unwrap();
    assert_eq!(hit.operands[1..3], [DRUMS as u32, 49]);
}

#[test]
// TRLC-LINKS: REQ-FW-002
fn the_highest_note_can_be_played() {
    let mut u = band();
    u.app.midi_in(Port::Din, on(0, 127));
    assert_eq!(count(&u.wait(10), op::NOTE_ON), 1);
}

#[test]
// TRLC-LINKS: REQ-FW-002, REQ-FW-061
fn notes_beyond_the_keyboard_are_left_out() {
    let mut u = band();
    u.app.set_octave(3);
    u.app.midi_in(Port::Din, on(0, 100));
    u.app.set_octave(-3);
    u.app.midi_in(Port::Din, on(0, 5));
    assert_eq!(count(&u.wait(10), op::NOTE_ON), 0);
}

#[test]
// TRLC-LINKS: REQ-FW-062, REQ-FW-071
fn a_push_of_the_joystick_leaves_the_tuner() {
    let mut u = band();
    u.app.midi_in(Port::Din, cc(15, 68, 0));
    u.press(Control::JoyPush);
    assert_ne!(u.app.nav.page, Page::Tuner);
}

#[test]
// TRLC-LINKS: REQ-FW-079
fn the_control_channel_works_the_unit() {
    let mut u = band();
    u.app.midi_in(Port::Din, cc(15, 69, 3));
    assert_eq!(u.app.preset.snapshot, 3);
    u.app.midi_in(Port::Din, cc(15, 68, 0));
    assert_eq!(u.app.nav.page, Page::Tuner);
    u.app.midi_in(Port::Din, cc(15, 68, 0));
    u.app.midi_in(Port::Din, cc(15, 67, 127));
    assert_eq!(u.app.foot.mode, FsMode::Looper);
    let m = Msg::Program { ch: 15, program: 7 };
    u.app.midi_in(Port::Din, m);
    assert_eq!(u.app.preset_index, 7);
}

#[test]
// TRLC-LINKS: REQ-FW-007
fn a_snapshot_changes_only_what_differs() {
    let mut u = band();
    u.app.select_snapshot(1);
    u.wait(10);
    u.app.toggle_block((GUITAR, 0));
    u.app.encoder(Enc::Knob(0), 4);
    u.wait(10);
    u.app.select_snapshot(0);
    let m = u.wait(10);
    assert_eq!(count(&m, op::BYPASS), 1);
    assert!(u.app.preset.is_on((GUITAR, 0)));
}

#[test]
// TRLC-LINKS: REQ-FW-060
fn footswitches_do_what_their_mode_says() {
    let mut u = band();
    assert!(u.app.preset.is_on((GUITAR, 0)));
    u.press(Control::Fs(0));
    assert!(!u.app.preset.is_on((GUITAR, 0)));
    u.press(Control::Fs(5));
    u.press(Control::Fs(2));
    assert_eq!(u.app.preset.snapshot, 2);
    u.press(Control::Fs(5));
    u.press(Control::Fs(0));
    assert_eq!(u.app.preset_index, 8, "the next bank");
    u.press(Control::Fs(3));
    assert_eq!(u.app.preset_index, 10);
}

#[test]
// TRLC-LINKS: REQ-FW-003, REQ-FW-060
fn the_sequencer_is_worked_with_the_feet() {
    let mut u = band();
    u.app.set_fs_mode(FsMode::Sequencer);
    let old = u.app.pattern().vel[0][1];
    u.press(Control::Fs(1));
    assert_ne!(u.app.pattern().vel[0][1], old);
    u.press(Control::Fs(4));
    assert_eq!(u.app.seq.lane, 1);
    u.press(Control::Fs(10));
    assert!(u.app.engine.transport.play);
    assert_eq!(u.app.feet()[10].label, "Stop");
}

#[test]
// TRLC-LINKS: REQ-FW-270
fn a_lane_plays_the_note_the_player_gives_it() {
    let mut u = band();
    u.app.open(Page::Sequencer);
    u.wait(10);
    u.app.encoder(Enc::Knob(5), 1);
    assert_eq!(u.app.preset.drums.notes[0], LANE_NOTES[0] + 1);
    let m = u.wait(10);
    let notes = m[0].iter().find(|m| m.op == op::SEQ_NOTES).unwrap();
    assert_eq!(notes.operands[1], LANE_NOTES[0] as u32 + 1);
}

#[test]
// TRLC-LINKS: REQ-FW-003
fn patterns_are_added_and_put_in_order() {
    let mut u = band();
    u.app.open(Page::Sequencer);
    u.app.encoder(Enc::Knob(2), 2);
    assert_eq!(u.app.preset.drums.patterns.len(), 3);
    u.press(Control::KnobPush(2));
    assert_eq!(u.app.preset.drums.chain, [2]);
    u.press(Control::KnobPush(3));
    assert!(u.app.preset.drums.chain.is_empty());
}

#[test]
// TRLC-LINKS: REQ-FW-004
fn the_mixer_page_sets_level_pan_and_mute() {
    let mut u = band();
    u.app.open(Page::Mixer);
    u.app.encoder(Enc::Knob(1), -4);
    u.app.encoder(Enc::Knob(4), 5);
    u.press(Control::KnobPush(1));
    let s = u.app.preset.mixer[1];
    assert!(s.level_db < 0.0 && s.pan > 0.0 && s.mute);
}

#[test]
// TRLC-LINKS: REQ-FW-268
fn the_guitar_plays_the_keys_and_midi_out() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::TRACKER);
    u.add(KEYS, &samples::PIANO);
    u.app.open(Page::Route);
    u.app.encoder(Enc::Knob(0), 1);
    u.app.encoder(Enc::Knob(1), 3);
    assert_eq!(u.app.preset.source.plays, Some(KEYS));
    u.wait(10);
    u.app.take_out();
    u.app.source_event(0, (played::NOTE_ON, 64, 0.5));
    u.app.source_event(0, (played::BEND, 0, -2.0));
    let out = u.app.take_out().midi;
    assert_eq!(
        out[0].1,
        Msg::NoteOn {
            ch: 2,
            note: 64,
            vel: 63
        }
    );
    assert_eq!(out[1].1, Msg::PitchBend { ch: 2, value: 0 });
}

#[test]
// TRLC-LINKS: REQ-FW-070, REQ-FW-071
fn leaving_the_page_ends_the_tuner() {
    let mut u = band();
    u.app.switch(Control::Fs(11), SwEv::Hold);
    assert_eq!(u.app.nav.page, Page::Tuner);
    u.hears(&[(440.0, 0.98); 2]);
    assert_eq!(u.app.readings.tuner.shown, Shown::Rings(440.0));
    u.press(Control::Home);
    assert_eq!(u.app.nav.page, Page::Home);
    assert_eq!(u.app.readings.tuner.shown, Shown::Nothing);
    assert_eq!(count(&u.wait(10), op::COMMAND), 1);
}

#[test]
// TRLC-LINKS: REQ-FW-092, REQ-FW-099
fn a_song_is_played_step_by_step_and_left() {
    let mut u = Unit::new();
    u.app.open(Page::Songs);
    u.press(Control::JoyPush);
    assert_eq!(
        (u.app.song, u.app.foot.mode),
        (Some((0, 0)), FsMode::Preset)
    );
    u.press(Control::Fs(1));
    assert_eq!(u.app.preset.snapshot, 1);
    u.choose("Leave the song");
    assert_eq!(u.app.song, None);
}

#[test]
// TRLC-LINKS: REQ-FW-064
fn the_lights_show_only_colours_the_panel_has() {
    let mut u = band();
    u.app.engine.now.looper = LooperState::Overdubbing;
    for m in FsMode::ALL {
        u.app.set_fs_mode(m);
        for l in u.app.leds() {
            let ch = [l.color >> 16, l.color >> 8 & 0xFF, l.color & 0xFF];
            assert!(ch.iter().all(|c| *c == 0 || *c == 0xFF), "{m:?} {l:?}");
        }
    }
}

#[test]
// TRLC-LINKS: REQ-FW-077, REQ-FW-076
fn the_clock_is_sent_unless_one_is_received() {
    let mut u = Unit::new();
    u.app.take_out();
    u.wait(500);
    let clocks = |u: &mut Unit| u.app.take_out().midi.len();
    // 24 to the beat at 120 BPM
    assert!((23..=25).contains(&clocks(&mut u)));
    u.app.settings.routing.clock_receive = true;
    u.app.settings.routing.din_to_usb = false;
    for _ in 0..50 {
        u.app.midi_in(Port::Din, Msg::Clock);
        u.wait(10);
    }
    assert!(clocks(&mut u) <= 3);
    assert!((u.app.time.bpm - 250.0).abs() < 1.0, "{}", u.app.time.bpm);
}

/// A unit with a drive on DSP 1 whose sounds leave `left` cycles on each DSP.
// TRLC-LINKS: REQ-FW-135
fn nearly_full(left: u32) -> Unit {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.app.engine.now.split.loads.iter_mut().for_each(|l| {
        l.cycles = soundpack::limits::FULL - left;
    });
    u
}

/// The messages with this operation that a DSP gets now.
// TRLC-LINKS: REQ-FW-135
fn sent(u: &mut Unit, (dsp, o): (usize, u8)) -> Vec<wire::Msg> {
    let mut all = u.wait(10);
    let mine = core::mem::take(&mut all[dsp]);
    mine.into_iter().filter(|m| m.op == o).collect()
}

#[test]
// TRLC-LINKS: REQ-FW-135
fn the_looper_starts_only_when_there_is_time_for_it() {
    let looper = Tool::Looper.cost().1;
    let mut u = nearly_full(looper - 1);
    u.app.looper(LooperCmd::RecordOverdub);
    assert_eq!(
        u.message(),
        "No processor time for the looper: remove a sound"
    );
    assert!(sent(&mut u, (1, op::COMMAND)).is_empty());
    let mut u = nearly_full(looper);
    u.app.looper(LooperCmd::RecordOverdub);
    assert_eq!(sent(&mut u, (1, op::COMMAND)).len(), 1);
}

#[test]
// TRLC-LINKS: REQ-FW-135, REQ-FW-075
fn the_metronome_shares_the_time_with_a_loop() {
    let (looper, click) = (Tool::Looper.cost().1, Tool::Metronome.cost().1);
    let mut u = nearly_full(looper + click - 1);
    u.app.set_metronome(true);
    assert!(u.app.time.metronome, "alone it fits");
    u.app.set_metronome(false);
    u.app.engine.now.looper = LooperState::Playing;
    u.app.set_metronome(true);
    assert!(!u.app.time.metronome);
    assert_eq!(
        u.message(),
        "No processor time for the metronome: remove a sound"
    );
}

#[test]
// TRLC-LINKS: REQ-FW-003, REQ-FW-061
fn the_sequencer_moves_round_its_lanes_and_steps() {
    let mut u = band();
    u.app.set_steps(12);
    u.app.move_step(-1);
    assert_eq!(u.app.seq.step, 11);
    u.app.move_step(2);
    u.app.move_lane(LANES as i32 + 1);
    assert_eq!((u.app.seq.step, u.app.seq.lane), (1, 1));
    u.app.seq.step = 11;
    u.app.set_steps(4);
    assert_eq!(u.app.seq.step, 3, "the last one there is");
    u.app.toggle_step();
    assert_eq!(u.app.pattern().vel[1][3], 100);
}

#[test]
// TRLC-LINKS: REQ-FW-072, REQ-FW-061
fn the_preset_keeps_the_tempo_the_player_turns() {
    let mut u = band();
    u.wait(10);
    u.app.turn_tempo(90.0);
    let m = u.wait(10);
    let sent = m[1].iter().find(|m| m.op == op::TRANSPORT).unwrap();
    assert_eq!(f32::from_bits(sent.operands[2]), 90.0);
    assert_eq!((u.app.preset.tempo, u.app.dirty), (90.0, true));
    u.app.turn_tempo(9999.0);
    assert!(u.app.preset.tempo <= 300.0);
}

#[test]
// TRLC-LINKS: REQ-FW-077, REQ-FW-003
fn play_and_stop_go_to_midi_out_once() {
    let mut u = band();
    u.app.settings.routing.clock_send = true;
    u.app.take_out();
    [true, true, false]
        .into_iter()
        .for_each(|p| u.app.set_playing(p));
    let sent = u.app.take_out().midi;
    let sent: Vec<Msg> = sent.into_iter().map(|(_, m)| m).collect();
    assert_eq!(sent, [Msg::Start, Msg::Stop]);
}

#[test]
// TRLC-LINKS: REQ-FW-407, REQ-FW-077
fn a_start_from_outside_does_not_go_back() {
    let mut u = band();
    let r = &mut u.app.settings.routing;
    (r.clock_send, r.clock_receive) = (true, true);
    (r.din_thru, r.din_to_usb, r.usb_to_din) = (false, false, true);
    let mut out = |from, m: Msg| {
        u.app.take_out();
        u.app.midi_in(from, m);
        u.app.take_out().midi
    };
    for m in [Msg::Start, Msg::Stop, Msg::Continue, Msg::Stop] {
        assert_eq!(out(Port::Din, m.clone()), [], "{m:?} is not sent back");
        let over = [(Dest::Din, m.clone())];
        assert_eq!(out(Port::Usb, m), over, "over the bridge once, as it came");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-407, REQ-FW-073
fn a_clock_that_stops_leaves_the_metronome_of_the_player() {
    let mut u = band();
    let r = &mut u.app.settings.routing;
    (r.clock_send, r.clock_receive, r.din_to_usb) = (true, true, false);
    u.app.take_out();
    u.app.set_metronome(true);
    u.app.set_playing(true);
    let by_hand = [(Dest::Both, Msg::Start)];
    assert_eq!(u.app.take_out().midi, by_hand);
    u.app.midi_in(Port::Din, Msg::Stop);
    assert_eq!(u.app.take_out().midi, []);
    let runs = (u.app.engine.transport.play, u.app.time.metronome);
    assert_eq!(runs, (false, true));
}

#[test]
// TRLC-LINKS: REQ-FW-090, REQ-FW-091
fn a_saved_preset_is_not_edited_any_more() {
    let mut u = band();
    assert!(u.app.dirty);
    u.app.save_preset(4);
    assert_eq!((u.app.dirty, u.app.preset_index), (false, 4));
    assert_eq!(u.message(), "Saved to 005");
    assert_eq!(u.app.preset_at(4).unwrap(), u.app.preset);
}

#[test]
// TRLC-LINKS: REQ-FW-092, REQ-FW-007
fn a_song_sets_the_tempo_of_every_step() {
    let mut u = band();
    u.app.songs[0].tempo = 97.0;
    u.app.songs[0].steps[1].preset = u.app.preset_index;
    u.app.start_song(0);
    assert_eq!(u.app.time.bpm, 97.0);
    u.app.set_tempo(140.0);
    u.app.song_step(1);
    assert_eq!((u.app.time.bpm, u.app.song), (97.0, Some((0, 1))));
    u.app.songs[0].steps[2].preset = 7;
    u.app.song_step(2);
    assert_eq!((u.app.time.bpm, u.app.preset_index), (97.0, 7));
    u.app.song_step(99);
    assert_eq!(u.app.song, Some((0, 2)), "there is no such step");
}

#[test]
// TRLC-LINKS: REQ-FW-007, REQ-FW-061
fn a_snapshot_may_have_its_tempo() {
    let mut u = band();
    u.app.set_tempo(100.0);
    u.app.preset.snapshots[1].tempo = 88.0;
    u.app.select_snapshot(1);
    assert_eq!(u.app.time.bpm, 88.0);
    u.app.select_snapshot(2);
    assert_eq!(u.app.time.bpm, 88.0, "0 keeps the tempo");
}
