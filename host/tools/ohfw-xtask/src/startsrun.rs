// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The runs of the scenarios of [`crate::starts`], and the digest of what they have tried
//! (docs/failed-starts.md):
//!
//! ```text
//! starts [NAME...]        those with NAME in their names; without a NAME all, then the digest
//! starts --part K/N       part K of N, for runs side by side, each with an OHFW_OUT of its own
//! starts --join DIR...    the digest, when the parts in these OHFW_OUTs are all N of the same start
//! ```
use crate::{sim, starts, Ctx};
use std::collections::BTreeSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

const DIGEST: &str = "starts.digest";
const PART: &str = "starts.part";
/// What makes a scenario's text into a run and judges it.
const RUNNER: [&str; 2] = [include_str!("sim.rs"), include_str!("update.rs")];

// TRLC-LINKS: REQ-FW-381, REQ-FW-382
pub fn command(ctx: &Ctx, args: &[String]) -> Result<(), String> {
    match args {
        [join, dirs @ ..] if join == "--join" => join_parts(ctx, dirs),
        [part, k_of_n] if part == "--part" => run_part(ctx, k_of_n),
        names => run_named(ctx, names),
    }
}

// TRLC-LINKS: REQ-FW-382
fn digest(ctx: &Ctx) -> Result<String, String> {
    repo_policy::starts_digest(&ctx.root.join(".."))
}

/// The digest goes into host/tests/starts.digest.
// TRLC-LINKS: REQ-FW-382
fn all_tried(ctx: &Ctx, digest: &str) -> Result<(), String> {
    crate::write(&ctx.out.join(DIGEST), format!("{digest}\n").as_bytes())?;
    eprintln!("all starts tried, digest {digest}");
    Ok(())
}

// TRLC-LINKS: REQ-FW-381, REQ-FW-382
fn run_named(ctx: &Ctx, names: &[String]) -> Result<(), String> {
    starts::setup(ctx)?;
    let mut list = starts::scenarios(ctx);
    if !names.is_empty() {
        list.retain(|(n, _)| names.iter().any(|x| n.contains(x)));
    }
    if list.is_empty() {
        return Err("no start has such a name".into());
    }
    let digest = digest(ctx)?;
    sim::generated(ctx, &list)?;
    match names {
        [] => all_tried(ctx, &digest),
        _ => Ok(()),
    }
}

/// `K/N`, with K from 1 to N.
// TRLC-LINKS: REQ-FW-382
fn k_of_n(text: &str) -> Option<(usize, usize)> {
    let (k, n) = text.split_once('/')?;
    let (k, n) = (k.parse().ok()?, n.parse().ok()?);
    (1..=n).contains(&k).then_some((k, n))
}

// TRLC-LINKS: REQ-FW-381, REQ-FW-382
fn run_part(ctx: &Ctx, part: &str) -> Result<(), String> {
    let (k, n) = k_of_n(part).ok_or("--part needs K/N")?;
    let file = ctx.out.join(PART);
    // the word of an earlier run is not one for this
    if file.exists() {
        std::fs::remove_file(&file).map_err(|e| e.to_string())?;
    }
    starts::setup(ctx)?;
    let all = starts::scenarios(ctx).into_iter();
    let list: Vec<_> = all.skip(k - 1).step_by(n).collect();
    let digest = digest(ctx)?;
    let tools = tools(ctx)?;
    let failed: Vec<_> = list
        .iter()
        .filter(|s| run_once(ctx, s, &tools).is_err())
        .map(|(name, _)| name.as_str())
        .collect();
    if !failed.is_empty() {
        return Err(format!("failed: {}", failed.join(" ")));
    }
    crate::write(&file, format!("{k}/{n} {digest}\n").as_bytes())
}

/// The images and the simulator, which every scenario runs with.
// TRLC-LINKS: REQ-FW-382
fn tools(ctx: &Ctx) -> Result<Vec<Vec<u8>>, String> {
    let simulator = sim::simulator(ctx)?;
    let images = ["host.img", "unit-host.img", "asleep.img"].map(|n| ctx.out.join(n));
    let read = |p: &PathBuf| std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()));
    [&simulator].into_iter().chain(&images).map(read).collect()
}

/// What a scenario has passed with: its text, the images, the simulator and what ran it, to the byte.
// TRLC-LINKS: REQ-FW-382
fn passed_with(text: &str, tools: &[Vec<u8>]) -> String {
    let mut h = DefaultHasher::new();
    (text, tools, RUNNER).hash(&mut h);
    format!("{:016x}", h.finish())
}

/// A scenario that has passed with exactly the same is not run again, so that a part goes on after a mend.
// TRLC-LINKS: REQ-FW-382
fn run_once(ctx: &Ctx, scenario: &(String, String), tools: &[Vec<u8>]) -> Result<(), String> {
    let (name, text) = scenario;
    let file = ctx.out.join(format!("{name}.passed"));
    let with = passed_with(text, tools);
    if std::fs::read_to_string(&file).is_ok_and(|w| w == with) {
        eprintln!("{name}: has passed with the same images and simulator");
        return Ok(());
    }
    sim::generated(ctx, std::slice::from_ref(scenario))?;
    crate::write(&file, with.as_bytes())
}

// TRLC-LINKS: REQ-FW-382
fn join_parts(ctx: &Ctx, dirs: &[String]) -> Result<(), String> {
    let read = |d: &String| {
        let file = Path::new(d).join(PART);
        std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))
    };
    let parts: Vec<String> = dirs.iter().map(read).collect::<Result<_, _>>()?;
    let digest = digest(ctx)?;
    match is_whole(&parts, &digest) {
        true => all_tried(ctx, &digest),
        false => Err(format!(
            "not all parts of the start as it is now ({digest}): {parts:?}"
        )),
    }
}

/// The parts are 1 to N of N, each run with the start that has this digest.
// TRLC-LINKS: REQ-FW-382
fn is_whole(parts: &[String], digest: &str) -> bool {
    let numbers = parts.iter().map(|p| {
        let (part, of) = p.trim().split_once(' ')?;
        k_of_n(part).filter(|(_, n)| of == digest && *n == parts.len())
    });
    let numbers: Option<BTreeSet<_>> = numbers.collect();
    numbers.is_some_and(|n| !n.is_empty() && n.len() == parts.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // TRLC-LINKS: REQ-FW-382
    fn a_change_of_anything_is_another_run() {
        let runs = [
            ("a", vec![vec![1], vec![2]]),
            ("b", vec![vec![1], vec![2]]),
            ("a", vec![vec![1], vec![3]]),
            ("a", vec![vec![1, 2], vec![]]),
        ];
        let with: BTreeSet<_> = runs.iter().map(|(t, i)| passed_with(t, i)).collect();
        assert_eq!(with.len(), runs.len());
        assert_eq!(passed_with("a", &runs[0].1), passed_with("a", &runs[0].1));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-382
    fn only_all_parts_of_one_start_are_whole() {
        let is_whole =
            |p: &[&str]| is_whole(&p.iter().map(|s| s.to_string()).collect::<Vec<_>>(), "d");
        assert!(is_whole(&["2/2 d\n", "1/2 d\n"]));
        let wrong: [&[&str]; 6] = [
            &[],
            &["1/2 d"],
            &["1/2 d", "1/2 d"],
            &["1/2 d", "2/2 e"],
            &["1/3 d", "2/3 d"],
            &["0/1 d"],
        ];
        for w in wrong {
            assert!(!is_whole(w), "{w:?}");
        }
    }
}
