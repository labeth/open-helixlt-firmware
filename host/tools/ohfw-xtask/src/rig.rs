// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Plays a stored preset with the unit's own code: loads it, steps on its footswitches, moves the
//! pedal, and writes what the DSPs are sent as a script for `dsp-render`.
use crate::read;
use ohfw_app::bench::Unit;
use ohfw_app::controls::Control;
use ohfw_app::engine::wire::Msg;
use ohfw_app::files::Kind;
use ohfw_app::fixture::MemFiles;
use ohfw_app::pjson;
use ohfw_app::preset::FS_SLOTS;
use std::fmt::Write;
use std::path::PathBuf;

/// Time for the preset to load, before the first step, in ms.
const LOAD_MS: u64 = 2000;
/// Time after each step, in ms.
const STEP_MS: u64 = 400;
/// The main loop's pass on the bench, in ms.
const PASS_MS: u64 = 10;
const PEDAL_STEPS: u16 = 20;

/// The unit with what it has sent and shown.
struct Rig {
    unit: Unit,
    /// Time in ms since the preset was chosen.
    ms: u64,
    script: String,
    lines: Vec<String>,
}

/// Which snapshot is chosen and which blocks are on.
type Played = (u8, Vec<bool>);

impl Rig {
    /// A unit with the sounds `files`, which plays the preset.
    // TRLC-LINKS: REQ-FW-333
    fn new(preset: &str, files: &[Vec<u8>]) -> Result<Rig, String> {
        let mut mem = MemFiles::default();
        let add = |data: &Vec<u8>| mem.add(Kind::Module, data).name;
        let names: Vec<String> = files.iter().map(add).collect();
        let mut unit = Unit::with(mem);
        if let Some((file, why)) = unit.app.library.refused().first() {
            let n = names.iter().take_while(|n| *n != file).count() + 1;
            return Err(format!("sound {n}: {}", why.text()));
        }
        let p = pjson::from_json(preset).map_err(|e| e.0)?;
        unit.app.use_preset(p);
        let mut rig = Rig {
            unit,
            ms: 0,
            script: String::from("0 both load 250\n"),
            lines: Vec::new(),
        };
        rig.pass(LOAD_MS);
        rig.check()?;
        Ok(rig)
    }

    /// Whether everything that the preset names plays.
    // TRLC-LINKS: REQ-FW-333
    fn check(&self) -> Result<(), String> {
        let app = &self.unit.app;
        app.loaded()
            .unwrap_or(Err("the preset is not loaded".into()))?;
        if let Some(why) = app.playing().problems.first() {
            return Err(why.clone());
        }
        match app.preset.blocks().count() {
            0 => Err("the preset has no sound".into()),
            _ => Ok(()),
        }
    }

    /// Let `ms` go by; what is sent goes into the script.
    // TRLC-LINKS: REQ-FW-333
    fn pass(&mut self, ms: u64) {
        for _ in 0..ms / PASS_MS {
            for (dsp, msgs) in (1..).zip(self.unit.wait(PASS_MS)) {
                msgs.iter()
                    .for_each(|m| self.script += &line(self.ms, dsp, m));
            }
            self.ms += PASS_MS;
        }
    }

    // TRLC-LINKS: REQ-FW-333
    fn played(&self) -> Played {
        let p = &self.unit.app.preset;
        let on = p.blocks().map(|(at, _)| self.unit.app.is_heard(at));
        (p.snapshot, on.collect())
    }

    /// Note what plays after the step `what`.
    // TRLC-LINKS: REQ-FW-333
    fn note(&mut self, what: &str) {
        let (snapshot, on) = self.played();
        let on: String = on.iter().map(|on| if *on { '1' } else { '0' }).collect();
        let [one, two] = self.unit.app.playing().permille;
        let line = format!(
            "{} {what}: snapshot {}, on {on}, load {one} and {two} permille",
            self.ms,
            snapshot + 1
        );
        self.lines.push(line);
    }

    /// Every footswitch twice, so that what it turns off is on again; whether any changed what
    /// plays.
    // TRLC-LINKS: REQ-FW-333
    fn switches(&mut self) -> bool {
        let start = self.played();
        let mut has_changed = false;
        for n in FS_SLOTS.into_iter().chain(FS_SLOTS).map(|n| n as u8) {
            self.unit.press(Control::Fs(n));
            self.pass(STEP_MS);
            self.note(&format!("footswitch {}", n + 1));
            has_changed |= self.played() != start;
        }
        has_changed
    }

    // TRLC-LINKS: REQ-FW-333
    fn pedal(&mut self) {
        for k in 0..=PEDAL_STEPS {
            self.unit.app.pedal(0, k as f32 / PEDAL_STEPS as f32);
            self.pass(PASS_MS);
        }
        self.pass(STEP_MS);
        self.note("pedal 1");
    }
}

/// A message as a line of a script for `dsp-render`.
// TRLC-LINKS: REQ-FW-333
fn line(ms: u64, dsp: usize, m: &Msg) -> String {
    let head = (m.op as u32) << 24 | m.operands.len() as u32;
    let mut s = format!("{ms} {dsp} raw {head:08x} {:08x}", m.target);
    for w in &m.operands {
        let _ = write!(s, " {w:08x}");
    }
    s + "\n"
}

/// What the preset does step by step, and the script.
// TRLC-LINKS: REQ-FW-333
fn play(preset: &str, files: &[Vec<u8>]) -> Result<(Vec<String>, String), String> {
    let mut rig = Rig::new(preset, files)?;
    rig.note("start");
    if !rig.switches() {
        return Err("no footswitch changes what plays".into());
    }
    rig.pedal();
    Ok((rig.lines, rig.script))
}

/// Plays the preset file `args[0]` with the sounds `args[2..]` and writes the script `args[1]`.
// TRLC-LINKS: REQ-FW-333
pub fn rig(args: &[String]) -> Result<(), String> {
    let [preset, script, files @ ..] = args else {
        return Err("rig PRESET.json SCRIPT.txt MODULE.ohx...".into());
    };
    if files.is_empty() {
        return Err("no sound is given".into());
    }
    let text = String::from_utf8(read(&PathBuf::from(preset))?).map_err(|e| e.to_string())?;
    let files: Result<Vec<_>, _> = files.iter().map(|f| read(&PathBuf::from(f))).collect();
    let (lines, sent) = play(&text, &files?)?;
    lines.iter().for_each(|l| println!("{l}"));
    std::fs::write(script, sent).map_err(|e| format!("{script}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ohfw_app::fixture;
    use ohfw_app::preset::{Block, Preset, GUITAR};
    use ohfw_screen::samples::{self, Sample};

    /// A preset with these sounds as it is stored, with a pedal on the first control of the first
    /// sound; and the files of the sounds.
    // TRLC-LINKS: REQ-FW-333
    fn stored(sounds: &[&Sample]) -> (String, Vec<Vec<u8>>) {
        let mut u = Unit::new();
        sounds.iter().for_each(|s| u.add(GUITAR, s));
        let mut p = u.app.preset.clone();
        p.pedals[0].target = ohfw_app::preset::PedalTarget::Param((GUITAR, 0), 0);
        let files = sounds.iter().map(|s| fixture::file(&fixture::module(s)));
        (pjson::to_json(&p), files.collect())
    }

    #[test]
    // TRLC-LINKS: REQ-FW-333
    fn the_switches_and_the_pedal_are_played() {
        let (preset, files) = stored(&[&samples::DRIVE, &samples::REVERB]);
        let (lines, script) = play(&preset, &files).unwrap();
        let on = |k: usize| lines[k].split(", ").nth(1).unwrap();
        assert_eq!(
            [0, 1, 2, 11, 12].map(on),
            ["on 11", "on 01", "on 00", "on 10", "on 11"]
        );
        assert!(lines[0].starts_with("2000 start: snapshot 1, on 11, load "));
        assert_eq!(lines.len(), 22);
        // the operations that a DSP is sent from one time to another
        let sent = |from: u64, to: u64, op: &str| {
            let words = script.lines().map(|l| l.split(' ').collect::<Vec<_>>());
            let mut mine = words.filter(|w| (from..to).contains(&w[0].parse().unwrap()));
            mine.any(|w| w[2] == "raw" && w[3].starts_with(op))
        };
        let pedal = 2000 + 20 * 400;
        assert!(sent(0, 2000, "02"), "the graph");
        assert!(sent(2000, 2400, "08"), "the first bypass");
        assert!(
            !sent(2000, pedal, "06") && sent(pedal, pedal + 200, "06"),
            "the pedal"
        );
    }

    #[test]
    // TRLC-LINKS: REQ-FW-333
    fn a_preset_that_does_not_play_whole_fails() {
        let (preset, files) = stored(&[&samples::DRIVE, &samples::REVERB]);
        let why = |preset: &str, files: &[Vec<u8>]| play(preset, files).unwrap_err();
        let missing = why(&preset, &files[..1]);
        assert_eq!(missing, "org.openhelix.reverb.hall: Not in the library");
        let broken = [files[0].clone(), files[1][..100].to_vec()];
        assert!(why(&preset, &broken).starts_with("sound 2: "));
        assert!(!why("{", &files).is_empty());
        let empty = pjson::to_json(&Preset::empty("Empty"));
        assert_eq!(why(&empty, &files), "the preset has no sound");
    }

    #[test]
    // TRLC-LINKS: REQ-FW-333
    fn a_preset_that_is_too_much_fails() {
        let mut m = fixture::module(&samples::DRIVE);
        m.cycles = 260_000;
        let mut p = Preset::empty("Too much");
        let file = fixture::file(&m);
        let mut mem = MemFiles::default();
        mem.add(Kind::Module, &file);
        let mut u = Unit::with(mem);
        let item = u.app.library.items()[0].clone();
        let open = ohfw_app::library::Open::read(&item, &mut u.files).unwrap();
        let block: Block = open.block();
        (0..3).for_each(|k| assert!(p.insert((GUITAR, k), block.clone())));
        let why = play(&pjson::to_json(&p), &[file]).unwrap_err();
        assert!(why.contains("processor time"), "{why}");
    }

    #[test]
    // TRLC-LINKS: REQ-FW-333
    fn a_preset_that_switches_nothing_fails() {
        let (_, files) = stored(&[&samples::DRIVE]);
        let mut u = Unit::new();
        u.add(GUITAR, &samples::DRIVE);
        let mut p = u.app.preset.clone();
        p.fs = [ohfw_app::preset::FsFunc::None; 12];
        let why = play(&pjson::to_json(&p), &files).unwrap_err();
        assert_eq!(why, "no footswitch changes what plays");
    }

    #[test]
    // TRLC-LINKS: REQ-FW-333
    fn a_run_without_sounds_fails() {
        let args = ["preset.json", "script.txt"].map(String::from);
        assert_eq!(rig(&args).unwrap_err(), "no sound is given");
        assert!(rig(&args[..1]).unwrap_err().starts_with("rig PRESET.json"));
    }
}
