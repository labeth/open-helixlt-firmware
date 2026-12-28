// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Host firmware build and simulator tool.
//!
//! ```text
//! cargo run -p ohfw-xtask -- build    [--release] [--sim]   images into target/ohfw/
//! cargo run -p ohfw-xtask -- package  [--dsp FILE]          + simulator package (placeholders)
//! cargo run -p ohfw-xtask -- run      [--script F] [--time T] [-- extra helixlt-sim args]
//! cargo run -p ohfw-xtask -- simtest  [NAME...]             scripted scenarios in tests/sim/
//! cargo run -p ohfw-xtask -- preview                         UI pages rendered on the PC
//! cargo run -p ohfw-xtask -- fits [stereo:]MODULE.ohx... whether a chain of sounds fits the unit
//! cargo run -p ohfw-xtask -- rig PRESET.json SCRIPT.txt MODULE.ohx...  a preset, its switches and pedal
//! cargo run -p ohfw-xtask -- fixture  [--dsp FILE]          eMMC image with the drive region claimed
//! cargo run -p ohfw-xtask -- rescue                         rescue image and its package (docs/rescue-image.md)
//! cargo run -p ohfw-xtask -- rescue-test [NAME...]          its scenarios in tests/rescue/
//! cargo run -p ohfw-xtask -- mutants [--units | NAME...]    each of its rules taken away (tests/mutants.txt)
//! ```
//!
//! Hard rules (owner decisions ADR-FW-SIMULATOR-ONLY, ADR-FW-PANEL-KEEPS-UNIT-FIRMWARE):
//! nothing here writes to a unit; packages are built with hxpkg placeholder records, which
//! hxpkg lints as errors for a device target; the panel firmware (record 3) is read from the
//! owner's own update package at build time (`OHFW_VENDOR_HXF`), written only into
//! `target/`, never into the repository, and never modified.

mod build;
mod drive;
mod editor;
mod fits;
mod fixture;
mod mutants;
mod needs;
mod outputs;
mod package;
mod pins;
mod png;
mod preview;
mod rescue;
mod rescuetest;
mod rig;
mod sim;
mod starts;
mod startsrun;
mod timeline;
mod update;
mod verdict;

use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug)]
pub struct Ctx {
    /// `host/` of the firmware repository.
    pub root: PathBuf,
    /// `host/target/ohfw/`.
    pub out: PathBuf,
    pub release: bool,
}

impl Ctx {
    /// The panel firmware for the simulator, when the owner has an update package.
    // TRLC-LINKS: REQ-FW-021
    pub fn panel_image(&self) -> PathBuf {
        self.out.join("panel.img")
    }
    // TRLC-LINKS: REQ-FW-023
    pub fn profile(&self) -> &'static str {
        if self.release {
            "release"
        } else {
            "debug"
        }
    }
}

// TRLC-LINKS: REQ-FW-020, REQ-FW-023, REQ-FW-024, REQ-FW-259
pub fn run(cmd: &mut Command) -> Result<(), String> {
    let desc = format!("{cmd:?}");
    let st = cmd.status().map_err(|e| format!("{desc}: {e}"))?;
    if st.success() {
        Ok(())
    } else {
        Err(format!("{desc}: {st}"))
    }
}

// TRLC-LINKS: REQ-FW-020, REQ-FW-023, REQ-FW-024, REQ-FW-259
pub fn read(p: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))
}

// TRLC-LINKS: REQ-FW-020, REQ-FW-023, REQ-FW-024, REQ-FW-259
pub fn write(p: &Path, b: &[u8]) -> Result<(), String> {
    std::fs::write(p, b).map_err(|e| format!("{}: {e}", p.display()))
}

// TRLC-LINKS: REQ-FW-020, REQ-FW-023, REQ-FW-024, REQ-FW-259
fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

/// The build context of the command line `args`.
// TRLC-LINKS: REQ-FW-020, REQ-FW-023, REQ-FW-024, REQ-FW-259
fn context(args: &[String]) -> Ctx {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let ctx = Ctx {
        // OHFW_OUT: a separate output directory, so parallel runs do not share packages,
        // fixtures and logs
        out: std::env::var_os("OHFW_OUT")
            .map(PathBuf::from)
            .unwrap_or_else(|| root.join("target/ohfw")),
        root,
        release: !args.iter().any(|a| a == "--debug"),
    };
    std::fs::create_dir_all(&ctx.out).expect("target/ohfw");
    ctx
}

/// Images, the simulator package and the eMMC fixture (what `run`, `fixture` and `simtest`
/// start from).
// TRLC-LINKS: REQ-FW-024
fn sim_setup(ctx: &Ctx, own: &[String], fresh: bool) -> Result<(), String> {
    build::build(ctx, true)
        .and_then(|_| package::package(ctx, arg(own, "--dsp")))
        .and_then(|_| {
            if fresh {
                Ok(())
            } else {
                fixture::fixture(ctx).map(|_| ())
            }
        })
}

// TRLC-LINKS: REQ-FW-024
fn run_sim(ctx: &Ctx, own: &[String], extra: &[String]) -> Result<(), String> {
    sim_setup(ctx, own, extra.iter().any(|a| a == "--fresh")).and_then(|_| {
        let script = arg(own, "--script").map(PathBuf::from);
        let time = arg(own, "--time").unwrap_or_else(|| "3s".into());
        let run = sim::SimRun {
            script: script.as_deref(),
            time: &time,
            extra,
        };
        sim::run(ctx, &run).map(|_| ())
    })
}

// TRLC-LINKS: REQ-FW-020, REQ-FW-023, REQ-FW-024, REQ-FW-259
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ctx = context(&args);
    let (own, extra) = match args.iter().position(|a| a == "--") {
        Some(i) => (&args[..i], args[i + 1..].to_vec()),
        None => (&args[..], Vec::new()),
    };
    if let Err(e) = command(&ctx, own, &extra) {
        eprintln!("ohfw-xtask: {e}");
        std::process::exit(1);
    }
}

/// Runs the subcommand `own[0]`; `extra` are the arguments after `--`.
// TRLC-LINKS: REQ-FW-020
// ENGMODEL-LINKS: FLOW-FW-BUILD
fn command(ctx: &Ctx, own: &[String], extra: &[String]) -> Result<(), String> {
    match own.first().map(String::as_str) {
        Some("build") => build::build(ctx, own.iter().any(|a| a == "--sim")).map(|_| ()),
        // a package for a unit: no simulator features (build() refuses the test hooks)
        Some("package") => {
            build::build(ctx, false).and_then(|_| package::package(ctx, arg(own, "--dsp")))
        }
        Some("run") => run_sim(ctx, own, extra),
        Some("rescue") => rescue::package(ctx),
        Some("mutants") => mutants::mutants(ctx, &own[1..]),
        Some("rescue-test") => rescuetest::test(ctx, &own[1..]),
        Some("fixture") => sim_setup(ctx, own, false),
        Some("simtest") => sim_setup(ctx, own, false).and_then(|_| sim::simtest(ctx, &own[1..])),
        Some("starts") => startsrun::command(ctx, &own[1..]),
        _ => pc_command(ctx, own),
    }
}

/// The subcommands that need no image of the firmware.
// TRLC-LINKS: REQ-FW-259, REQ-FW-297
fn pc_command(ctx: &Ctx, own: &[String]) -> Result<(), String> {
    match own.first().map(String::as_str) {
        Some("preview") => preview::preview(ctx),
        Some("fits") => fits::fits(&own[1..]),
        Some("outputs") => outputs::of_files(&own[1..]),
        Some("rig") => rig::rig(&own[1..]),
        _ => {
            eprintln!(
                "usage: ohfw-xtask build|package|run|simtest|starts|preview|rescue|rescue-test|mutants|fits|outputs|rig (see the crate docs)"
            );
            std::process::exit(2)
        }
    }
}
