// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The scenarios of `ohfw-xtask starts` ([`crate::startsrun`]): images that hang or stop at each step of the start, with every loss that a
//! reset may bring, as scenarios (docs/failed-starts.md). The start is broken by a word that only simulator
//! images read (`fw/m4/src/start.rs`); the simulator starts the image of the eMMC again after each reset.
use crate::{build, sim_setup, Ctx};
use std::path::PathBuf;

/// The steps, by the numbers of `start::Step`.
const STEPS: [&str; 11] = [
    "registers",
    "board",
    "display",
    "switches",
    "usb",
    "storage",
    "panel",
    "app",
    "library",
    "inputs",
    "loop",
];
const REGISTERS: u32 = 1;
const DISPLAY: u32 = 3;
const STORAGE: u32 = 6;
const PANIC: u32 = 1 << 8;
const RESCUE_TOO: u32 = 1 << 9;
const NO_INTERRUPTS: u32 = 1 << 10;
/// The waits of the start go by 4 times as fast: 15 s for a session, 7.5 s until a start has finished. The two
/// scenarios without it try the real times ([`real_times`], [`restored`]).
const FAST: u32 = 1 << 11;

const HANG: &str = "test: this start hangs";
const FAILED: &str = "update mode: the last start failed (Failed)";
const LOST: &str = "update mode: the last start failed (Lost)";
const BACK: &str = "no update session: normal start";
const FINISHED: &str = "the start has finished";
const RESET: &str = "update: session ended, reset";
/// How each word of the simulated loader about a copy that it refuses begins. When no copy is left, the run
/// goes on with a processor that does nothing: only this tells it from a start.
const REFUSED: &str = "loader: ";
const NO_COPY: &str = "loader: no acceptable copy";

/// What a reset clears, as the simulator names it.
const FLAG: &str = "watchdog-flag";
const BACKUP: &str = "backup-registers";
const SRAM: &str = "local-sram";

/// A scenario in the making.
struct Case {
    name: String,
    /// The word that breaks the start; 0: the image is whole.
    word: u32,
    loses: String,
    /// What the backup registers hold before.
    foreign: [u32; 2],
    seconds: u32,
    /// Starts after the first one; the reset after the last of them ends the run, which is an error.
    restarts: u32,
    /// The console's texts in their order.
    order: Vec<&'static str>,
    never: Vec<&'static str>,
    /// What the loader says of a damaged copy, where the scenario has one; else it must refuse none.
    refused: Option<&'static str>,
    script: String,
}

/// An update in the middle of the second update mode, at this second.
// TRLC-LINKS: REQ-FW-383
fn update_at(second: u32) -> String {
    format!(
        "{second}s usb enumerate usb.txt\n+0 usb config 1\n+0 screenshot screen.png\n\
         +0 update whole last.bin\n"
    )
}

impl Case {
    /// A broken start in two whole rounds: an update arrives in the second, whose update mode is there from
    /// about 49 to 64 s, and a little later when the start hangs late.
    // TRLC-LINKS: REQ-FW-381, REQ-FW-382, REQ-FW-383
    fn two_rounds(name: String, word: u32) -> Self {
        let round = [HANG, HANG, HANG, FAILED];
        let order = [&round[..], &[BACK], &round, &[FINISHED, RESET]].concat();
        Case {
            name,
            word: word | FAST,
            loses: String::new(),
            foreign: [0x1234_5678, 0x9ABC_DEF0],
            seconds: 63,
            restarts: 60,
            order,
            never: vec![LOST],
            refused: None,
            script: update_at(58),
        }
    }

    // TRLC-LINKS: REQ-FW-024
    fn text(&self) -> String {
        let quoted: Vec<String> = self.order.iter().map(|t| format!("\"{t}\"")).collect();
        let [a, b] = self.foreign;
        let mut t = format!(
            "#! time {}s\n#! args --no-dsp --chip-restarts {} --host-word 0x40045000={:#x}\n\
             #! args --host-word 0x400410F8={a:#x} --host-word 0x400410FC={b:#x}\n\
             #! expect order {}\n",
            self.seconds,
            self.restarts,
            self.word,
            quoted.join(" ")
        );
        if !self.loses.is_empty() {
            t += &format!("#! args --reset-loses {}\n", self.loses);
        }
        t += &match self.refused {
            Some(line) => format!("#! expect sim \"{line}\"\n"),
            None => format!("#! expect !sim \"{REFUSED}\"\n"),
        };
        for n in &self.never {
            t += &format!("#! expect !console \"{n}\"\n");
        }
        t + &self.script
    }
}

/// How a start is broken.
const KINDS: [(&str, u32); 3] = [("hang", 0), ("deaf", NO_INTERRUPTS), ("panic", PANIC)];

/// A broken start in one round: an update arrives in the first update mode, there from about 18 to 33 s. The
/// second round is tried by the lost records, the foreign contents and [`real_times`].
// TRLC-LINKS: REQ-FW-381, REQ-FW-382
fn one_round(name: String, word: u32) -> Case {
    let mut c = Case::two_rounds(name, word);
    c.order = vec![HANG, HANG, HANG, FAILED, FINISHED, RESET];
    c.script = update_at(25);
    c.seconds = 30;
    c
}

/// Every step, hanging with interrupts and without them, and stopped by a panic.
// TRLC-LINKS: REQ-FW-381, REQ-FW-382
fn steps() -> Vec<Case> {
    (REGISTERS..)
        .zip(STEPS)
        .flat_map(|(step, name)| KINDS.map(|(kind, bits)| (step, bits, format!("{name}-{kind}"))))
        .map(|(step, bits, name)| broken_step(format!("start-{name}"), (step, bits)))
        .collect()
}

// TRLC-LINKS: REQ-FW-381, REQ-FW-382
fn broken_step(name: String, (step, bits): (u32, u32)) -> Case {
    let mut c = one_round(name, step | bits);
    if step == REGISTERS {
        // before the console runs; the next start leaves the registers alone and plays
        c.order = vec!["reset by watchdog", FINISHED];
        c.never = vec!["update mode"];
        c.seconds = 20;
        c.script.clear();
    }
    c
}

/// Every combination of what a reset may clear. Without any trace of a start there is no way in.
// TRLC-LINKS: REQ-FW-382, REQ-FW-386
fn losses() -> Vec<Case> {
    let lost = |n: usize| {
        [FLAG, BACKUP, SRAM]
            .into_iter()
            .enumerate()
            .filter(move |(i, _)| n >> i & 1 != 0)
            .map(|(_, l)| l)
            .collect::<Vec<_>>()
    };
    let case = |n: usize| {
        let l = lost(n);
        let mut c = Case::two_rounds(format!("start-loses-{}", l.join("-")), DISPLAY);
        let has = |x| l.contains(&x);
        if has(SRAM) && !has(FLAG) {
            c.order = vec![HANG, LOST, BACK, HANG, LOST, FINISHED, RESET];
            c.never = vec![FAILED];
            // four starts less than with a count
            c.script = update_at(34);
            c.seconds = 39;
        } else if has(SRAM) && has(BACKUP) {
            c.order = vec![HANG; 9];
            c.never = vec!["update mode"];
            c.seconds = 60;
            c.script.clear();
        }
        c.loses = l.join(",");
        c
    };
    (1..8).map(case).collect()
}

/// Contents of the registers: their name, what they hold before, and what the start says it puts back.
type Contents = (&'static str, [u32; 2], &'static str);

/// What the registers held before is there again after the start, and a record of ours that is damaged or old
/// does no harm.
// TRLC-LINKS: REQ-FW-384
fn foreign() -> Vec<Case> {
    let words: [Contents; 5] = [
        ("zero", [0, 0], "test: registers 00000000 00000000"),
        ("ones", [!0, !0], "test: registers ffffffff ffffffff"),
        (
            "other",
            [0x1234_5678, 0x9ABC_DEF0],
            "test: registers 12345678 9abcdef0",
        ),
        (
            "half",
            [0x4F48_5303, 7],
            "test: registers 4f485303 00000007",
        ),
        // the record of a unit that was turned off in its third start: update mode, and no former contents
        (
            "ours",
            [0x4F48_5303, !0x4F48_5303],
            "test: registers 00000000 00000000",
        ),
    ];
    let cases = |c| [foreign_broken(c), foreign_whole(c)];
    words.into_iter().flat_map(cases).collect()
}

/// A start that hangs, with these contents.
// TRLC-LINKS: REQ-FW-384
fn foreign_broken((name, w, back): Contents) -> Case {
    let mut c = Case::two_rounds(format!("start-foreign-{name}"), DISPLAY);
    c.foreign = w;
    if name == "ours" {
        c.order = vec![
            FAILED, BACK, back, HANG, HANG, HANG, FAILED, back, FINISHED, RESET,
        ];
        c.script = update_at(41);
        c.seconds = 46;
    } else {
        c.order.insert(5, back);
    }
    c
}

/// A whole image, with these contents.
// TRLC-LINKS: REQ-FW-384
fn foreign_whole((name, w, back): Contents) -> Case {
    let mut c = Case::two_rounds(format!("start-whole-{name}"), 0);
    c.foreign = w;
    c.never = vec![HANG, LOST];
    c.script.clear();
    c.order = vec!["store open", back, FINISHED];
    c.seconds = 14;
    if name == "ours" {
        c.order.insert(0, FAILED);
        c.order.insert(1, BACK);
        c.seconds = 30;
    } else {
        c.never.push(FAILED);
    }
    c
}

/// Two rounds in the times of a unit: 60 s for a session.
// TRLC-LINKS: REQ-FW-382, REQ-FW-383
fn real_times() -> Case {
    let mut c = Case::two_rounds("start-real-times".into(), DISPLAY);
    c.word = DISPLAY;
    c.script = update_at(122);
    c.seconds = 126;
    c
}

/// The short path hangs too: after three more starts the normal one has its turn.
// TRLC-LINKS: REQ-FW-382
fn rescue_hangs() -> Case {
    let mut c = Case::two_rounds("start-rescue-hangs".into(), STORAGE | RESCUE_TOO);
    let normal = [HANG; 3];
    let short = [FAILED, HANG, FAILED, HANG, FAILED, HANG];
    c.order = [&normal[..], &short, &["lcd on", HANG], &["lcd on", HANG]].concat();
    c.seconds = 75;
    c.script.clear();
    c
}

// TRLC-LINKS: REQ-FW-382
fn unit_image(ctx: &Ctx) -> PathBuf {
    ctx.out.join("unit-host.img")
}

/// A whole image as a unit gets it, which does not read the word and so has the times of a unit, is written over the broken one through
/// update mode, starts and finishes its start.
// TRLC-LINKS: REQ-FW-382, REQ-FW-385
fn restored(ctx: &Ctx) -> Case {
    let mut c = Case::two_rounds("start-restored".into(), DISPLAY);
    let image = unit_image(ctx);
    c.script = format!(
        "22s usb enumerate usb.txt\n+0 usb config 1\n+0 update host {} last.bin\n",
        image.display()
    );
    c.order = vec![
        HANG,
        HANG,
        HANG,
        FAILED,
        FINISHED,
        RESET,
        "store open",
        FINISHED,
    ];
    c.seconds = 75;
    c
}

/// Another image is written that knows nothing of our watchdog: a processor that sleeps for ever. The reset
/// at the end of update mode has stopped the watchdog, so there is no start after its own.
// TRLC-LINKS: REQ-FW-385
fn next_image(ctx: &Ctx) -> Case {
    let mut c = restored(ctx);
    c.name = "start-next-image".into();
    c.script = c.script.replace("unit-host.img", "asleep.img");
    c.order = vec![HANG, HANG, HANG, FAILED, FINISHED, RESET];
    c.never.push("PANIC");
    c.restarts = 4;
    c.seconds = 45;
    c
}

/// An update after which the card is stuck, so that the loader has no copy to start. Without its last demand
/// this run looks like a good one: it is what the others must not take for a start.
// TRLC-LINKS: REQ-FW-385
fn no_copy_left(ctx: &Ctx) -> Case {
    let mut c = next_image(ctx);
    c.name = "start-no-copy".into();
    c.script += "+0 emmc busy on\n";
    c.refused = Some(NO_COPY);
    c
}

/// `b` to a `wfi`, in local SRAM.
// TRLC-LINKS: REQ-FW-385
fn asleep() -> Vec<u8> {
    const ENTRY: u32 = 0x1000_0000;
    build::host_image(&[(ENTRY, vec![0x30, 0xBF, 0xFD, 0xE7])], ENTRY)
}

/// Each generated scenario's name and text.
// TRLC-LINKS: REQ-FW-381, REQ-FW-382
pub fn scenarios(ctx: &Ctx) -> Vec<(String, String)> {
    let mut all = steps();
    all.extend(losses());
    all.extend(foreign());
    all.extend([rescue_hangs(), real_times(), restored(ctx), next_image(ctx)]);
    all.push(no_copy_left(ctx));
    all.into_iter()
        .map(|c| (c.name.clone(), c.text()))
        .collect()
}

/// The image for a unit, then what the scenarios start from.
// TRLC-LINKS: REQ-FW-024
pub fn setup(ctx: &Ctx) -> Result<(), String> {
    let unit = build::build(ctx, false)?;
    std::fs::copy(&unit, unit_image(ctx)).map_err(|e| format!("{}: {e}", unit.display()))?;
    crate::write(&ctx.out.join("asleep.img"), &asleep())?;
    sim_setup(ctx, &[], false)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The steps here are those of the firmware, in its order.
    #[test]
    // TRLC-LINKS: REQ-FW-381
    fn the_steps_are_those_of_the_firmware() {
        let src = include_str!("../../../fw/m4/src/start.rs");
        let list = src.split_once("pub enum Step {").unwrap().1;
        let list = list.split_once("\n}").unwrap().0;
        let names: Vec<String> = list
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with("//"))
            .map(|l| l.trim_end_matches([',', ' ']).to_lowercase())
            .map(|l| l.split(' ').next().unwrap().trim_end_matches(',').into())
            .collect();
        assert_eq!(names, STEPS);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-385
    fn the_image_that_sleeps_is_whole() {
        assert!(hxpkg::images::check_host(&asleep()).is_empty());
    }

    fn all() -> Vec<(String, String)> {
        scenarios(&Ctx {
            root: PathBuf::new(),
            out: PathBuf::from("o"),
            release: true,
        })
    }

    #[test]
    // TRLC-LINKS: REQ-FW-382
    fn every_scenario_has_a_name_of_its_own() {
        let all = all();
        let names: std::collections::BTreeSet<_> = all.iter().map(|(n, _)| n).collect();
        assert_eq!((names.len(), all.len()), (55, 55));
        assert!(all.iter().all(|(_, t)| t.contains("#! expect order \"")));
    }

    /// An update that leaves no startable copy is red in every scenario but the one that is about it, which
    /// is red without.
    #[test]
    // TRLC-LINKS: REQ-FW-382, REQ-FW-385
    fn a_refused_copy_is_never_taken_for_a_start() {
        let start = "event: 1.000000000 s start 2: copy 0 crc32=0x00000001\n";
        let none = format!("{start}event: 2.000000000 s {NO_COPY}\n");
        for (name, text) in all() {
            let holds = |said| crate::sim::holds_when_simulator_said(&name, &text, said);
            let is_about_it = name == "start-no-copy";
            assert_eq!(holds(start), !is_about_it, "{name}");
            assert_eq!(holds(&none), is_about_it, "{name}");
        }
    }
}
