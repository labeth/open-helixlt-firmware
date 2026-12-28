// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! What a scenario needs that not every computer has, and which scenarios of a run did run.
use std::ffi::OsString;

/// What this run has.
#[derive(Clone, Debug, Default)]
pub struct Has {
    pub panel: bool,
    /// The engine image given with `--dsp`.
    pub dsp: Option<String>,
    /// The sounds given with `OHFW_SOUNDS`.
    pub sounds: Option<OsString>,
}

/// What is missing for the line `#! needs …` with these words after `needs`.
// TRLC-LINKS: REQ-FW-024
pub fn missing(need: &[&str], has: &Has) -> Result<Option<String>, String> {
    let dsp = has.dsp.as_deref();
    let (is_there, what) = match need {
        ["panel"] => (has.panel, "the panel's firmware".into()),
        ["dsp"] => (dsp.is_some(), "an engine (--dsp FILE)".into()),
        // an engine that misbehaves has its name in its path (dsp/harness/misbehave/build.sh)
        ["dsp", name] => (
            dsp.is_some_and(|d| d.contains(name)),
            format!("the engine {name} (--dsp FILE)"),
        ),
        ["sounds"] => (has.sounds.is_some(), "real sounds (OHFW_SOUNDS)".into()),
        _ => return Err(format!("unknown need: {}", need.join(" "))),
    };
    Ok((!is_there).then_some(what))
}

/// How the scenarios of a run ended.
#[derive(Debug, Default)]
pub struct Count {
    pub passed: u32,
    pub failed: u32,
    /// Something was missing for them.
    pub skipped: u32,
    /// Those that `--without` names.
    pub left_out: u32,
}

impl Count {
    // TRLC-LINKS: REQ-FW-024
    pub fn line(&self) -> String {
        let Count {
            passed,
            failed,
            skipped,
            left_out,
        } = self;
        format!("{passed} passed, {failed} failed, {skipped} SKIPPED, {left_out} left out")
    }

    /// A run in which nothing ran has shown nothing; in a complete one nothing may be missing.
    // TRLC-LINKS: REQ-FW-024
    pub fn result(&self, is_complete: bool) -> Result<(), String> {
        let is_missing = is_complete && self.skipped > 0;
        if self.failed > 0 || is_missing || self.passed == 0 {
            return Err(self.line());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn what_is_missing_is_named() {
        let needs: [&[&str]; 4] = [&["panel"], &["dsp"], &["dsp", "lost-link"], &["sounds"]];
        let is_missing = |has: &Has| needs.map(|n| missing(n, has).unwrap().is_some());
        let nothing = Has::default();
        assert_eq!(is_missing(&nothing), [true; 4]);
        let engine = Has {
            dsp: Some("target/engine.ldr".into()),
            ..nothing.clone()
        };
        assert_eq!(is_missing(&engine), [true, false, true, true]);
        let all = Has {
            panel: true,
            dsp: Some("misbehave/lost-link/engine.ldr".into()),
            sounds: Some("items".into()),
        };
        assert_eq!(is_missing(&all), [false; 4]);
        assert!(missing(&["dps"], &all).is_err(), "a slip of the pen");
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn a_run_that_shows_too_little_fails() {
        let run = |passed, failed, skipped| Count {
            passed,
            failed,
            skipped,
            left_out: 1,
        };
        let ends = |c: Count| (c.result(false).is_ok(), c.result(true).is_ok());
        assert_eq!(ends(run(2, 0, 0)), (true, true));
        assert_eq!(ends(run(2, 0, 1)), (true, false));
        assert_eq!(ends(run(2, 1, 0)), (false, false));
        assert_eq!(ends(run(0, 0, 0)), (false, false));
    }
}
