// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Tempo and transport, sequencer, mixer, looper, snapshots and songs.
use super::nav::Page;
use super::{App, Dest, FsMode};
use crate::engine::place::Tool;
use crate::engine::{self, lin_db, LoopTo, LooperState};
use crate::follow::ClockIn;
use crate::midi::Msg;
use crate::preset::*;
use crate::tempo::{clamp_bpm, ClockOut, Tap};
use alloc::format;

/// Tempo, metronome and MIDI clock.
#[derive(Debug)]
pub struct Time {
    pub bpm: f32,
    pub metronome: bool,
    tap: Tap,
    pub(super) clock_in: ClockIn,
    clock_out: ClockOut,
}

impl Default for Time {
    // TRLC-LINKS: REQ-FW-072
    fn default() -> Self {
        Time {
            bpm: 120.0,
            metronome: false,
            tap: Tap::default(),
            clock_in: ClockIn::default(),
            clock_out: ClockOut::default(),
        }
    }
}

/// What the sequencer page and its footswitches show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seq {
    pub pattern: u8,
    pub lane: u8,
    pub step: u8,
}

/// Velocity of a step set on the unit.
const STEP_VELOCITY: u8 = 100;

impl App {
    // ------------------------------------------------------------ tempo

    /// The tempo of a preset, a song or the player, unless a clock gives it.
    // TRLC-LINKS: REQ-FW-072, REQ-FW-318
    pub fn set_tempo(&mut self, bpm: f32) {
        if !self.time.clock_in.leads(self.now) {
            self.set_tempo_with_preset(clamp_bpm(bpm));
        }
    }
    // TRLC-LINKS: REQ-FW-072, REQ-FW-076
    pub(super) fn play_at(&mut self, bpm: f32) {
        let bpm = clamp_bpm(bpm);
        if (bpm - self.time.bpm).abs() > 0.001 {
            self.time.bpm = bpm;
            self.engine.set_tempo(bpm);
            self.changed();
        }
    }
    /// The player sets the tempo: the preset keeps it.
    // TRLC-LINKS: REQ-FW-061, REQ-FW-072
    pub fn turn_tempo(&mut self, bpm: f32) {
        if self.is_led() {
            return;
        }
        self.set_tempo(bpm);
        self.preset.tempo = self.tempo();
        self.edited();
    }
    /// Whether a clock gives the tempo; the player learns why it does not change.
    // TRLC-LINKS: REQ-FW-318
    fn is_led(&mut self) -> bool {
        let is_led = self.time.clock_in.leads(self.now);
        if is_led {
            self.toast("The tempo comes from the MIDI clock");
        }
        is_led
    }
    // TRLC-LINKS: REQ-FW-072, REQ-FW-318
    pub fn tap(&mut self) {
        if self.is_led() {
            return;
        }
        if let Some(b) = self.time.tap.tap(self.now) {
            self.set_tempo((b * 10.0 + 0.5) as u32 as f32 / 10.0);
        }
    }
    // TRLC-LINKS: REQ-FW-077
    pub fn send_clock(&mut self) {
        if self.settings.routing.clock_send && !self.time.clock_in.present(self.now) {
            for _ in 0..self.time.clock_out.due(self.now, self.time.bpm) {
                self.out.midi.push((Dest::Both, Msg::Clock));
            }
        }
    }
    /// Received MIDI clock and transport.
    // TRLC-LINKS: REQ-FW-076, REQ-FW-317, REQ-FW-407
    pub fn midi_clock(&mut self, m: &Msg) {
        match m {
            Msg::Clock => self.clock_pulse(),
            Msg::Start => {
                self.time.clock_in.start();
                self.start_stop(true, 0.0);
            }
            Msg::Continue => {
                self.time.clock_in.set_stopped(false);
                self.start_stop(true, self.time.clock_in.place(self.now));
            }
            Msg::Stop => {
                self.time.clock_in.set_stopped(true);
                if self.engine.transport.play {
                    self.start_stop(false, 0.0);
                }
            }
            _ => {}
        }
    }
    // TRLC-LINKS: REQ-FW-076, REQ-FW-317
    fn clock_pulse(&mut self) {
        if let Some(b) = self.time.clock_in.pulse(self.now) {
            self.play_at(b);
        }
        let clock = &self.time.clock_in;
        if clock.leads(self.now) && clock.is_on_beat() && self.engine.transport.play {
            self.engine.sync(clock.place(self.now));
        }
    }
    // TRLC-LINKS: REQ-FW-073
    pub fn set_metronome(&mut self, on: bool) {
        let on = on && self.has_room(Tool::Metronome);
        self.time.metronome = on;
        let level = self.settings.metronome_level as f32 / 100.0;
        self.engine.set_metronome((on, lin_db(level)));
        self.changed();
    }
    // TRLC-LINKS: REQ-FW-073, REQ-FW-093
    pub fn set_click_level(&mut self, percent: u8) {
        self.settings.metronome_level = percent;
        self.save_settings();
        self.set_metronome(self.time.metronome);
    }

    // ------------------------------------------------------------ tools beside the sounds

    /// Whether there is processor time for a tool; the player learns why not.
    // TRLC-LINKS: REQ-FW-135
    fn has_room(&mut self, t: Tool) -> bool {
        let fits = self.engine.has_room(t);
        if !fits {
            let what = t.name();
            self.toast(&format!("No processor time for the {what}: remove a sound"));
        }
        fits
    }

    /// Start or stop the tuner. The unit is silent meanwhile.
    // TRLC-LINKS: REQ-FW-070, REQ-FW-071, REQ-FW-282
    pub fn tune(&mut self, on: bool) {
        self.engine.set_tuner(on);
        self.send_strips();
    }

    // TRLC-LINKS: REQ-FW-004, REQ-FW-454
    pub(super) fn send_strips(&mut self) {
        (0..PARTS as u8).for_each(|part| self.send_strip(part));
    }

    /// The DSPs have a new graph, or the one before goes on: neither knows of the tools that run now and of
    /// the pedals.
    // TRLC-LINKS: REQ-FW-005, REQ-FW-453, REQ-FW-454
    pub fn restore_tools(&mut self) {
        if !self.engine.is_up() {
            return;
        }
        if self.nav.page == Page::Tuner {
            self.tune(true);
        }
        if self.time.metronome {
            self.set_metronome(true);
        }
        self.apply_pedals();
        if self.keys.sustain {
            self.engine.control(KEYS, engine::Control::Sustain, 1.0);
        }
    }

    // ------------------------------------------------------------ sequencer

    // TRLC-LINKS: REQ-FW-003, REQ-FW-077, REQ-FW-407
    pub fn set_playing(&mut self, play: bool) {
        if self.engine.transport.play == play {
            return;
        }
        let place = match self.time.clock_in.leads(self.now) {
            true => self.time.clock_in.join(self.now),
            false => 0.0,
        };
        self.start_stop(play, place);
        if self.settings.routing.clock_send {
            let m = if play { Msg::Start } else { Msg::Stop };
            self.out.midi.push((Dest::Both, m));
        }
    }
    /// Start the sequencer at a place, also when it runs, or stop it. MIDI out hears nothing of it.
    // TRLC-LINKS: REQ-FW-003, REQ-FW-317, REQ-FW-407
    fn start_stop(&mut self, play: bool, place: f64) {
        self.engine.set_play(play, place);
        self.readings.step = None;
        self.changed();
    }
    /// The pattern the sequencer page shows.
    // TRLC-LINKS: REQ-FW-003
    pub fn pattern(&self) -> &Pattern {
        let p = &self.preset.drums.patterns;
        &p[self.pattern_no()]
    }
    // TRLC-LINKS: REQ-FW-003
    fn pattern_no(&self) -> usize {
        (self.seq.pattern as usize).min(self.preset.drums.patterns.len() - 1)
    }
    // TRLC-LINKS: REQ-FW-003
    fn pattern_changed(&mut self) {
        self.engine
            .set_pattern(&self.preset.drums, self.pattern_no());
        self.edited();
    }
    /// Show pattern `n`; the number after the last one is a new, empty pattern.
    // TRLC-LINKS: REQ-FW-061, REQ-FW-003
    pub fn show_pattern(&mut self, n: u8) {
        let count = self.preset.drums.patterns.len() as u8;
        self.seq = Seq {
            pattern: n.min(count),
            lane: self.seq.lane,
            step: 0,
        };
        if n >= count {
            self.preset.drums.patterns.push(Pattern::empty(16));
            self.pattern_changed();
        }
        self.send_order();
        self.changed();
    }
    /// The order of the patterns, and the one that plays without an order.
    // TRLC-LINKS: REQ-FW-003, REQ-FW-452
    fn send_order(&mut self) {
        let shown = self.pattern_no();
        self.engine.show_pattern(&self.preset.drums, shown);
    }
    /// Add the shown pattern to the order in which patterns play, or forget the order.
    // TRLC-LINKS: REQ-FW-003
    pub fn order_pattern(&mut self, add: bool) {
        let n = self.pattern_no() as u8;
        let chain = &mut self.preset.drums.chain;
        if !add {
            chain.clear();
        } else if chain.len() < MAX_SONG_CHAIN {
            chain.push(n);
        }
        self.send_order();
        self.edited();
    }
    // TRLC-LINKS: REQ-FW-061, REQ-FW-003
    pub fn set_steps(&mut self, len: u8) {
        let n = self.pattern_no();
        self.preset.drums.patterns[n].len = len;
        self.seq.step = self.seq.step.min(len - 1);
        self.pattern_changed();
    }
    // TRLC-LINKS: REQ-FW-061, REQ-FW-003
    pub fn set_swing(&mut self, swing: u8) {
        self.preset.drums.swing = swing;
        self.engine.set_swing(swing);
        self.edited();
    }
    // TRLC-LINKS: REQ-FW-270
    pub fn set_lane_note(&mut self, note: u8) {
        self.preset.drums.notes[self.seq.lane as usize] = note;
        self.engine.set_drums(&self.preset.drums);
        self.edited();
    }
    // TRLC-LINKS: REQ-FW-003, REQ-FW-060
    pub fn toggle_step(&mut self) {
        let (n, Seq { lane, step, .. }) = (self.pattern_no(), self.seq);
        let p = &mut self.preset.drums.patterns[n];
        if step < p.len {
            p.toggle(lane as usize, step as usize, STEP_VELOCITY);
            self.pattern_changed();
        }
    }
    // TRLC-LINKS: REQ-FW-062
    pub fn move_step(&mut self, d: i32) {
        let len = self.pattern().len as i32;
        self.seq.step = (self.seq.step as i32 + d).rem_euclid(len) as u8;
        self.changed();
    }
    // TRLC-LINKS: REQ-FW-062
    pub fn move_lane(&mut self, d: i32) {
        self.seq.lane = (self.seq.lane as i32 + d).rem_euclid(LANES as i32) as u8;
        self.changed();
    }
    /// The footswitches show the next or the previous eight steps of the pattern.
    // TRLC-LINKS: REQ-FW-062, REQ-FW-060
    pub fn turn_half(&mut self, d: i32) {
        let eights = self.pattern().len.div_ceil(8) as i32;
        let next = (self.seq.step as i32 / 8 + d).rem_euclid(eights);
        self.seq.step = next as u8 * 8;
        self.changed();
    }

    // ------------------------------------------------------------ mixer, looper, MIDI source

    // TRLC-LINKS: REQ-FW-004
    fn set_strip(&mut self, part: u8, change: impl FnOnce(&mut Strip)) {
        let s = &mut self.preset.mixer[part as usize];
        change(s);
        self.send_strip(part);
        self.edited();
    }
    // TRLC-LINKS: REQ-FW-004, REQ-FW-061
    pub fn set_level(&mut self, part: u8, db: f32) {
        self.set_strip(part, |s| s.level_db = db);
    }
    // TRLC-LINKS: REQ-FW-004, REQ-FW-061
    pub fn set_pan(&mut self, part: u8, percent: f32) {
        self.set_strip(part, |s| s.pan = percent / 100.0);
    }
    // TRLC-LINKS: REQ-FW-004, REQ-FW-062
    pub fn toggle_mute(&mut self, part: u8) {
        self.set_strip(part, |s| s.mute = !s.mute);
    }
    // TRLC-LINKS: REQ-FW-074
    pub fn looper(&mut self, c: LooperCmd) {
        if c != LooperCmd::RecordOverdub || self.may_loop() {
            self.engine.looper_command(c);
            self.changed();
        }
    }
    /// The looper does what a controller says, whatever it does now.
    // TRLC-LINKS: REQ-FW-074, REQ-FW-459
    pub fn loop_to(&mut self, to: LoopTo) {
        if to != LoopTo::Record || self.may_loop() {
            self.engine.loop_to(to);
            self.changed();
        }
    }
    /// Whether a loop can be recorded: there is one, or there is processor time for one.
    // TRLC-LINKS: REQ-FW-074
    fn may_loop(&mut self) -> bool {
        self.loop_state() != LooperState::Empty || self.has_room(Tool::Looper)
    }
    /// What the notes of a MIDI source play (0 nothing, 1 keys, 2 drums): the DSPs may be split
    /// another way, so that both are on the same one.
    // TRLC-LINKS: REQ-FW-268
    pub fn route_source(&mut self, part: u8) {
        self.preset.source.plays = (part > 0).then_some(part);
        self.edited();
        self.reload();
    }

    // ------------------------------------------------------------ snapshots, songs

    // TRLC-LINKS: REQ-FW-007
    pub fn select_snapshot(&mut self, n: u8) {
        let blocks: alloc::vec::Vec<At> = self.preset.blocks().map(|(a, _)| a).collect();
        let state = |p: &Preset| -> alloc::vec::Vec<(bool, alloc::vec::Vec<f32>)> {
            blocks.iter().map(|a| (p.is_on(*a), p.values(*a))).collect()
        };
        let old = state(&self.preset);
        self.preset.snapshot = n % SNAPSHOTS as u8;
        let new = state(&self.preset);
        for (at, (old, new)) in blocks.iter().zip(old.iter().zip(&new)) {
            self.send_changes(*at, (old, new));
        }
        self.apply_pedals();
        let t = self.preset.cur().tempo;
        if t > 0.0 {
            self.set_tempo(t);
        }
        self.changed();
    }
    /// Send what differs of a block: whether it is on, and its values.
    // TRLC-LINKS: REQ-FW-007
    fn send_changes(&mut self, at: At, (old, new): (&BlockState, &BlockState)) {
        if old.0 != new.0 {
            self.turn(at, new.0);
        }
        let values = (0..).zip(old.1.iter().zip(&new.1));
        for (k, _) in values.filter(|(_, (o, n))| o != n) {
            self.engine.set_param(&self.preset, at, k);
        }
    }

    // TRLC-LINKS: REQ-FW-092
    // ENGMODEL-LINKS: TR-SONG-START, EVT-SONG-START, STATE-SONG-ON
    pub fn start_song(&mut self, n: usize) {
        self.song = Some((n, 0));
        self.nav.list = 0;
        self.set_fs_mode(FsMode::Preset);
        self.song_step(0);
    }
    // TRLC-LINKS: REQ-FW-092
    // ENGMODEL-LINKS: TR-SONG-STEP, EVT-SONG-STEP
    pub fn song_step(&mut self, step: usize) {
        let song = self.song.and_then(|(s, _)| Some((s, self.songs.get(s)?)));
        let Some((n, song)) = song else { return };
        let Some(st) = song.steps.get(step) else {
            return;
        };
        let (preset, snapshot, tempo) = (st.preset, st.snapshot, song.tempo);
        self.song = Some((n, step));
        if preset != self.preset_index {
            self.load_preset(preset);
        }
        self.select_snapshot(snapshot);
        self.set_tempo(tempo);
        self.changed();
    }
    /// End the song: the preset footswitches load the bank's presets again.
    // TRLC-LINKS: REQ-FW-099
    // ENGMODEL-LINKS: TR-SONG-LEAVE, EVT-SONG-LEAVE, STATE-SONG-OFF
    pub fn leave_song(&mut self) {
        self.song = None;
        self.nav.open(Page::Songs);
        self.changed();
    }
}

/// Whether a block is on, and its values.
type BlockState = (bool, alloc::vec::Vec<f32>);
