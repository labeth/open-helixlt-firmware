// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The pins that the chips drive in a scenario, compared by helixlt-sim with our lists.
use crate::Ctx;
use std::path::PathBuf;

/// The lists, from `host/`: the host and the panel, the DSPs, and what a DSP drives only when the host names it
/// (`guess`: an error in a scenario that does not name the pin, see [`errors`]).
const LISTS: [&str; 3] = [
    "pins.txt",
    "../dsp/board/pins.txt",
    "../dsp/board/pins-guess.txt",
];

/// What helixlt-sim says at the end of a line about a driven pin of the third list.
const GUESS: &str = "driven, but the list has only a guess for it";

/// What helixlt-sim says of a chip that drives nothing.
// TRLC-LINKS: REQ-FW-362
fn idle(chip: &str) -> String {
    format!("error: {chip}: no driven pin seen")
}

/// Writes the lists into one file, for `--driven-pins`.
// TRLC-LINKS: REQ-FW-362
pub fn list(ctx: &Ctx) -> Result<PathBuf, String> {
    let mut all = String::new();
    for name in LISTS {
        let path = ctx.root.join(name);
        all += &std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    let out = ctx.out.join("driven-pins.txt");
    std::fs::write(&out, all).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(out)
}

/// The chips that run in a scenario: the panel with a firmware, the DSPs unless `args` leave them out, and none
/// that stays `off`.
// TRLC-LINKS: REQ-FW-362
pub fn chips(args: &[String], has_panel: bool, off: &[String]) -> Vec<&'static str> {
    let has_dsps = !args.iter().any(|a| a == "--no-dsp");
    let runs = [
        ("host", true),
        ("dsp1", has_dsps),
        ("dsp2", has_dsps),
        ("panel", has_panel),
    ];
    let runs = runs.into_iter().filter(|r| r.1).map(|r| r.0);
    runs.filter(|chip| !off.iter().any(|o| o == chip)).collect()
}

/// The chips that a scenario keeps `off`, but that drive a pin or are not in this output of helixlt-sim.
// TRLC-LINKS: REQ-FW-362
pub fn not_off(log: &str, off: &[String]) -> Vec<String> {
    let is_off = |chip: &&String| log.contains(&format!("driven pins: {}", idle(chip)));
    let others = off.iter().filter(|chip| !is_off(chip));
    others
        .map(|chip| format!("driven pins: {chip} does not stay off"))
        .collect()
}

/// What is wrong with the comparison in this output of helixlt-sim: a pin that failed, or a chip that ran and
/// was not compared. The idle program that stands in for a missing panel firmware drives nothing, nor does a DSP
/// that does not run: no error. A pin
/// that is only a guess (`CHIP PIN`) has to be driven when the scenario names it in `guessed`, and must not be
/// otherwise.
// TRLC-LINKS: REQ-FW-362
pub fn errors(log: &str, chips: &[&str], guessed: &[String]) -> Vec<String> {
    let said: Vec<&str> = log
        .lines()
        .filter_map(|l| l.strip_prefix("driven pins: "))
        .collect();
    let is_compared = |chip: &str| {
        let count = said
            .iter()
            .find_map(|l| l.strip_prefix(chip)?.strip_prefix(": "));
        count.is_some_and(|c| c.contains(" driven pins compared") && !c.starts_with("0 "))
    };
    let still = ["panel", "dsp1", "dsp2"].map(|c| (idle(c), chips.contains(&c)));
    let is_idle = |l: &str| {
        still
            .iter()
            .any(|(idle, runs)| !runs && l.starts_with(idle))
    };
    let is_guess = |l: &str, pin: &str| {
        let rest = l.strip_prefix("error: ").and_then(|l| l.strip_prefix(pin));
        rest.is_some_and(|r| r.starts_with(" (") && r.ends_with(GUESS))
    };
    let is_named = |l: &str| guessed.iter().any(|pin| is_guess(l, pin));
    let failed = said
        .iter()
        .filter(|l| l.starts_with("error: ") && !is_idle(l) && !is_named(l));
    let missed = guessed
        .iter()
        .filter(|pin| !said.iter().any(|l| is_guess(l, pin)));
    let absent = chips.iter().filter(|c| !is_compared(c));
    // (the program that stands in for the panel's own is there to drive all of them)
    let left = |l: &&&str| l.starts_with("panel: ") && l.contains("in the list, not driven");
    let is_ours = chips.contains(&"panel");
    let left = said.iter().filter(left).filter(move |_| is_ours);
    failed
        .chain(left)
        .map(|l| format!("driven pins: {l}"))
        .chain(absent.map(|c| format!("driven pins: {c} was not compared")))
        .chain(missed.map(|pin| format!("driven pins: {pin} is named as a guess, but not driven")))
        .collect()
}

/// Whether the comparison alone gave the run this error, so that [`errors`] says all there is: its exit status
/// takes the place of the run's own. A run that a core or the firmware ended is one that stopped at `end`, before
/// `time`, with no power cut in its log.
// TRLC-LINKS: REQ-FW-362
pub fn explain(err: &str, log: &str, (end, time): (f64, f64)) -> bool {
    let is_whole = end >= time || log.contains(" s power cut (");
    err.ends_with("exit status: 12") && is_whole
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "stop: time\n\
        driven pins: host: 43 driven pins compared, 43 of them with a source not recorded\n\
        driven pins: dsp1: 3 driven pins compared, 1 of them with a source not recorded: DPI2\n";

    // TRLC-LINKS: REQ-FW-362
    #[test]
    fn every_chip_that_runs_has_to_be_compared() {
        assert_eq!(errors(LOG, &["host", "dsp1"], &[]), [""; 0]);
        assert_eq!(
            errors(LOG, &["host", "dsp1", "dsp2"], &[]),
            ["driven pins: dsp2 was not compared"]
        );
        assert_eq!(
            errors("", &["host"], &[]),
            ["driven pins: host was not compared"]
        );
        let none = LOG.replace("43 driven", "0 driven");
        assert_eq!(
            errors(&none, &["host"], &[]),
            ["driven pins: host was not compared"]
        );
    }

    // TRLC-LINKS: REQ-FW-362
    #[test]
    fn a_pin_that_is_not_in_the_list_is_an_error() {
        let bad = "error: dsp1 DAI9 (SPORT, first at 0.1 s): driven, but not in the list";
        let log = format!("driven pins: {bad}\n{LOG}");
        assert_eq!(
            errors(&log, &["host", "dsp1"], &[]),
            [format!("driven pins: {bad}")]
        );
    }

    // TRLC-LINKS: REQ-FW-362
    #[test]
    fn a_scenario_drives_exactly_the_guessed_pins_that_it_names() {
        let line = |pin: &str| format!("error: dsp1 {pin} (SRU, first at 1.4 s): {GUESS}");
        let log = format!(
            "driven pins: {}\ndriven pins: {}\n{LOG}",
            line("DAI5"),
            line("DAI20")
        );
        let of = |pins: &[&str]| {
            let named: Vec<_> = pins.iter().map(|p| format!("dsp1 {p}")).collect();
            errors(&log, &["host", "dsp1"], &named)
        };
        assert_eq!(of(&["DAI5", "DAI20"]), [""; 0]);
        assert_eq!(of(&["DAI5"]), [format!("driven pins: {}", line("DAI20"))]);
        assert_eq!(of(&[]).len(), 2);
        let missing = "driven pins: dsp1 DAI2 is named as a guess, but not driven";
        assert_eq!(of(&["DAI5", "DAI20", "DAI2"]), [missing]);
        // a pin that is in no list cannot be named
        let other = log.replace(GUESS, "driven, but not in the list");
        assert_eq!(
            errors(&other, &["host", "dsp1"], &["dsp1 DAI5".into()]).len(),
            3
        );
    }

    // TRLC-LINKS: REQ-FW-362
    #[test]
    fn only_the_idle_program_of_the_panel_may_drive_nothing() {
        let log = format!("driven pins: {}, nothing compared\n{LOG}", idle("panel"));
        assert_eq!(errors(&log, &["host", "dsp1"], &[]), [""; 0]);
        assert_eq!(errors(&log, &["host", "dsp1", "panel"], &[]).len(), 2);
        let host = log.replace("error: panel", "error: host");
        assert_eq!(errors(&host, &["host", "dsp1"], &[]).len(), 1);
    }

    // TRLC-LINKS: REQ-FW-362
    #[test]
    fn a_dsp_that_stays_off_drives_nothing() {
        let off = ["dsp2".to_string()];
        let log = format!("{LOG}driven pins: {}, nothing compared\n", idle("dsp2"));
        assert_eq!(errors(&log, &["host", "dsp1"], &[]), [""; 0]);
        assert_eq!(not_off(&log, &off), [""; 0]);
        let wrong = ["driven pins: dsp2 does not stay off"];
        let runs = log.replace("error: dsp2: no", "dsp2: 4");
        assert_eq!(not_off(&runs, &off), wrong);
        assert_eq!(not_off("", &off), wrong);
    }

    // TRLC-LINKS: REQ-FW-362
    #[test]
    fn the_panel_has_to_drive_its_whole_list() {
        let panel =
            "driven pins: panel: 14 driven pins compared, 14 of them with a source not recorded";
        let all = format!("{LOG}{panel}\n");
        let some = format!("{LOG}{panel}; in the list, not driven: P0.27\n");
        assert_eq!(errors(&all, &["host", "dsp1", "panel"], &[]), [""; 0]);
        assert_eq!(errors(&some, &["host", "dsp1", "panel"], &[]).len(), 1);
        assert_eq!(errors(&some, &["host", "dsp1"], &[]), [""; 0]);
    }

    // TRLC-LINKS: REQ-FW-362
    #[test]
    fn a_run_that_ended_early_is_not_explained_by_the_pins() {
        let err = "helixlt-sim run: exit status: 12";
        assert!(explain(err, "", (3.5, 3.5)));
        assert!(!explain(err, "", (3.499, 3.5)));
        assert!(!explain(err, "", (f64::NAN, 3.5)));
        let cut = "2.900000 s power cut (12 eMMC blocks written)";
        assert!(explain(err, cut, (2.9, 4.0)));
        assert!(!explain("exit status: 3", "", (3.5, 3.5)));
    }

    // TRLC-LINKS: REQ-FW-362
    #[test]
    fn the_chips_follow_from_the_arguments() {
        let no_dsp = ["--no-dsp".to_string()];
        assert_eq!(chips(&no_dsp, false, &[]), ["host"]);
        assert_eq!(chips(&no_dsp, true, &[]), ["host", "panel"]);
        assert_eq!(chips(&[], false, &[]), ["host", "dsp1", "dsp2"]);
        assert_eq!(chips(&[], false, &["dsp2".into()]), ["host", "dsp1"]);
    }
}
