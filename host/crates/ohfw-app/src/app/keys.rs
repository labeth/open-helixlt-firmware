// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Notes and controllers: MIDI in, the keys part, drum pads, and what a MIDI source plays.
use super::{App, Dest, FsMode};
use crate::controls::{Control, SwEv};
use crate::engine::{self, wire::played, LoopTo};
use crate::midi::{self, Msg, Port};
use crate::preset::*;

/// Notes of the keys part that sound because a key or the sustain pedal is down.
#[derive(Clone, Debug)]
pub struct KeysState {
    held: [bool; 128],
    sustained: [bool; 128],
    pub sustain: bool,
}

impl Default for KeysState {
    // TRLC-LINKS: REQ-FW-002
    fn default() -> Self {
        KeysState {
            held: [false; 128],
            sustained: [false; 128],
            sustain: false,
        }
    }
}

/// Notes of a MIDI source that sound on MIDI out.
#[derive(Clone, Debug)]
pub struct SourceNotes {
    /// The DSP on which the source runs.
    dsp: usize,
    ch: u8,
    held: [bool; 128],
}

impl Default for SourceNotes {
    // TRLC-LINKS: REQ-FW-405
    fn default() -> Self {
        SourceNotes {
            dsp: 0,
            ch: 0,
            held: [false; 128],
        }
    }
}

/// What the looper does by controllers 60, 61, 65 and 66 below 64, and from there on (spec 10 §2.2).
const LOOPER_CC: [(u8, [LoopTo; 2]); 4] = [
    (60, [LoopTo::Overdub, LoopTo::Record]),
    (61, [LoopTo::Stop, LoopTo::Play]),
    (65, [LoopTo::Reverse(false), LoopTo::Reverse(true)]),
    (66, [LoopTo::Half(false), LoopTo::Half(true)]),
];

// TRLC-LINKS: REQ-FW-002
fn unit(v: u8) -> f32 {
    v as f32 / 127.0
}

impl App {
    // TRLC-LINKS: REQ-FW-002, REQ-FW-009, REQ-FW-076, REQ-FW-078, REQ-FW-079
    // ENGMODEL-LINKS: IF-FW-MIDI, FLOW-FW-MIDI, DO-FW-MIDI-MESSAGE
    pub fn midi_in(&mut self, from: Port, m: Msg) {
        self.forward_midi(from, &m);
        let r = self.settings.routing;
        if r.clock_receive {
            self.midi_clock(&m);
        }
        let Some(ch) = m.channel() else { return };
        if r.drum_channel.accepts(ch) {
            return self.drum_note(&m);
        }
        let used = r.control_channel.accepts(ch) && self.control_message(&m);
        if !used && r.keys_accepts(ch) {
            self.keys_message(&m);
        }
    }

    /// Software thru and the DIN/USB bridges.
    // TRLC-LINKS: REQ-FW-078
    fn forward_midi(&mut self, from: Port, m: &Msg) {
        let (din, usb) = midi::forward(&self.settings.routing, from, m);
        for (on, dest) in [(din, Dest::Din), (usb, Dest::Usb)] {
            if on {
                self.out.midi.push((dest, m.clone()));
            }
        }
    }

    /// A note on the drum channel plays the drums.
    // TRLC-LINKS: REQ-FW-009
    fn drum_note(&mut self, m: &Msg) {
        match *m {
            Msg::NoteOn { note, vel, .. } => {
                let v = self.settings.velocity.apply(vel);
                self.engine.note_on(DRUMS, note, v);
            }
            Msg::NoteOff { note, .. } => self.engine.note_off(DRUMS, note),
            _ => {}
        }
    }

    /// Notes, bend and controllers for the keys part.
    // TRLC-LINKS: REQ-FW-002, REQ-FW-098
    fn keys_message(&mut self, m: &Msg) {
        match *m {
            Msg::NoteOn { note, vel, .. } => self.key(note, Some(vel)),
            Msg::NoteOff { note, .. } => self.key(note, None),
            Msg::PitchBend { value, .. } => {
                let range = self.preset.keys.bend as f32;
                let up = (value as f32 - 8192.0) / 8192.0;
                self.engine.bend(KEYS, up * range);
            }
            Msg::Control { cc, value, .. } => self.keys_controller(cc, value),
            Msg::ChannelAftertouch { value, .. } => {
                let v = unit(value);
                self.engine.control(KEYS, engine::Control::Aftertouch, v);
            }
            _ => {}
        }
    }
    // TRLC-LINKS: REQ-FW-002, REQ-FW-098
    fn keys_controller(&mut self, cc: u8, value: u8) {
        let v = unit(value);
        match cc {
            1 => self.engine.control(KEYS, engine::Control::ModWheel, v),
            11 => self.engine.control(KEYS, engine::Control::Expression, v),
            64 => self.set_sustain(value >= 64),
            123 => self.end_all_notes(),
            120..=127 => {} // for the keyboard as a whole, not for a sound
            _ => self.engine.control(KEYS, engine::Control::Other(cc), v),
        }
    }

    /// A key goes down with a velocity, or up.
    // TRLC-LINKS: REQ-FW-002
    fn key(&mut self, note: u8, vel: Option<u8>) {
        let n = note as i32 + 12 * self.preset.keys.octave as i32;
        let Ok(n) = u8::try_from(n) else { return };
        let i = n as usize;
        if i > 127 {
            return;
        }
        self.keys.held[i] = vel.is_some();
        match vel {
            Some(v) => self
                .engine
                .note_on(KEYS, n, self.preset.keys.velocity.apply(v)),
            None if self.keys.sustain => self.keys.sustained[i] = true,
            None => self.engine.note_off(KEYS, n),
        }
    }

    /// Sustain on, or off: the notes whose keys are up end.
    // TRLC-LINKS: REQ-FW-002
    fn set_sustain(&mut self, on: bool) {
        self.keys.sustain = on;
        let v = on as u8 as f32;
        self.engine.control(KEYS, engine::Control::Sustain, v);
        if on {
            return;
        }
        let left = core::mem::replace(&mut self.keys.sustained, [false; 128]);
        for n in (0..128).filter(|n| left[*n] && !self.keys.held[*n]) {
            self.engine.note_off(KEYS, n as u8);
        }
    }

    /// Controller 123 is the way out of a note that hangs: it lets go of the sustain pedal too.
    // TRLC-LINKS: REQ-FW-002
    fn end_all_notes(&mut self) {
        self.all_notes_off();
        if self.keys.sustain {
            self.set_sustain(false);
        }
    }

    /// End what sounds. The foot stays on the sustain pedal, which holds what is played from now on.
    // TRLC-LINKS: REQ-FW-002, REQ-FW-462
    pub fn all_notes_off(&mut self) {
        self.keys = KeysState {
            sustain: self.keys.sustain,
            ..KeysState::default()
        };
        self.engine.all_notes_off(KEYS);
    }

    /// Transpose the keys part; what sounds ends first.
    // TRLC-LINKS: REQ-FW-002, REQ-FW-061
    pub fn set_octave(&mut self, o: i8) {
        self.all_notes_off();
        self.preset.keys.octave = o;
        self.edited();
    }

    // ------------------------------------------------------------ control channel

    /// Messages on the control channel (functions follow the published MIDI map of spec 10
    /// §2.2 where one exists). Returns whether the message had a function.
    // TRLC-LINKS: REQ-FW-079
    fn control_message(&mut self, m: &Msg) -> bool {
        match *m {
            Msg::Program { program, .. } if self.settings.routing.pc_receive => {
                self.load_preset(program as u16);
                true
            }
            Msg::Control { cc, value, .. } => self.control_change(cc, value),
            _ => false,
        }
    }
    // TRLC-LINKS: REQ-FW-079
    fn control_change(&mut self, cc: u8, value: u8) -> bool {
        match cc {
            1..=3 => self.pedal(cc as usize - 1, unit(value)),
            49..=53 => self.short_press(cc - 49),
            54..=58 => self.short_press(cc - 54 + 6),
            59 => self.switch(Control::Toe, SwEv::Press),
            60..=67 => return self.looper_control(cc, value),
            _ => return self.page_control(cc, value),
        }
        true
    }
    /// A controller has no end that could be waited for: footswitch `n` goes down and up at once.
    // TRLC-LINKS: REQ-FW-079, REQ-FW-060
    fn short_press(&mut self, n: u8) {
        for ev in [SwEv::Press, SwEv::Release, SwEv::Tap] {
            self.footswitch(n, ev);
        }
    }
    /// Controllers 60–67: the looper; 64 (at 64 or more) taps the tempo, 67 turns the looper
    /// footswitch mode on (64 or more) or off.
    // TRLC-LINKS: REQ-FW-079, REQ-FW-074
    fn looper_control(&mut self, cc: u8, value: u8) -> bool {
        let down = value >= 64;
        let looper = LOOPER_CC.iter().find(|(c, _)| *c == cc);
        match (looper, cc) {
            (Some((_, to)), _) => self.loop_to(to[down as usize]),
            (None, 62) => self.looper(LooperCmd::PlayOnce),
            (None, 63) => self.looper(LooperCmd::Undo),
            (None, 64) if down => self.tap(),
            (None, 67) => self.looper_mode(down),
            _ => return false,
        }
        true
    }
    /// Controllers 68 (tuner), 69 (snapshot) and 71 (footswitch mode).
    // TRLC-LINKS: REQ-FW-079
    fn page_control(&mut self, cc: u8, value: u8) -> bool {
        match cc {
            68 => self.toggle_tuner(),
            69 => self.snapshot_control(value),
            71 => {
                let m = FsMode::ALL.get(value as usize);
                self.set_fs_mode(*m.unwrap_or(&FsMode::Looper));
            }
            _ => return false,
        }
        true
    }
    /// Controller 69: snapshot 0–7, 8 the next, 9 the previous.
    // TRLC-LINKS: REQ-FW-079, REQ-FW-007
    fn snapshot_control(&mut self, value: u8) {
        let n = SNAPSHOTS as u8;
        match value {
            0..=7 => self.select_snapshot(value),
            8 => self.select_snapshot((self.preset.snapshot + 1) % n),
            9 => self.select_snapshot((self.preset.snapshot + n - 1) % n),
            _ => {}
        }
    }

    // ------------------------------------------------------------ MIDI source

    /// A MIDI source (guitar to MIDI) on DSP `dsp` has played: what (see [`played`]), the
    /// note or controller, and its value.
    // TRLC-LINKS: REQ-FW-268, REQ-FW-404
    pub fn source_event(&mut self, dsp: usize, (kind, a, value): (u32, u32, f32)) {
        let route = self.engine.source();
        if let Some(part) = route.plays {
            self.engine.pass_on(dsp, part, (kind, a, value));
        }
        if kind == played::ALL_OFF {
            return self.end_source_notes();
        }
        let Some(ch) = route.channel.checked_sub(1) else {
            return;
        };
        let Some(m) = source_msg(ch, (kind, a, value)) else {
            return;
        };
        if let Msg::NoteOn { note, .. } | Msg::NoteOff { note, .. } = m {
            (self.source.dsp, self.source.ch) = (dsp, ch);
            self.source.held[note as usize] = kind == played::NOTE_ON;
        }
        self.out.midi.push((Dest::Both, m));
    }

    /// The notes of the source that sound on MIDI out end.
    // TRLC-LINKS: REQ-FW-404, REQ-FW-405
    fn end_source_notes(&mut self) {
        let SourceNotes { ch, held, .. } = core::mem::take(&mut self.source);
        for note in (0..128).filter(|n| held[*n as usize]) {
            let m = Msg::NoteOff { ch, note, vel: 0 };
            self.out.midi.push((Dest::Both, m));
        }
    }

    /// DSP `dsp` has another graph or none: a source that ran there cannot end its notes any more.
    // TRLC-LINKS: REQ-FW-405
    pub fn source_gone(&mut self, dsp: usize) {
        if self.source.dsp == dsp {
            self.end_source_notes();
        }
    }

    /// The MIDI out channel for the notes of the source, 0 for none; those that sound end on the old one.
    // TRLC-LINKS: REQ-FW-268, REQ-FW-405
    pub fn set_source_channel(&mut self, channel: u8) {
        self.end_source_notes();
        self.preset.source.channel = channel;
        self.engine.set_source_channel(channel);
        self.edited();
    }
}

/// What a MIDI source has played, on channel `ch`.
// TRLC-LINKS: REQ-FW-268
fn source_msg(ch: u8, (kind, a, value): (u32, u32, f32)) -> Option<Msg> {
    let (note, value7) = (a as u8 & 0x7F, (value.clamp(0.0, 1.0) * 127.0) as u8);
    Some(match kind {
        played::NOTE_OFF => Msg::NoteOff { ch, note, vel: 0 },
        played::NOTE_ON => {
            let vel = value7.max(1);
            Msg::NoteOn { ch, note, vel }
        }
        played::BEND => bend(ch, value),
        played::CONTROL => Msg::Control {
            ch,
            cc: note,
            value: value7,
        },
        _ => return None,
    })
}

/// A bend of `semitones` for a receiver with the usual range of two.
// TRLC-LINKS: REQ-FW-268
fn bend(ch: u8, semitones: f32) -> Msg {
    let v = 8192.0 + semitones / 2.0 * 8192.0;
    Msg::PitchBend {
        ch,
        value: v.clamp(0.0, 16383.0) as u16,
    }
}
