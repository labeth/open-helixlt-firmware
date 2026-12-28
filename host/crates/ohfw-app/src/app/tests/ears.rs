// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Whatever happens, and in whatever order: the unit is never louder than the player has chosen last.
use super::*;
use crate::app::pedals::Input;
use crate::bench::take;
use crate::engine::volume::factor;
use crate::engine::wire::{msg, op, Msg};

/// The volume as DSP 2 has it: the way of the factor and its time.
#[derive(Default)]
struct Ear {
    way: (f32, f32),
    time: (u64, u64),
}

impl Ear {
    // TRLC-LINKS: REQ-FW-394
    fn at(&self, now: u64) -> f32 {
        let ((from, to), (begun, end)) = (self.way, self.time);
        let part = (now - begun) as f32 / (end - begun).max(1) as f32;
        from + (to - from) * part.min(1.0)
    }
    // TRLC-LINKS: REQ-FW-394
    fn hear(&mut self, m: &Msg, now: u64) {
        if m.op == op::VOLUME {
            let [to, ms] = [1, 2].map(|i| f32::from_bits(m.operands[i]));
            assert!((0.0..=1.0).contains(&to));
            self.way = (self.at(now), to);
            self.time = (now, now + (ms * 1_000.0) as u64);
        }
    }
}

/// A unit, what comes out of it, and what the player has chosen.
struct Stage {
    u: Unit,
    ear: Ear,
    /// Volume in dB.
    chosen: i8,
    knob: u16,
    /// DSP 1 takes nothing until then.
    stuck: u64,
    random: u32,
}

impl Stage {
    // TRLC-LINKS: REQ-FW-394
    fn new(seed: u32) -> Stage {
        let mut u = Unit::new();
        u.app.settings.knobs[2] = Some(Input {
            channel: 0,
            heel: 1_000,
            toe: 0,
        });
        let ear = Ear {
            way: (1.0, 1.0),
            ..Ear::default()
        };
        Stage {
            u,
            ear,
            chosen: 0,
            knob: 500,
            stuck: 0,
            random: seed,
        }
    }

    // TRLC-LINKS: REQ-FW-394
    fn below(&mut self, n: u32) -> u32 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
        self.random % n
    }

    /// A pass of 10 ms.
    // TRLC-LINKS: REQ-FW-394
    fn pass(&mut self) {
        let u = &mut self.u;
        let now = u.app.now + 10_000;
        u.app.tick(now);
        u.app.service(&mut u.files);
        if now >= self.stuck {
            self.takes(0);
        }
        self.takes(1);
    }

    /// DSP `dsp` takes all that waits for it.
    // TRLC-LINKS: REQ-FW-394
    fn takes(&mut self, dsp: usize) {
        let u = &mut self.u;
        while let Some(m) = u.app.engine.next(dsp, &mut u.files).cloned() {
            take(&mut u.app.engine, dsp, &m);
            if m.op == op::GRAPH_END {
                u.app.report(dsp, (msg::GRAPH_LIVE, &[0; 3]));
            }
            if dsp == 1 {
                self.ear.hear(&m, u.app.now);
            }
        }
    }

    /// A DSP starts again.
    // TRLC-LINKS: REQ-FW-394
    fn start(&mut self, dsp: usize) {
        self.u.app.stopped(dsp);
        self.u.app.engine.starting(dsp);
        self.u.app.report(dsp, (msg::HELLO, &[0; 9]));
        if dsp == 1 {
            self.ear = Ear::default();
        }
    }

    /// The knob goes a way in small steps. The volume follows it, or stays.
    // TRLC-LINKS: REQ-FW-394
    fn turn_knob(&mut self) {
        let to = self.below(1_001) as u16;
        while self.knob != to {
            self.knob = to.clamp(self.knob.saturating_sub(15), self.knob + 15);
            let before = self.u.app.volume();
            self.u.app.read_inputs([self.knob, 0, 0]);
            let after = self.u.app.volume();
            assert!(after <= before + 2, "it jumps from {before} to {after}");
            if after != before {
                self.chosen = after;
            }
        }
    }

    /// A backup of a unit at its loudest is put back.
    // TRLC-LINKS: REQ-FW-394
    fn restore_loud(&mut self) {
        let mut loud = RamPersist::default();
        let mut s = self.u.app.settings.clone();
        (s.volume, s.is_full) = (Some(0), true);
        loud.save(0, &crate::format::encode_settings(&s));
        volume::put_back(&mut self.u.app, loud);
    }

    // TRLC-LINKS: REQ-FW-394, REQ-FW-396
    fn switch_level(&mut self) {
        let is_full = self.below(2) == 0;
        self.u.app.set_full(is_full);
        if is_full {
            self.chosen = self.chosen.min(-30);
        }
    }

    /// Something that has to do with the volume, or should not have.
    // TRLC-LINKS: REQ-FW-394
    fn happens(&mut self) -> &'static str {
        match self.below(9) {
            0 => {
                let d = self.below(41) as i32 - 20;
                let db = i32::from(self.u.app.volume()) + d;
                self.chosen = db.clamp(-60, 0) as i8;
                self.u.app.turn_volume((0, d));
                "menu"
            }
            1 | 2 => {
                self.turn_knob();
                "knob"
            }
            3 => {
                let n = self.below(4) as u16;
                self.u.app.load_preset(n);
                "preset"
            }
            4 => {
                self.stuck = self.u.app.now + 2_500_000;
                self.u.app.load_preset(5);
                "preset that does not come"
            }
            5 => {
                self.restore_loud();
                "backup"
            }
            6 => {
                self.switch_level();
                "level of the outputs"
            }
            dsp => {
                self.start(dsp as usize - 7);
                "start of a processor"
            }
        }
    }

    /// The one sentence. A ramp and the pass that sends it are the time that a change may take.
    // TRLC-LINKS: REQ-FW-394
    fn listen(&mut self, story: &[&str]) {
        assert!(self.u.app.volume() <= self.chosen, "{story:?}");
        for _ in 0..4 {
            self.pass();
        }
        for _ in 0..self.below(60) {
            self.pass();
            let heard = self.ear.at(self.u.app.now);
            let most = factor(self.chosen) * 1.000_01;
            assert!(heard <= most, "{heard} for {} dB: {story:?}", self.chosen);
        }
    }
}

#[test]
// TRLC-LINKS: REQ-FW-394, REQ-FW-396, REQ-FW-398
fn the_unit_is_never_louder_than_the_player_has_chosen() {
    let mut most = 0.0_f32;
    for seed in 1..=60_u32 {
        let mut s = Stage::new(seed.wrapping_mul(0x9E37_79B9));
        let mut story = Vec::new();
        for _ in 0..40 {
            story.push(s.happens());
            s.listen(&story);
            most = most.max(s.ear.at(s.u.app.now));
        }
        // and in the end the volume is there, not only something quieter
        s.stuck = 0;
        s.u.app.load_preset(1);
        (0..150).for_each(|_| s.pass());
        let (heard, wanted) = (s.ear.at(s.u.app.now), factor(s.u.app.volume()));
        assert!((heard - wanted).abs() < 1e-6, "{story:?}");
    }
    assert!(most > 0.5, "something was to be heard");
}
