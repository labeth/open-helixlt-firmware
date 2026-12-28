// ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
//! Plays sounds block by block on the engine and in soundc's measurement, with the same input, notes,
//! settings and response, and compares the longest blocks: what the host counts for a sound must hold on
//! the engine.
//!
//! Usage: library-cost BLOCKS FILE.ohx ...
//! BLOCKS at the default settings, as many at random ones, and as many with a response of 3 s; more than
//! the longest period of a sound. Exit status 1: a sound takes more than it says.

use dsp_tests::eng::{Engine, Sim, BLOCK};
use dsp_tests::proto::*;
use dsp_tests::snd;
use soundc::sim::Runner;
use soundpack::dspx::Image;
use soundpack::module::{MAX_IR_SAMPLES, PF_IR, PF_MODEL, PF_TEMPO};
use soundpack::{limits, Module};
use std::process::ExitCode;

/// EV_NOTE_ON and EV_NOTE_OFF of block.h.
const NOTE_ON: u32 = 1;
const NOTE_OFF: u32 = 2;
const SLOT: u32 = 1;
const RESPONSE: u32 = 2;
/// Blocks of a setting; the notes of a chord, struck when it begins and released in its middle.
const SETTING: usize = 32;
const CHORD: u32 = 16;

/// One sound on both sides, and the largest figures: on the engine, in soundc.
struct Pair<'a> {
    sound: &'a Module,
    image: &'a Image,
    engine: Sim,
    alone: Runner,
    noise: u32,
    most: [u64; 2],
}

impl Pair<'_> {
    /// 0..1, the same in every run.
    // TRLC-LINKS: REQ-FW-234
    fn random(&mut self) -> f32 {
        self.noise = self
            .noise
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        (self.noise >> 8) as f32 / (1 << 24) as f32
    }

    // TRLC-LINKS: REQ-FW-234
    fn set(&mut self, k: usize, v: f32) -> Result<(), String> {
        let answer = self.engine.ask([OP_PARAM_SET, SLOT], &[k as u32, f(v), 0]);
        if answer != ST_OK {
            return Err(format!("the engine refuses parameter {k}: {answer}"));
        }
        self.alone.param(k, v)
    }

    /// New values for all controls that a player can turn.
    // TRLC-LINKS: REQ-FW-234
    fn turn_all(&mut self) -> Result<(), String> {
        for k in 0..self.sound.params.len() {
            let p = &self.sound.params[k];
            let (min, range, flags) = (p.min, p.max - p.min, p.flags);
            if flags & (PF_IR | PF_MODEL | PF_TEMPO) == 0 {
                let v = min + range * self.random();
                self.set(k, v)?;
            }
        }
        Ok(())
    }

    /// The notes of block `k` of a setting.
    // TRLC-LINKS: REQ-FW-234
    fn notes(&mut self, k: usize) -> Result<(), String> {
        let on = k == 0;
        if self.image.events & 1 << NOTE_ON == 0 || !(on || k == SETTING / 2) {
            return Ok(());
        }
        for note in (36..).step_by(3).take(CHORD as usize) {
            if on {
                self.engine.send(&[note_on(PART_SYNTH, note, 0.8)]);
                self.alone.event(NOTE_ON, &[note, f(0.8)])?;
            } else {
                self.engine.send(&[note_off(PART_SYNTH, note)]);
                self.alone.event(NOTE_OFF, &[note, 0])?;
            }
        }
        Ok(())
    }

    /// Plays `blocks` blocks, with new settings now and then if `turning`.
    // TRLC-LINKS: REQ-FW-234
    fn play(&mut self, blocks: usize, turning: bool) -> Result<(), String> {
        for b in 0..blocks {
            if turning && b % SETTING == 0 {
                self.turn_all()?;
            }
            self.notes(b % SETTING)?;
            let x: [f32; BLOCK] = std::array::from_fn(|_| 0.5 * self.random() - 0.25);
            let ins: Vec<_> = (0..self.image.n_in)
                .map(|c| (BUF_HW_IN + c, &x[..]))
                .collect();
            self.engine.run_v(1, &ins, &[]);
            self.engine.take();
            let engine = u64::from(self.engine.call("_shim_node_cycles", &[SLOT]).0);
            self.alone.process(&[x; 4])?;
            for (most, now) in self.most.iter_mut().zip([engine, self.alone.take_cycles()]) {
                *most = now.max(*most);
            }
        }
        Ok(())
    }
}

/// The parameters of a sound that name an impulse response.
// TRLC-LINKS: REQ-FW-234
fn responses(sound: &Module) -> Vec<usize> {
    let names_one = |k: &usize| sound.params[*k].flags & PF_IR != 0;
    (0..sound.params.len()).filter(names_one).collect()
}

impl<'a> Pair<'a> {
    /// The sound in a playing graph and in soundc; with a decaying response if `loaded`.
    // TRLC-LINKS: REQ-FW-234
    fn new(sound: &'a Module, image: &'a Image, loaded: bool) -> Result<Self, String> {
        let mut p = Pair {
            sound,
            image,
            engine: Sim::new(),
            alone: Runner::part(sound, image)?,
            noise: 1,
            most: [0; 2],
        };
        p.engine.send(&[msg(OP_MIDI_ROUTE, NONE, &[PART_SYNTH, 0])]);
        p.engine.send(&resource(1, RES_MODULE, &snd::words(image)));
        if loaded {
            p.load_response();
        }
        p.start(if loaded { RESPONSE } else { 0 })?;
        Ok(p)
    }

    // TRLC-LINKS: REQ-FW-234
    fn load_response(&mut self) {
        let samples = match self.sound.ir_samples {
            0 => MAX_IR_SAMPLES,
            n => n,
        };
        let tap = |k: u32| f(0.3 * (-6.0 * k as f32 / samples as f32).exp());
        let taps: Vec<u32> = (0..samples).map(tap).collect();
        self.engine.send(&resource(RESPONSE, RES_IR, &taps));
        self.alone.load_response(samples);
    }

    /// Builds the graph with the defaults, and `response` where one can be chosen.
    // TRLC-LINKS: REQ-FW-234
    fn start(&mut self, response: u32) -> Result<(), String> {
        let ins: Vec<u32> = (0..self.image.n_in).map(|c| BUF_HW_IN + c).collect();
        let outs: Vec<u32> = (0..self.image.n_out).map(|c| BUF_GENERAL + c).collect();
        let sound = node([SLOT, T_MODULE + 1, PART_SYNTH, 0], &ins, &outs);
        self.engine.send(&[graph_begin(), sound]);
        for k in 0..self.sound.params.len() {
            self.set(k, self.sound.params[k].default)?;
        }
        for k in responses(self.sound) {
            self.set(k, response as f32)?;
        }
        match self.engine.ask([OP_GRAPH_END, NONE], &[]) {
            ST_OK => Ok(()),
            answer => Err(format!("the engine refuses the graph: {answer}")),
        }
    }
}

/// The largest figures of one part of a sound: on the engine, in soundc.
// TRLC-LINKS: REQ-FW-234
fn compare(sound: &Module, image: &Image, blocks: usize) -> Result<[u64; 2], String> {
    let mut p = Pair::new(sound, image, false)?;
    p.play(blocks, false)?;
    p.play(blocks, true)?;
    let most = p.most;
    drop(p); // one engine at a time
    if responses(sound).is_empty() {
        return Ok(most);
    }
    let mut p = Pair::new(sound, image, true)?;
    p.play(blocks, false)?;
    Ok([0, 1].map(|k| most[k].max(p.most[k])))
}

/// Compares the parts of the sound in `file`; whether the engine keeps to what the host counts.
// TRLC-LINKS: REQ-FW-234
fn holds(file: &str, blocks: usize) -> Result<bool, String> {
    let bytes = std::fs::read(file).map_err(|e| e.to_string())?;
    let sound = Module::from_bytes(&bytes).map_err(|e| e.to_string())?;
    let items = responses(&sound).len() as u64 * u64::from(limits::IR_CYCLES);
    let counted = u64::from(sound.cycles) + u64::from(limits::SOUND) + items;
    let mut good = true;
    for (k, image) in sound.parts().enumerate() {
        let [engine, alone] = compare(&sound, image, blocks)?;
        let more = engine as i64 - alone as i64;
        let fits = engine > 0 && alone > 0 && engine <= counted;
        let word = if fits { "ok" } else { "TOO MUCH" };
        println!("{file} part {}: engine {engine}, soundc {alone} ({more:+}); the host counts {counted}: {word}", k + 1);
        good &= fits;
    }
    Ok(good)
}

// TRLC-LINKS: REQ-FW-234
fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let blocks = args.first().and_then(|n| n.parse().ok()).unwrap_or(0);
    if blocks == 0 || args.len() < 2 {
        eprintln!("usage: library-cost BLOCKS FILE.ohx ...");
        return ExitCode::FAILURE;
    }
    let mut good = true;
    for file in &args[1..] {
        good &= holds(file, blocks).unwrap_or_else(|e| {
            println!("{file}: {e}");
            false
        });
    }
    if good {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
