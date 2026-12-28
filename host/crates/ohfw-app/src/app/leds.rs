// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The lights and labels of the twelve footswitches.
use super::foot::bank_preset;
use super::nav::Page;
use super::pitch::{nearest, Shown};
use super::{App, FsMode};
use crate::engine::LooperState;
use crate::library::Use;
use crate::preset::*;
use crate::tempo;
use alloc::format;
use alloc::string::String;
use ohfw_screen::theme::class_rgb;

/// An LED ring state (spec 06 §4.3 modes on, off, blink).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Led {
    /// 0x00RRGGBB; 0 = off.
    pub color: u32,
    /// Blink period in ms (spec 06 §4.3 unit), 0 = steady.
    pub blink: u16,
}

impl Led {
    pub const OFF: Led = Led { color: 0, blink: 0 };
    /// Lit in the colour the panel can show that is nearest to `color`. With the panel
    /// firmware's PWM set-up (spec 06 §6, MCR = 0) colour values do not dim (UNVERIFIED on a
    /// unit): each channel is full or off.
    // TRLC-LINKS: REQ-FW-064
    pub fn on(color: u32) -> Led {
        let ch = |s: u32| {
            if color >> s & 0xFF >= 0x80 {
                0xFF << s
            } else {
                0
            }
        };
        Led {
            color: ch(16) | ch(8) | ch(0),
            blink: 0,
        }
    }
    // TRLC-LINKS: REQ-FW-064
    fn when(on: bool, color: u32) -> Led {
        if on {
            Led::on(color)
        } else {
            Led::OFF
        }
    }
}

const WHITE: u32 = 0xFFFFFF;
const RED: u32 = 0xFF0000;
const GREEN: u32 = 0x00FF00;
/// FS6's colour in each footswitch mode.
const MODE: [u32; 5] = [0x0000FF, 0x00FF00, 0xFF0000, 0xFFFF00, 0xFFFFFF];
/// Colour of each drum lane.
const LANE: [u32; LANES] = [
    0xFF0000, 0xFFFF00, 0x00FFFF, 0x0000FF, 0xFF00FF, 0xFF0000, 0x00FF00, 0xFFFFFF,
];
/// Deviation in cents that counts as in tune.
pub const IN_TUNE: f32 = 3.0;

/// A footswitch: its label, its light and whether it is on.
#[derive(Clone, Debug, PartialEq)]
pub struct Foot {
    pub label: String,
    pub led: Led,
}

// TRLC-LINKS: REQ-FW-064
fn foot(label: impl Into<String>, led: Led) -> Foot {
    Foot {
        label: label.into(),
        led,
    }
}

impl App {
    /// The twelve footswitches, FS1 first.
    // TRLC-LINKS: REQ-FW-064, REQ-FW-060, REQ-FW-304
    // ENGMODEL-LINKS: IF-FW-CONTROLS
    pub fn feet(&self) -> [Foot; 12] {
        core::array::from_fn(|n| match n {
            0 if self.library.safe_start => foot("Sounds on", Led::on(GREEN)),
            0 if self.offers_again() => foot("Try again", Led::on(GREEN)),
            5 => foot(
                self.foot.mode.name(),
                Led::on(MODE[self.foot.mode as usize]),
            ),
            11 => foot("Tap", self.tap_led()),
            _ => {
                let k = n - (n > 5) as usize;
                match self.tuner_led(k) {
                    Some(l) => foot("", l),
                    None => self.slot_foot(n, k),
                }
            }
        })
    }
    /// The twelve lights.
    // TRLC-LINKS: REQ-FW-064
    pub fn leds(&self) -> [Led; 12] {
        self.feet().map(|f| f.led)
    }

    /// FS12: white in the tuner, else blinking once per beat.
    // TRLC-LINKS: REQ-FW-064, REQ-FW-072
    fn tap_led(&self) -> Led {
        if self.nav.page == Page::Tuner {
            return Led::on(WHITE);
        }
        let ms = tempo::beat_us(self.time.bpm).div_ceil(1000);
        Led {
            blink: ms.min(u16::MAX as u64) as u16,
            ..Led::on(RED)
        }
    }
    /// In the tuner both rows are a scale: the switch that matches the deviation lights.
    // TRLC-LINKS: REQ-FW-064, REQ-FW-070
    fn tuner_led(&self, k: usize) -> Option<Led> {
        if self.nav.page != Page::Tuner {
            return None;
        }
        let Shown::Rings(hz) = self.readings.tuner.shown else {
            return Some(Led::OFF);
        };
        let (_, cents) = nearest(hz);
        let at = ((cents.clamp(-50.0, 50.0) + 50.0) / 100.0 * 4.99) as usize;
        let color = if cents.abs() < IN_TUNE { GREEN } else { RED };
        Some(Led::when(k % 5 == at, color))
    }

    /// Footswitch `n`, which is number `k` of the ten.
    // TRLC-LINKS: REQ-FW-064
    fn slot_foot(&self, n: usize, k: usize) -> Foot {
        match self.foot.mode {
            FsMode::Stomp => self.stomp_foot(n),
            FsMode::Snapshot => self.snapshot_foot(k),
            FsMode::Preset => self.preset_foot(k),
            FsMode::Looper => self.looper_foot(k),
            FsMode::Sequencer => self.seq_foot(k),
        }
    }
    // TRLC-LINKS: REQ-FW-064, REQ-FW-338
    fn stomp_foot(&self, n: usize) -> Foot {
        let f = self.preset.fs[n];
        let led = match f {
            FsFunc::Block(at) | FsFunc::Hold(at, _) => {
                let is_heard = self.is_heard(at) && self.use_at(at) == Use::Ready;
                let open = self.open_at(at).filter(|_| is_heard);
                open.map_or(Led::OFF, |o| Led::on(class_led(o.module.class as u32)))
            }
            FsFunc::Snapshot(s) => Led::when(s == self.preset.snapshot, GREEN),
            FsFunc::Cc { .. } => Led::when(self.foot.cc_on & 1 << n != 0, WHITE),
            FsFunc::ExtAmp(m) => Led::when(self.foot.ext_amp & m != 0, WHITE),
            FsFunc::Play => Led::when(self.engine.transport.play, GREEN),
            _ => Led::OFF,
        };
        foot(self.fs_text(f), led)
    }
    // TRLC-LINKS: REQ-FW-064
    fn snapshot_foot(&self, k: usize) -> Foot {
        let on = k == self.preset.snapshot as usize;
        let name = self.preset.snapshots.get(k).map(|s| s.name.clone());
        foot(name.unwrap_or_default(), Led::when(on, GREEN))
    }
    /// The steps of the song, or the presets of the bank.
    // TRLC-LINKS: REQ-FW-064, REQ-FW-092
    fn preset_foot(&self, k: usize) -> Foot {
        if let Some((s, step)) = self.song {
            let k = self.first_step() + k;
            let st = self.songs.get(s).and_then(|s| s.steps.get(k));
            let name = st.map(|s| s.label.clone());
            return foot(name.unwrap_or_default(), Led::when(k == step, RED));
        }
        match k {
            0 => foot("Bank up", Led::OFF),
            5 => foot("Bank down", Led::OFF),
            _ => {
                let i = bank_preset(self.preset_index, k);
                let name = format!("{:03} {}", i + 1, self.names[i as usize]);
                foot(name, Led::when(i == self.preset_index, RED))
            }
        }
    }
    // TRLC-LINKS: REQ-FW-064, REQ-FW-074
    fn looper_foot(&self, k: usize) -> Foot {
        let st = self.loop_state();
        let way = self.engine.loop_way();
        let led = match (k, st) {
            (4 | 5, _) => Led::when(way[k - 4], WHITE),
            (0, LooperState::Recording) => Led::on(RED),
            (0, LooperState::Overdubbing) => Led::on(0xFFFF00),
            (1, LooperState::Playing | LooperState::Overdubbing) => Led::on(GREEN),
            _ => Led::OFF,
        };
        let c = LooperCmd::from_u8(k as u8);
        foot(c.map_or("", LooperCmd::name), led)
    }
    // TRLC-LINKS: REQ-FW-064, REQ-FW-003
    fn seq_foot(&self, k: usize) -> Foot {
        let lane = self.seq.lane as usize;
        match k {
            4 => foot(self.lane_name(lane), Led::on(LANE[lane])),
            9 => {
                let play = self.engine.transport.play;
                let label = if play { "Stop" } else { "Play" };
                foot(label, Led::when(play, GREEN))
            }
            _ => {
                let step = self.fs_step(k);
                let label = format!("Step {}", step + 1);
                foot(label, self.step_led(lane, step))
            }
        }
    }
    /// A step: white while it plays, else lit in the lane's colour when it is set.
    // TRLC-LINKS: REQ-FW-064
    fn step_led(&self, lane: usize, step: u8) -> Led {
        let p = self.pattern();
        if step >= p.len {
            Led::OFF
        } else if self.engine.transport.play && self.readings.step == Some(step) {
            Led::on(WHITE)
        } else {
            Led::when(p.vel[lane][step as usize] > 0, LANE[lane])
        }
    }
    /// A lane is called after its note.
    // TRLC-LINKS: REQ-FW-270
    pub fn lane_name(&self, lane: usize) -> String {
        let n = self.preset.drums.notes[lane];
        match note_name(n) {
            "" => format!("Note {n}"),
            s => s.into(),
        }
    }
}

/// The light of a class: its strongest two channels, so that the panel's six colours are used.
// TRLC-LINKS: REQ-FW-064
fn class_led(class: u32) -> u32 {
    let c = class_rgb(class);
    let ch = [16, 8, 0].map(|s| c >> s & 0xFF);
    let (lo, hi) = (ch.iter().min(), ch.iter().max());
    let half = (lo.unwrap_or(&0) + hi.unwrap_or(&0)) / 2;
    ch.iter()
        .fold(0, |a, v| a << 8 | if *v > half { 0xFF } else { 0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // TRLC-LINKS: REQ-FW-064, REQ-FW-258
    fn each_class_has_the_light_that_is_nearest_to_its_colour() {
        let [red, green, blue] = [0xFF_0000, 0x00_FF00, 0x00_00FF];
        let lights = [
            ("drive", red),
            ("amp", red | green),
            ("cab", red | green),
            ("dynamics", green),
            ("eq", green | blue),
            ("modulation", blue),
            ("delay", green | blue),
            ("reverb", blue),
            ("pitch", red | blue),
            ("synth", red),
            ("keys", red | green),
            ("drums", red),
            ("utility", blue),
            ("midi", green),
        ];
        for (class, light) in lights {
            assert_eq!(
                class_led(ohfw_screen::theme::class_id(class)),
                light,
                "{class}"
            );
        }
    }
}
