// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! `mutants [NAME...]`: takes the safety rules of the rescue image away, one at a time, and runs the
//! test that has to notice. The rules are in `tests/mutants.txt`; the sources in this repository
//! have no switches for it. Everything happens in copies of the two repositories in the output folder,
//! which hold the last commits.
//!
//! ```text
//! [NAME]
//! file PATH                     from the folder that holds both repositories
//! - OLD                         lines that stand there once, without their indentation
//! + NEW                         what stands there instead; none: the lines go away
//! test ARGS                     of `cargo test --offline`, or
//! scenario NAME                 of `rescue-test`
//! ```
use crate::{read, run, write, Ctx};
use std::path::{Path, PathBuf};
use std::process::Command;

const REPOS: [&str; 2] = ["open-helixlt-firmware", "open-helixlt-sdk"];

#[derive(Debug, Default, PartialEq, Eq)]
struct Mutant {
    name: String,
    file: String,
    old: Vec<String>,
    new: Vec<String>,
    test: Vec<String>,
    scenario: String,
}

// TRLC-LINKS: REQ-FW-044
fn parse(src: &str) -> Result<Vec<Mutant>, String> {
    let mut all: Vec<Mutant> = Vec::new();
    for (n, l) in (1..).zip(src.lines()) {
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        if let Some(name) = l.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            let name = name.into();
            all.push(Mutant {
                name,
                ..Default::default()
            });
            continue;
        }
        let m = all.last_mut().ok_or(format!("line {n}: before a name"))?;
        match l.split_once(' ') {
            Some(("file", f)) => m.file = f.into(),
            Some(("-", t)) => m.old.push(t.trim().into()),
            Some(("+", t)) => m.new.push(t.trim().into()),
            Some(("test", t)) => m.test = t.split_whitespace().map(String::from).collect(),
            Some(("scenario", t)) => m.scenario = t.into(),
            _ => return Err(format!("line {n}: {l}")),
        }
    }
    let is_whole = |m: &Mutant| {
        !m.file.is_empty() && !m.old.is_empty() && m.test.is_empty() != m.scenario.is_empty()
    };
    match all.iter().find(|m| !is_whole(m)) {
        Some(m) => Err(format!("{}: a file, old lines and one test", m.name)),
        None => Ok(all),
    }
}

/// `src` with the mutant's lines exchanged.
// TRLC-LINKS: REQ-FW-044
fn changed(src: &str, m: &Mutant) -> Result<String, String> {
    let lines: Vec<&str> = src.lines().collect();
    let here = |w: &[&str]| w.iter().zip(&m.old).all(|(a, b)| a.trim() == b);
    let windows = lines.windows(m.old.len()).enumerate();
    let found: Vec<usize> = windows.filter(|w| here(w.1)).map(|w| w.0).collect();
    let [at] = found.as_slice() else {
        return Err(format!(
            "{}: the lines stand there {} times",
            m.name,
            found.len()
        ));
    };
    let (before, rest) = lines.split_at(*at);
    let (_, after) = rest.split_at(m.old.len());
    let new: Vec<&str> = m.new.iter().map(String::as_str).collect();
    Ok([before, &new, after].concat().join("\n") + "\n")
}

/// Fresh copies of the last commits, side by side as the originals.
// TRLC-LINKS: REQ-FW-044
fn copies(ctx: &Ctx) -> Result<PathBuf, String> {
    let from = ctx.root.join("../..");
    let to = ctx.out.join("mutants");
    let _ = std::fs::remove_dir_all(&to);
    std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
    for d in std::fs::read_dir(&from).map_err(|e| e.to_string())? {
        let d = d.map_err(|e| e.to_string())?;
        let name = d.file_name();
        let is_ours = REPOS.iter().any(|r| name == *r);
        if !is_ours && name.to_string_lossy().starts_with("open-") {
            let target = d.path().canonicalize().map_err(|e| e.to_string())?;
            std::os::unix::fs::symlink(target, to.join(name)).map_err(|e| e.to_string())?;
        }
    }
    for r in REPOS {
        run(Command::new("git")
            .args(["clone", "-q", "--shared"])
            .args([from.join(r), to.join(r)]))?;
    }
    // the register code is made beside the sources and is no part of the commit
    let registers = "open-helixlt-sdk/crates";
    run(Command::new("cp")
        .args(["-r", "--no-clobber"])
        .arg(from.join(registers))
        .arg(to.join("open-helixlt-sdk")))?;
    Ok(to)
}

/// Whether the test fails with the change. A program that does not build proves nothing.
// TRLC-LINKS: REQ-FW-044
fn is_noticed(dir: &Path, m: &Mutant) -> Result<bool, String> {
    let host = dir.join("open-helixlt-firmware/host");
    let repo = m.file.split('/').next().unwrap_or_default();
    let cargo = || {
        let mut c = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
        c.env("CARGO_TARGET_DIR", dir.join("target"))
            .env("OHFW_OUT", dir.join("out"));
        c
    };
    if !m.scenario.is_empty() {
        let mut c = cargo();
        let tool = ["run", "--offline", "-q", "-p", "ohfw-xtask", "--"];
        run(c.current_dir(&host).args(tool).arg("rescue"))?;
        // the client of a scenario: without it the scenario would fail for that alone
        let mut c = cargo();
        c.current_dir(&host).args(["build", "--offline", "-q"]);
        run(c.args(["-p", "ohfw-diag"]))?;
        let mut c = cargo();
        let c = c.current_dir(&host).args(tool);
        return Ok(run(c.args(["rescue-test", &m.scenario])).is_err());
    }
    let at = if repo == REPOS[1] && !m.test.iter().any(|a| a.starts_with("ohfw")) {
        dir.join(repo)
    } else {
        host
    };
    let mut c = cargo();
    c.current_dir(&at).args(["test", "--offline", "-q"]);
    run(c.args(&m.test).arg("--no-run"))?;
    let mut c = cargo();
    c.current_dir(&at).args(["test", "--offline", "-q"]);
    Ok(run(c.args(&m.test)).is_err())
}

// TRLC-LINKS: REQ-FW-044
pub fn mutants(ctx: &Ctx, names: &[String]) -> Result<(), String> {
    let list = read(&ctx.root.join("tests/mutants.txt"))?;
    let mut all = parse(&String::from_utf8_lossy(&list))?;
    let fast = names == ["--units"];
    all.retain(|m| match names {
        [] => true,
        _ if fast => m.scenario.is_empty(),
        _ => names.contains(&m.name),
    });
    if all.is_empty() {
        return Err("no such mutant".into());
    }
    let dir = copies(ctx)?;
    let mut bad = 0;
    for m in &all {
        let file = dir.join(&m.file);
        let good = read(&file)?;
        write(
            &file,
            changed(&String::from_utf8_lossy(&good), m)?.as_bytes(),
        )?;
        let r = is_noticed(&dir, m);
        write(&file, &good)?;
        bad += usize::from(r != Ok(true));
        match r {
            Ok(true) => eprintln!("noticed  {}", m.name),
            Ok(false) => eprintln!("SURVIVED {}", m.name),
            Err(e) => eprintln!("ERROR    {}: {e}", m.name),
        }
    }
    eprintln!("{} mutants, {bad} not noticed", all.len());
    if bad == 0 {
        Ok(())
    } else {
        Err("mutants".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "[a]\nfile x/y.rs\n- one\n- two\n+ three\ntest -p x\n";

    #[test]
    // TRLC-LINKS: REQ-FW-044
    fn lines_are_exchanged_where_they_stand_once() {
        let m = &parse(LIST).unwrap()[0];
        assert_eq!(
            changed("0\n  one\n    two\n4\n", m).unwrap(),
            "0\nthree\n4\n"
        );
        assert!(changed("one\n", m).is_err());
        assert!(changed("one\ntwo\none\ntwo\n", m).is_err());
        assert!(parse("[a]\nfile x\n- one\n").is_err());
        assert!(parse("file x\n").is_err());
    }

    /// The list names lines that are there.
    #[test]
    // TRLC-LINKS: REQ-FW-044
    fn every_mutant_fits_the_sources() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../..");
        let list =
            std::fs::read_to_string(root.join("open-helixlt-firmware/host/tests/mutants.txt"));
        for m in parse(&list.unwrap()).unwrap() {
            let src = std::fs::read_to_string(root.join(&m.file)).unwrap();
            assert!(changed(&src, &m).is_ok_and(|c| c != src), "{}", m.name);
        }
    }
}
