// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Footswitches in their five modes. FS12 taps the tempo (hold: tuner), FS6 changes the mode
//! (hold: looper); the other ten are the mode's.
use super::nav::Page;
use super::{store, App, Dest, Sys};
use crate::controls::SwEv;
use crate::midi::{ChannelSel, Msg};
use crate::preset::*;
use alloc::format;
use alloc::string::String;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FsMode {
    #[default]
    Stomp,
    Snapshot,
    Preset,
    Looper,
    /// The drum sequencer's steps.
    Sequencer,
}

impl FsMode {
    pub const ALL: [FsMode; 5] = [
        FsMode::Stomp,
        FsMode::Snapshot,
        FsMode::Preset,
        FsMode::Looper,
        FsMode::Sequencer,
    ];
    // TRLC-LINKS: REQ-FW-060
    pub fn name(self) -> &'static str {
        ["Stomp", "Snapshot", "Preset", "Looper", "Sequencer"][self as usize]
    }
}

/// Modes that FS6 goes through; the sequencer only when the preset has drums.
pub const FS_CYCLE: [FsMode; 5] = FsMode::ALL;

/// While the sounds are off it turns them on.
const FS_SOUNDS: u8 = 0;
const FS_MODE: u8 = 5;
const FS_TAP: u8 = 11;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Foot {
    pub mode: FsMode,
    /// Bit n: the controller of footswitch n is on; cleared by a preset load.
    pub cc_on: u16,
    /// EXT AMP contacts closed (bit 0 tip, bit 1 ring).
    pub ext_amp: u8,
    /// Bit n: footswitch n did its work when it went down, or before the start: the rest of this
    /// press does nothing.
    done: u16,
}

/// The preset a footswitch loads in preset mode, from the bank of `cur`: the first of each row
/// is the next and the previous bank.
// TRLC-LINKS: REQ-FW-060
pub fn bank_preset(cur: u16, k: usize) -> u16 {
    let banks = store::PRESETS / 8;
    let bank = cur / 8;
    let (bank, n) = match k {
        0 => ((bank + 1) % banks, 0),
        5 => ((bank + banks - 1) % banks, 0),
        1..=4 => (bank, k as u16 - 1),
        _ => (bank, k as u16 - 2),
    };
    bank * 8 + n
}

impl App {
    /// Footswitch `n` (0..11).
    // TRLC-LINKS: REQ-FW-060, REQ-FW-062, REQ-FW-304, REQ-FW-313
    pub fn footswitch(&mut self, n: u8, ev: SwEv) {
        let bit = 1 << n;
        let is_done = self.foot.done & bit != 0;
        if matches!(ev, SwEv::Tap | SwEv::Hold) {
            self.foot.done &= !bit;
        }
        if is_done {
            return;
        }
        if self.nav.page == Page::Tuner && ev == SwEv::Press {
            self.foot.done |= bit;
            return self.set_tuner(false);
        }
        self.fs_event(n, ev);
    }
    // TRLC-LINKS: REQ-FW-060, REQ-FW-304
    fn fs_event(&mut self, n: u8, ev: SwEv) {
        match n {
            FS_SOUNDS if self.library.safe_start => self.fs_sounds(ev),
            FS_SOUNDS if self.offers_again() && ev == SwEv::Press => {
                self.foot.done |= 1 << FS_SOUNDS;
                self.try_again();
            }
            FS_TAP => self.fs_tap(ev),
            FS_MODE => self.fs_mode_switch(ev),
            _ => {
                let k = FS_SLOTS.iter().position(|s| *s == n as usize);
                self.fs_slot((n, k.unwrap_or(0)), ev);
            }
        }
    }

    /// Start without the sounds of the library: the footswitch that says so is still held.
    // TRLC-LINKS: REQ-FW-265, REQ-FW-304
    pub fn start_safely(&mut self) {
        self.library.safe_start = true;
        self.foot.done |= 1 << FS_SOUNDS;
    }
    // TRLC-LINKS: REQ-FW-304
    fn fs_sounds(&mut self, ev: SwEv) {
        if ev == SwEv::Tap {
            self.sounds_on();
        }
    }

    // TRLC-LINKS: REQ-FW-060, REQ-FW-072
    fn fs_tap(&mut self, ev: SwEv) {
        match ev {
            SwEv::Press => self.tap(),
            SwEv::Hold => self.set_tuner(true),
            _ => {}
        }
    }
    // TRLC-LINKS: REQ-FW-060
    fn fs_mode_switch(&mut self, ev: SwEv) {
        match ev {
            SwEv::Tap => self.next_fs_mode(),
            SwEv::Hold => self.looper_mode(self.foot.mode != FsMode::Looper),
            _ => {}
        }
    }
    // TRLC-LINKS: REQ-FW-060
    fn next_fs_mode(&mut self) {
        let modes = FS_CYCLE.len() - !self.has_drums() as usize;
        self.set_fs_mode(FS_CYCLE[(self.foot.mode as usize + 1) % modes]);
    }
    // TRLC-LINKS: REQ-FW-060
    pub fn set_fs_mode(&mut self, m: FsMode) {
        self.foot.mode = m;
        self.changed();
    }
    // TRLC-LINKS: REQ-FW-060, REQ-FW-079
    pub fn looper_mode(&mut self, on: bool) {
        if on {
            self.set_fs_mode(FsMode::Looper);
        } else if self.foot.mode == FsMode::Looper {
            self.set_fs_mode(FsMode::Stomp);
        }
    }

    /// Footswitch `n`, which is number `k` of the ten.
    // TRLC-LINKS: REQ-FW-060
    fn fs_slot(&mut self, (n, k): (u8, usize), ev: SwEv) {
        match (self.foot.mode, ev) {
            // a control that is held is let go in every mode
            (FsMode::Stomp, _) | (_, SwEv::Release) => self.fs_func(n, ev),
            (FsMode::Sequencer, _) => self.fs_seq(k, ev),
            (FsMode::Snapshot, SwEv::Press) if k < SNAPSHOTS => self.select_snapshot(k as u8),
            (FsMode::Preset, SwEv::Press) if self.song.is_some() => {
                self.song_step(self.first_step() + k)
            }
            (FsMode::Preset, SwEv::Press) => self.load_preset(bank_preset(self.preset_index, k)),
            (FsMode::Looper, SwEv::Press) => {
                let c = LooperCmd::from_u8(k as u8);
                c.into_iter().for_each(|c| self.looper(c));
            }
            _ => {}
        }
    }

    /// The step of the song on the first footswitch: the ten show the step before the one that plays and
    /// the one after it.
    // TRLC-LINKS: REQ-FW-461
    pub fn first_step(&self) -> usize {
        let step = self.song.map_or(0, |(_, step)| step);
        step.saturating_sub(1) / 8 * 8
    }

    /// The function the preset gives footswitch `n`.
    // TRLC-LINKS: REQ-FW-060
    fn fs_func(&mut self, n: u8, ev: SwEv) {
        match (self.preset.fs[n as usize], ev) {
            (FsFunc::Hold(at, p), SwEv::Press) => self.hold_param((at, p), true),
            (FsFunc::Hold(at, p), SwEv::Release) => self.hold_param((at, p), false),
            (f, SwEv::Press) => self.fs_press(n, f),
            _ => {}
        }
    }
    // TRLC-LINKS: REQ-FW-060, REQ-FW-390
    fn fs_press(&mut self, n: u8, f: FsFunc) {
        match f {
            FsFunc::Block(at) => self.toggle_block(at),
            FsFunc::Snapshot(s) => self.select_snapshot(s),
            FsFunc::Looper(c) => self.looper(c),
            FsFunc::Cc { cc, on, off } => self.fs_cc((n, cc), (on, off)),
            FsFunc::ExtAmp(_) if !self.settings.has_amp => {
                self.toast("The EXT AMP jack is set to a pedal: see the settings");
            }
            FsFunc::ExtAmp(m) => {
                self.foot.ext_amp ^= m & 3;
                self.out.sys.push(Sys::ExtAmp(self.foot.ext_amp));
                self.changed();
            }
            f => self.fs_action(f),
        }
    }
    // TRLC-LINKS: REQ-FW-060
    fn fs_action(&mut self, f: FsFunc) {
        let last = store::PRESETS - 1;
        let i = self.preset_index;
        match f {
            FsFunc::Tap => self.tap(),
            FsFunc::Tuner => self.toggle_tuner(),
            FsFunc::PresetUp => self.load_preset(if i == last { 0 } else { i + 1 }),
            FsFunc::PresetDown => self.load_preset(i.checked_sub(1).unwrap_or(last)),
            FsFunc::Play => self.set_playing(!self.engine.transport.play),
            _ => {}
        }
    }
    /// A held footswitch keeps a parameter at its largest value.
    // TRLC-LINKS: REQ-FW-060
    fn hold_param(&mut self, (at, param): (At, u8), down: bool) {
        let q = self.open_at(at).and_then(|o| o.params.get(param as usize));
        let Some(max) = q.map(|q| q.max) else { return };
        let v = if down {
            max
        } else {
            self.preset.value(at, param)
        };
        self.engine.move_param(at, (param, v));
    }
    /// Footswitch `n` toggles controller `cc` between two values.
    // TRLC-LINKS: REQ-FW-060, REQ-FW-064
    fn fs_cc(&mut self, (n, cc): (u8, u8), (on, off): (u8, u8)) {
        let ch = match self.settings.routing.control_channel {
            ChannelSel::Ch(c) => c,
            ChannelSel::Omni => 0,
        };
        self.foot.cc_on ^= 1 << n;
        let value = if self.foot.cc_on & 1 << n != 0 {
            on
        } else {
            off
        };
        self.out
            .midi
            .push((Dest::Both, Msg::Control { ch, cc, value }));
        self.changed();
    }

    /// Sequencer mode: four switches of each row are eight steps; the fifth of the upper row is
    /// the lane (hold: the previous one), that of the lower row play (hold: the other steps).
    // TRLC-LINKS: REQ-FW-003, REQ-FW-060
    fn fs_seq(&mut self, k: usize, ev: SwEv) {
        match (k, ev) {
            (4, SwEv::Tap) => self.move_lane(1),
            (4, SwEv::Hold) => self.move_lane(-1),
            (9, SwEv::Tap) => self.set_playing(!self.engine.transport.play),
            (9, SwEv::Hold) => self.turn_half(1),
            (0..=3 | 5..=8, SwEv::Press) => {
                self.seq.step = self.fs_step(k);
                self.toggle_step();
            }
            _ => {}
        }
    }
    /// The step of sequencer footswitch `k`.
    // TRLC-LINKS: REQ-FW-003, REQ-FW-064
    pub fn fs_step(&self, k: usize) -> u8 {
        let first = self.seq.step / 8 * 8;
        first + (k - (k > 4) as usize) as u8
    }

    /// What a function is called on the screen.
    // TRLC-LINKS: REQ-FW-060, REQ-FW-259
    pub fn fs_text(&self, f: FsFunc) -> String {
        match f {
            FsFunc::Block(at) => self.block_title(at),
            FsFunc::Hold(at, _) => format!("Hold {}", self.block_title(at)),
            FsFunc::Snapshot(s) => format!("Snapshot {}", s + 1),
            FsFunc::Looper(c) => c.name().into(),
            FsFunc::Cc { cc, .. } => format!("CC {cc}"),
            f => fixed_text(f).into(),
        }
    }
}

// TRLC-LINKS: REQ-FW-060, REQ-FW-259
fn fixed_text(f: FsFunc) -> &'static str {
    match f {
        FsFunc::Tap => "Tap",
        FsFunc::Tuner => "Tuner",
        FsFunc::PresetUp => "Preset up",
        FsFunc::PresetDown => "Preset down",
        FsFunc::ExtAmp(_) => "Ext amp",
        FsFunc::Play => "Play drums",
        _ => "",
    }
}
