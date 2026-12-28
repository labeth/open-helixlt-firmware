// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! A MIDI clock leads: the tempo of the unit, and the place of the drum patterns in its song.
use super::*;
use crate::midi::{Msg, Port};

/// The place of a DSP's sequencer, as `dsp/engine/transport.c` moves it.
#[derive(Default)]
struct Dsp {
    plays: bool,
    bpm: f64,
    /// 16th steps, and what the last place from the host was away from them.
    place: f64,
    away: f64,
    jumps: u32,
    /// Messages of tempo and place.
    told: u32,
}

impl Dsp {
    // TRLC-LINKS: REQ-FW-317
    fn hear(&mut self, m: &DspMsg) {
        if m.op != op::TRANSPORT {
            return;
        }
        let [_, flags, bpm, _, place] = m.operands[..] else {
            panic!("{m:?}")
        };
        self.told += 1;
        self.bpm = f32::from_bits(bpm) as f64;
        // a DSP that did not play takes a place only with bit 1
        let follows = flags & 4 != 0 && self.plays;
        self.plays = flags & 1 != 0;
        let place = f32::from_bits(place) as f64;
        let away = place - self.place;
        let jumps = flags & 2 != 0 || follows && away.abs() > 2.0;
        if jumps {
            (self.place, self.away) = (place, 0.0);
            self.jumps += 1;
        } else if follows {
            self.away = away;
        }
    }

    // TRLC-LINKS: REQ-FW-317
    fn play(&mut self, us: u64) {
        if self.plays {
            let steps = us as f64 * self.bpm / 15e6;
            let more = self.away.clamp(-steps / 64.0, steps / 64.0);
            self.place += steps + more;
            self.away -= more;
        }
    }
}

/// A unit that follows a clock, and the drums of its DSPs.
struct Band {
    u: Unit,
    dsps: [Dsp; 2],
    /// The true time of the next pulse, in µs, and pulses until now.
    at: f64,
    pulses: u64,
}

impl Band {
    // TRLC-LINKS: REQ-FW-317
    fn new() -> Self {
        let mut u = Unit::new();
        u.add(DRUMS, &samples::DRUMS);
        u.wait(500);
        u.app.settings.routing.clock_receive = true;
        let at = u.app.now as f64;
        Band {
            u,
            dsps: Default::default(),
            at,
            pulses: 0,
        }
    }

    /// `m` comes in at `now`.
    // TRLC-LINKS: REQ-FW-317
    fn midi(&mut self, m: Msg, now: u64) {
        self.pass_until(now);
        self.u.app.midi_in(Port::Din, m);
        self.send();
    }

    /// Time goes by until `now`, and nothing is sent.
    // TRLC-LINKS: REQ-FW-317
    fn pass_until(&mut self, now: u64) {
        let passed = now - self.u.app.now;
        self.dsps.iter_mut().for_each(|d| d.play(passed));
        self.u.app.tick(now);
    }

    /// DSP `dsp` stops and starts again within a second.
    // TRLC-LINKS: REQ-FW-403
    fn restart(&mut self, dsp: usize) {
        self.u.app.stopped(dsp);
        self.dsps[dsp] = Dsp::default();
        self.send();
        self.pass_until(self.u.app.now + 1_000_000);
        self.u.app.report(dsp, (msg::HELLO, &[0; 8]));
        self.send();
        self.send();
    }

    /// The DSPs get what waits for them.
    // TRLC-LINKS: REQ-FW-317
    fn send(&mut self) {
        let sent = self.u.pass(self.u.app.now);
        for (dsp, sent) in self.dsps.iter_mut().zip(sent) {
            sent.iter().for_each(|m| dsp.hear(m));
        }
    }

    /// `n` pulses at `bpm`, each up to 1 ms late.
    // TRLC-LINKS: REQ-FW-317
    fn clock(&mut self, n: u64, bpm: f64) {
        for _ in 0..n {
            let late = self.pulses * 389 % 1000;
            self.midi(Msg::Clock, self.at as u64 + late);
            self.at += 60e6 / (bpm * 24.0);
            self.pulses += 1;
        }
    }

    /// How far the drums of each DSP are from step `want`, in ms at `bpm`.
    // TRLC-LINKS: REQ-FW-317
    fn away(&self, want: f64, bpm: f64) -> [f64; 2] {
        self.dsps
            .each_ref()
            .map(|d| (d.place - want).abs() * 15e3 / bpm)
    }
}

#[test]
// TRLC-LINKS: REQ-FW-317, REQ-FW-314
fn after_ten_minutes_the_pattern_is_on_the_beat() {
    // the tempo that is held is 97.1: without the place the drums end 185 ms behind
    let bpm = 97.13;
    let mut b = Band::new();
    let now = b.at as u64;
    b.midi(Msg::Start, now);
    b.clock(971 * 24 + 1, bpm);
    assert!((b.u.app.time.bpm - 97.1).abs() < 0.001);
    let ms = b.away(971.0 * 4.0, bpm);
    assert!(ms.iter().all(|ms| *ms < 2.0), "{ms:?}");
    assert_eq!(b.dsps.each_ref().map(|d| d.jumps), [1, 1], "the start only");
}

#[test]
// TRLC-LINKS: REQ-FW-317, REQ-FW-316
fn the_pattern_is_on_the_beat_again_after_a_jump_and_a_stop() {
    let mut b = Band::new();
    b.clock(100, 120.0);
    b.midi(Msg::Start, b.at as u64);
    b.clock(96, 120.0);
    b.clock(24 * 24 + 1, 150.0);
    let ms = b.away(28.0 * 4.0, 150.0);
    assert!(ms.iter().all(|ms| *ms < 2.0), "{ms:?}");
    b.midi(Msg::Stop, b.at as u64);
    b.clock(30, 150.0);
    b.midi(Msg::Continue, b.at as u64);
    b.clock(24, 150.0);
    let ms = b.away(29.0 * 4.0, 150.0);
    assert!(ms.iter().all(|ms| *ms < 2.0), "{ms:?}");
}

#[test]
// TRLC-LINKS: REQ-FW-317
fn a_player_who_starts_the_drums_joins_the_song_of_the_clock() {
    let mut b = Band::new();
    b.midi(Msg::Start, b.at as u64);
    b.clock(4 * 24 + 7, 120.0);
    b.u.app.set_playing(false);
    b.clock(24, 120.0);
    b.u.app.set_playing(true);
    b.send();
    b.clock(1, 120.0);
    let ms = b.away(127.0 / 6.0, 120.0);
    assert!(ms.iter().all(|ms| *ms < 2.0), "{ms:?}");
}

#[test]
// TRLC-LINKS: REQ-FW-318, REQ-FW-072
fn while_a_clock_leads_no_other_tempo_counts() {
    let mut b = Band::new();
    b.clock(100, 140.0);
    let kept = b.u.app.preset.tempo;
    b.u.app.turn_tempo(90.0);
    assert_eq!(b.u.message(), "The tempo comes from the MIDI clock");
    b.u.app.message = None;
    b.u.app.tap();
    assert_eq!(b.u.message(), "The tempo comes from the MIDI clock");
    b.u.app.load_preset(3);
    b.u.app.select_snapshot(1);
    assert_eq!((b.u.app.time.bpm, kept), (140.0, b.u.app.preset.tempo));
    b.u.wait(600);
    b.u.app.turn_tempo(90.0);
    assert_eq!((b.u.app.time.bpm, b.u.app.preset.tempo), (90.0, 90.0));
}

#[test]
// TRLC-LINKS: REQ-FW-402
fn the_place_is_that_of_the_moment_it_is_sent() {
    let mut b = Band::new();
    b.midi(Msg::Start, b.at as u64);
    b.clock(4 * 24 + 1, 120.0);
    let told = b.dsps.each_ref().map(|d| d.told);
    // the link stands still for two and a half beats, the drums play on
    let mut now = b.at as u64;
    for _ in 0..60 {
        b.pass_until(now);
        b.u.app.midi_in(Port::Din, Msg::Clock);
        now += 20_833;
    }
    b.send();
    let ms = b.away((4.0 * 24.0 + 60.0) / 6.0, 120.0);
    assert!(ms.iter().all(|ms| *ms < 2.0), "{ms:?}");
    let more = [0, 1].map(|d| b.dsps[d].told - told[d]);
    assert_eq!(more, [1; 2], "older places are not sent");
    assert!(
        b.dsps.iter().all(|d| d.away.abs() < 0.02),
        "nor is an old one followed"
    );
}

#[test]
// TRLC-LINKS: REQ-FW-403
fn a_dsp_that_started_again_plays_where_the_other_one_is() {
    for (dsp, clock) in [(0, false), (1, false), (0, true), (1, true)] {
        let mut b = Band::new();
        b.u.app.settings.routing.clock_receive = clock;
        b.midi(Msg::Start, b.at as u64);
        b.u.app.set_playing(true);
        b.send();
        b.clock(300, 120.0);
        let jumps = b.dsps[1 - dsp].jumps;
        b.restart(dsp);
        assert_eq!(b.dsps[1 - dsp].jumps, jumps, "the other one plays on");
        let ms = (b.dsps[0].place - b.dsps[1].place).abs() * 125.0;
        assert!(
            ms < 20.0 && b.dsps[dsp].place > 50.0,
            "{ms} ms, clock {clock}"
        );
        assert!(b.dsps.iter().all(|d| d.plays));
    }
}

#[test]
// TRLC-LINKS: REQ-FW-402, REQ-FW-003
fn a_start_that_goes_out_late_still_has_its_first_step() {
    let mut b = Band::new();
    b.u.app.set_playing(true);
    b.pass_until(b.u.app.now + 9_000);
    b.send();
    assert_eq!(b.dsps.each_ref().map(|d| d.place), [0.0; 2]);
}
