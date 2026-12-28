// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! What DSP 2 gave to the converters, recorded and checked in every scenario with DSPs: sound only where sound
//! belongs, and nothing above the ceiling. A listener would hear both at once, and an expectation that asks for
//! enough sound on one slot hears neither.
use crate::sim::wav_read;
use crate::timeline::{pieces, time_of};
use std::path::{Path, PathBuf};

/// The ceiling of the output guard (`dsp/blocks/guard.c`), and by how much the low level is below full level: 7 bits
/// (`dsp/engine/hw_line.c`).
const CEILING: f64 = 0.95;
const LOW: f64 = 1.0 / 128.0;

/// A line to the converters: its slots that may carry sound (docs/dsp-protocol.md, converter outputs), and the file
/// of a scenario that does not name one.
pub struct Line {
    pin: &'static str,
    slots: &'static [usize],
    file: &'static str,
}
const LINES: [Line; 2] = [
    // the sends get nothing from any preset yet; XLR and main
    Line {
        pin: "dsp2:P18",
        slots: &[4, 5, 6, 7],
        file: "main.wav",
    },
    // the headphones and S/PDIF: silent until the pin has been measured (docs/first-trials.md)
    Line {
        pin: "dsp2:P20",
        slots: &[],
        file: "phones.wav",
    },
];

/// Adds the lines that the arguments of a scenario do not record, and names all recordings; `file` is where the
/// simulator writes each. One of an earlier run is removed, for it would answer for this one.
// TRLC-LINKS: REQ-FW-497
pub fn record(
    args: &mut Vec<String>,
    file: impl Fn(&str) -> PathBuf,
) -> Vec<(&'static Line, PathBuf)> {
    let of_line = |l: &'static Line| {
        let named = args
            .iter()
            .find_map(|a| a.split_once('=').filter(|a| a.0 == l.pin));
        let name = named.map_or(l.file, |a| a.1).to_string();
        (l, named.is_some(), name)
    };
    let all: Vec<_> = LINES.iter().map(of_line).collect();
    for (l, _, name) in all.iter().filter(|a| !a.1) {
        args.extend(["--dai-out".into(), format!("{}={name}", l.pin)]);
    }
    let files: Vec<_> = all.iter().map(|(l, _, name)| (*l, file(name))).collect();
    files.iter().for_each(|f| drop(std::fs::remove_file(&f.1)));
    files
}

/// What the run says beside the recording.
struct Run<'a> {
    console: &'a str,
    /// The simulator's own output, with the times of the recordings.
    sim_log: &'a str,
}

/// What is wrong with the recordings of a run with this console and simulator's output, and the lines for its report.
// TRLC-LINKS: REQ-FW-497
pub fn check_all(
    recorded: &[(&Line, PathBuf)],
    (console, sim_log): (&str, &str),
) -> (Vec<String>, String) {
    let run = Run { console, sim_log };
    let heard = recorded.iter().map(|r| check(r, &run));
    let (wrong, largest): (Vec<_>, Vec<_>) = heard.unzip();
    let lines = largest.iter().map(|l| format!("    {l}\n"));
    (wrong.concat(), lines.collect())
}

/// What is wrong with a recording, and its largest samples for the report.
// TRLC-LINKS: REQ-FW-497
fn check((line, file): &(&Line, PathBuf), run: &Run) -> (Vec<String>, String) {
    let read = std::fs::read(file).ok().and_then(|b| wav_read(&b));
    let Some((slots, _, x)) = read.filter(|r| !r.2.is_empty()) else {
        // without a graph there is no sound to record, and none at a pin that is an input
        let is_due = !line.slots.is_empty() && run.console.contains("dsp 2 graph live");
        let none = format!("{}: nothing was recorded", line.pin);
        return (is_due.then(|| none.clone()).into_iter().collect(), none);
    };
    // full level from any start on: then the lower ceiling does not hold for the whole recording
    let is_low = run.console.contains("outputs held low true")
        && !run.console.contains("outputs held low false");
    let most = CEILING * if is_low { LOW } else { 1.0 };
    let times = pieces(run.sim_log, &file.display().to_string());
    let at = |i: usize| format!("{:.3} s", time_of(&times, i / slots));
    let mut errs = Vec::new();
    let wrong = |i: usize| x[i] != 0.0 && !line.slots.contains(&(i % slots));
    if let Some(i) = (0..x.len()).find(|i| wrong(*i)) {
        errs.push(format!("sound on slot {} from {}", i % slots, at(i)));
    }
    if let Some(i) = x.iter().position(|v| v.abs() > most) {
        errs.push(format!(
            "slot {} above the ceiling of {:.1} dBFS from {}",
            i % slots,
            db(most),
            at(i)
        ));
    }
    let peaks: Vec<f64> = (0..slots).map(|s| peak(&x, (s, slots))).collect();
    let all: Vec<String> = peaks.iter().map(|p| format!("{:.1}", db(*p))).collect();
    let said = errs.into_iter().map(|e| format!("{}: {e}", line.pin));
    let largest = format!("{}: largest samples in dBFS {}", line.pin, all.join(" "));
    (said.collect(), largest)
}

// TRLC-LINKS: REQ-FW-497
fn slot(x: &[f64], (s, slots): (usize, usize)) -> Vec<f64> {
    x.iter().skip(s).step_by(slots).copied().collect()
}

// TRLC-LINKS: REQ-FW-497
fn peak(x: &[f64], at: (usize, usize)) -> f64 {
    slot(x, at).iter().fold(0.0, |m, v| m.max(v.abs()))
}

// TRLC-LINKS: REQ-FW-497
fn db(v: f64) -> f64 {
    20.0 * v.max(1e-12).log10()
}

/// `outputs FILE...`: the same check for recordings of the main line that are there already. The console of the
/// run is beside `sim/`, as the scenarios leave it.
// TRLC-LINKS: REQ-FW-497
pub fn of_files(files: &[String]) -> Result<(), String> {
    let mut bad = 0;
    for f in files {
        let p = Path::new(f);
        let name = p.file_stem().unwrap_or_default().to_string_lossy();
        let name = name.trim_end_matches("-out").to_string() + ".console";
        let beside = p.parent().and_then(Path::parent).map(|d| d.join(name));
        let beside = beside.unwrap_or_default();
        let console =
            std::fs::read_to_string(&beside).unwrap_or_else(|_| "dsp 2 graph live".into());
        let sim_log = beside.with_extension("sim.log");
        let sim_log = std::fs::read_to_string(sim_log).unwrap_or_default();
        let run = Run {
            console: &console,
            sim_log: &sim_log,
        };
        let (errs, largest) = check(&(&LINES[0], p.into()), &run);
        println!("{f}\n    {largest}");
        errs.iter().for_each(|e| println!("    {e}"));
        bad += usize::from(!errs.is_empty());
    }
    match bad {
        _ if files.is_empty() => Err("outputs: no recording named".into()),
        0 => Ok(()),
        n => Err(format!(
            "outputs: {n} of {} recordings are wrong",
            files.len()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::wav_bytes;

    const FULL: &str = "dsp 2 graph live, outputs held low false";

    /// Half a second of a tone of `level` on the slots 4 to 7.
    // TRLC-LINKS: REQ-FW-497
    fn tone(level: f64) -> Vec<f64> {
        let v = |t: usize| level * (t as f64 * 0.0144).sin();
        let slots = |t| (0..8).map(move |s| if s < 4 { 0.0 } else { v(t) });
        (0..24_000).flat_map(slots).collect()
    }

    /// What the check says of the recording `x`; each test has a file of its own.
    // TRLC-LINKS: REQ-FW-497
    fn said(name: &str, x: &[f64], console: &str) -> Vec<String> {
        let f = std::env::temp_dir().join(format!("ohfw-outputs-{}-{name}", std::process::id()));
        std::fs::write(&f, wav_bytes(8, x)).unwrap();
        let sim_log = format!("{}: frames from 1.5 s: 24000\n", f.display());
        let run = Run {
            console,
            sim_log: &sim_log,
        };
        let r = check(&(&LINES[0], f.clone()), &run).0;
        let _ = std::fs::remove_file(&f);
        r
    }

    #[test]
    // TRLC-LINKS: REQ-FW-497
    fn a_clean_tone_passes_up_to_the_ceiling() {
        assert_eq!(said("clean", &tone(0.94), FULL), [""; 0]);
        let loud = said("loud", &tone(0.96), FULL);
        assert!(loud.len() == 1 && loud[0].contains("above the ceiling of -0.4 dBFS from 1.5"));
        let low = "dsp 2 graph live, outputs held low true";
        assert_eq!(said("low", &tone(0.007), low), [""; 0]);
        let not_low = said("not-low", &tone(0.008), low);
        assert!(not_low[0].contains("above the ceiling of -42.6 dBFS"));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-497
    fn an_output_that_is_one_word_late_is_found() {
        let mut x = tone(0.1);
        x.insert(0, 0.0);
        x.pop();
        let e = said("late", &x, FULL);
        assert!(
            e[0].starts_with("dsp2:P18: sound on slot 0 from 1.500 s"),
            "{e:?}"
        );
    }

    #[test]
    // TRLC-LINKS: REQ-FW-497
    fn nothing_recorded_is_wrong_when_a_graph_played() {
        assert_eq!(said("none", &[], FULL), ["dsp2:P18: nothing was recorded"]);
        assert_eq!(said("no-dsp", &[], "dsp boot failed"), [""; 0]);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-497
    fn both_converter_lines_are_recorded() {
        let dir = std::env::temp_dir().join(format!("ohfw-lines-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("phones.wav"), "of an earlier run").unwrap();
        let mut args = ["--dai-out", "dsp2:P18=out.wav"].map(String::from).to_vec();
        let all = record(&mut args, |f| dir.join(f));
        assert_eq!(args[2..], ["--dai-out", "dsp2:P20=phones.wav"]);
        assert_eq!(
            all.iter().map(|a| a.1.clone()).collect::<Vec<_>>(),
            ["out.wav", "phones.wav"].map(|f| dir.join(f))
        );
        assert!(!dir.join("phones.wav").exists());
        std::fs::remove_dir(&dir).unwrap();
    }

    #[test]
    // TRLC-LINKS: REQ-FW-497
    fn sound_on_the_line_of_the_headphones_is_found() {
        let run = Run {
            console: FULL,
            sim_log: "",
        };
        let f = std::env::temp_dir().join(format!("ohfw-phones-{}", std::process::id()));
        let none = check(&(&LINES[1], f.clone()), &run).0;
        std::fs::write(&f, wav_bytes(8, &tone(0.1))).unwrap();
        let some = check(&(&LINES[1], f.clone()), &run).0;
        std::fs::remove_file(&f).unwrap();
        assert_eq!(none, [""; 0]);
        assert!(some[0].starts_with("dsp2:P20: sound on slot 4"), "{some:?}");
    }
}
