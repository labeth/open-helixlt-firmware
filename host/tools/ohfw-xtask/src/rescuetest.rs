// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Scenarios of the rescue image in the simulator (docs/rescue-image.md §8, the quick tests):
//! `rescue-test [NAME...]` runs `tests/rescue/NAME.txt`. The card holds the owner's update package
//! (`OHFW_VENDOR_HXF`) with our image as record 0; it is made in the output folder and stays there.
//!
//! A scenario is an input script of the simulator (`TIME rescue ...` lines: [`crate::update`], with
//! `.img` files of the output folder: `rescue.img`, and `rescue-untagged.img`, the same without our tag)
//! with directives:
//!
//! ```text
//! #! time 3s                    simulated time
//! #! args --reset-loses ...     more arguments of helixlt-sim; `--host rescue.img` starts our image
//!                               although record 0 cannot be read
//! #! loader wdtof=set           more of the loader's choices (`--loader`)
//! #! card 1 zero|flip           the header of record 1 is zeros, or a byte of its data is wrong
//! #! client hello               a command of ohfw-diag over USB/IP, or of the update tool
//!                               (`hxupdate ...`, the program of OHFW_HXUPDATE); several run one after the
//!                               other, and the run ends with the last. `.hxf` files are those of the
//!                               output folder: `rescue.hxf`, `rescue-hosts.hxf` (record 1 too)
//! #! writes 0 1                 the records that may be written (default: none)
//! #! injected 1                 how many faults the simulator's script injects; all must happen
//! #! expect start service ...   marks, reached in this order; `!NAME`: never reached
//! #! expect-text FILE "text"    a file of this scenario (`client`, `log` or one of the script)
//! ```
//!
//! Marks: `startN` the Nth start of our image (`start` the first), `serviceN` its service, `loaded`
//! the vendor image is checked and started, `vendorN` its first instruction, the Nth time, `fault` a fault
//! of ours, `usb` configured. Every run also fails on a write to the card outside the named records, and,
//! from each start of our image to the first instruction of the vendor image, on a write to a pin or a
//! driven pin that `fw/rescue-m4/pins.txt` does not name and on a use of the flash interface, the OTP, the
//! EEPROM or the panel's bootloader that is not in the design, or on a use of the chip that the simulator
//! reports as forbidden by its manual or not modelled (exceptions: `MEANT`). Nor may the simulated loader refuse a copy: a run without a start goes on in silence.
//! The exit status of the simulator says nothing of these.
use crate::package::vendor_package;
use crate::{read, run, sim, update, write, Ctx};
use helixlt_bsp::emmc_map;
use hxpkg::archive::Archive;
use hxpkg::package::Package;
use object::{Object, ObjectSymbol};
use ohfw_rescue::tag::UPDATE_SERVICE;
use std::fs::{File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

const SECTOR: u64 = 512;
/// The simulator's USB/IP server for a client.
const PORT: &str = "127.0.0.1:3741";
/// Wall time that a client gets.
const CLIENT_LIMIT: Duration = Duration::from_secs(7200);
/// What the loader leaves: it has set up the SDRAM (spec 02 §4.2), which its model does not do. CONTROL
/// is on; DYNAMICCONFIG0 names a 16-bit device of 256 Mbit, with its buffers on.
const LOADER: &str = "reg=0x40005000:1,reg=0x40005100:0x80680";
/// The flash interface's registers of the snapshot that every start takes; nothing else may use it.
const SPIFI_READS: [&str; 4] = ["0x40003000", "0x40003010", "0x40003018", "0x4000301c"];
/// The start of the service, in Rust's mangled names: length and name of each part, then the hash.
pub const SERVICE: &str = "14ohfw_rescue_m45serve17h";
/// Services and vendor starts that have a mark.
const COUNTED: u32 = 4;

#[derive(Default)]
struct Scenario {
    time: String,
    args: Vec<String>,
    loader: String,
    card: Vec<(u32, String)>,
    client: Vec<Vec<String>>,
    writes: Vec<u32>,
    injected: u32,
    reached: Vec<String>,
    never: Vec<String>,
    texts: Vec<(String, String)>,
    script: String,
}

// TRLC-LINKS: REQ-FW-024
fn directive(s: &mut Scenario, l: &str) -> Option<()> {
    let (name, rest) = l.split_once(' ')?;
    let words = || rest.split_whitespace().map(String::from);
    match name {
        "time" => s.time = rest.trim().into(),
        "args" => s.args.extend(words()),
        "loader" => s.loader = format!(",{}", rest.trim()),
        "client" => s.client.push(words().collect()),
        "writes" => s.writes = words().map(|w| w.parse().ok()).collect::<Option<_>>()?,
        "injected" => s.injected = rest.trim().parse().ok()?,
        "card" => {
            let (n, how) = rest.trim().split_once(' ')?;
            if !["zero", "flip"].contains(&how) {
                return None;
            }
            s.card.push((n.parse().ok()?, how.into()));
        }
        "expect" => {
            for w in words() {
                match w.strip_prefix('!') {
                    Some(n) => s.never.push(n.into()),
                    None => s.reached.push(w),
                }
            }
        }
        "expect-text" => {
            let (file, text) = rest.trim().split_once(' ')?;
            let text = text.strip_prefix('"')?.strip_suffix('"')?;
            s.texts.push((file.into(), text.into()));
        }
        _ => return None,
    }
    Some(())
}

/// `out` is the start of the names of the scenario's files, `dir` the output folder.
// TRLC-LINKS: REQ-FW-024
fn parse(src: &str, (out, dir): (&str, &Path)) -> Result<Scenario, String> {
    let mut s = Scenario::default();
    for (n, l) in (1..).zip(src.lines()) {
        if let Some(d) = l.strip_prefix("#! ") {
            directive(&mut s, d).ok_or(format!("line {n}: {d}"))?;
            continue;
        }
        let f: Vec<&str> = l.split_whitespace().collect();
        match f.as_slice() {
            [at, "rescue", rest @ ..] => {
                let rest: Vec<String> = rest.iter().map(|a| in_folder(dir, a)).collect();
                let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
                s.script += &update::lines(&rest, PathBuf::from(out)).replace("@T", at);
            }
            [at, "usb", "enumerate", file] => {
                s.script += &format!("{at} usb enumerate {out}-{file}\n");
            }
            _ => {
                s.script += l;
                s.script.push('\n');
            }
        }
    }
    if s.time.is_empty() || s.reached.is_empty() {
        return Err("a scenario needs a time and an expected mark".into());
    }
    Ok(s)
}

/// The address of the one function whose name contains `part`.
// TRLC-LINKS: REQ-FW-024
pub fn address(elf: &[u8], part: &str) -> Result<u64, String> {
    let file = object::File::parse(elf).map_err(|e| format!("ELF: {e}"))?;
    let named = |s: &object::Symbol| s.name().is_ok_and(|n| n.contains(part));
    let mut all: Vec<u64> = file.symbols().filter(named).map(|s| s.address()).collect();
    all.dedup();
    match all.as_slice() {
        [one] => Ok(one & !1),
        _ => Err(format!("{part}: {} functions in rescue-m4.elf", all.len())),
    }
}

/// The rules by which the simulator reports the marks, all but `usb`.
// TRLC-LINKS: REQ-FW-024
fn rules(elf: &[u8], vendor: &[u8]) -> Result<String, String> {
    let entry = vendor.get(0x14..0x18).ok_or("vendor image too short")?;
    let entry = u32::from_le_bytes(entry.try_into().map_err(|_| "entry")?) & !1;
    // Rust's mangled names: length and name of each part, then the hash
    let service = address(elf, SERVICE)?;
    let loaded = address(elf, "14ohfw_rescue_m46vendor3run17h")? as u32;
    let fault = address(elf, "14ohfw_rescue_m46failed17h")?;
    let mut r = String::new();
    r += &format!("milestone service pc {service:#x}\n");
    for n in 1..COUNTED {
        r += &format!("milestone service{} pc {service:#x} count>{n}\n", n + 1);
        r += &format!("milestone vendor{} pc {entry:#x} count>{n}\n", n + 1);
    }
    for (name, at) in [
        ("loaded", loaded),
        ("vendor", entry),
        ("fault", fault as u32),
    ] {
        r += &format!("milestone {name} pc {at:#x}\n");
    }
    Ok(r + "budget 100000s\n")
}

/// The marks of a run, in order. `startN` comes from the simulator's account of the starts. The others
/// are addresses of our code, where the vendor image has its own: they count until it runs, and again
/// after the next start.
// TRLC-LINKS: REQ-FW-024
fn marks(log: &str) -> Vec<String> {
    let mut all: Vec<(f64, String)> = Vec::new();
    for l in log.lines() {
        let l = l.strip_prefix("event: ").unwrap_or(l);
        let Some((at, what)) = l.split_once(" s ") else {
            continue;
        };
        let Ok(at) = at.parse() else { continue };
        let mark = match what.strip_prefix("milestone ") {
            Some(name) => name.split_whitespace().next().map(String::from),
            None => what
                .strip_prefix("start ")
                .and_then(|w| w.split_once(": "))
                // a given image is ours, started although the loader cannot read it on the card
                .filter(|(_, w)| w.starts_with("copy 0 ") || w.starts_with("given image "))
                .map(|(n, _)| match n {
                    "1" => "start".into(),
                    n => format!("start{n}"),
                }),
        };
        all.extend(mark.map(|m| (at, m)));
    }
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut is_ours = true;
    all.retain(|(_, m)| {
        let was_ours = is_ours;
        is_ours = m.starts_with("start") || is_ours && !m.starts_with("vendor");
        was_ours || is_ours || m == "usb"
    });
    all.into_iter().map(|(_, m)| m).collect()
}

/// The times in seconds at which the vendor image runs: from its first instruction to the next start.
/// Everything else is ours, so that nothing is left out by mistake.
// TRLC-LINKS: REQ-FW-024
fn vendor_times(log: &str) -> Vec<Range<f64>> {
    let time = |l: &str, what: &str| -> Option<f64> {
        let (before, _) = l.split_once(what)?;
        before.split_whitespace().last()?.parse().ok()
    };
    let starts: Vec<f64> = log.lines().filter_map(|l| time(l, " s start ")).collect();
    let vendor = log.lines().filter_map(|l| time(l, " s milestone vendor"));
    vendor
        .map(|v| {
            let next = starts.iter().filter(|s| **s > v);
            v..next.fold(f64::INFINITY, |a, b| a.min(*b))
        })
        .collect()
}

// TRLC-LINKS: REQ-FW-024
fn is_vendors(times: &[Range<f64>], at: f64) -> bool {
    times.iter().any(|t| t.contains(&at))
}

/// Pin writes of ours that the list does not explain, or a report that is not there.
// TRLC-LINKS: REQ-FW-024, REQ-FW-040
fn pin_writes(log: &str, vendor: &[Range<f64>]) -> Vec<String> {
    let mut bad: Vec<String> = log
        .lines()
        .filter(|l| {
            l.strip_prefix("event: ")
                .and_then(|l| l.split_once(" s pin write: "))
                .is_some_and(|(at, _)| at.parse().map_or(true, |t| !is_vendors(vendor, t)))
        })
        .map(String::from)
        .collect();
    let count = log.lines().find(|l| l.starts_with("pin writes: "));
    match count {
        None => bad.push("the pin writes were not counted".into()),
        Some("pin writes: unknown=0 spifi=0 gpio0-11=0") => {}
        // the counts hold those of the vendor image too
        Some(_) if !vendor.is_empty() => {}
        Some(l) => bad.push(l.into()),
    }
    bad
}

/// Driven pins of ours that the list does not name. The simulator gives the first time of each.
// TRLC-LINKS: REQ-FW-024, REQ-FW-040
fn driven_pins(log: &str, vendor: &[Range<f64>]) -> Vec<String> {
    if !log.contains("driven pins: host:") {
        return vec!["the pins were not compared".into()];
    }
    let first = |l: &str| -> Option<f64> {
        let (_, at) = l.split_once("first at ")?;
        at.split_once(" s")?.0.parse().ok()
    };
    log.lines()
        .filter(|l| l.starts_with("driven pins: error: host"))
        .filter(|l| !first(l).is_some_and(|at| is_vendors(vendor, at)))
        .map(String::from)
        .collect()
}

/// Accesses of ours to memories that keep their content without power, or that
/// can program the panel controller, beyond the reads of the snapshot.
// TRLC-LINKS: REQ-FW-024, REQ-FW-044
fn stray_accesses(log: &str, vendor: &[Range<f64>]) -> Vec<String> {
    let allowed = |l: &str| {
        let f: Vec<&str> = l.split_whitespace().collect();
        let Some(at) = f.first().and_then(|t| t.parse::<f64>().ok()) else {
            return false;
        };
        if is_vendors(vendor, at / 1e12) {
            return true;
        }
        match f.get(1) {
            Some(&"spifi") => {
                let addr = f.iter().find_map(|w| w.strip_prefix("addr="));
                f.last() == Some(&"read") && addr.is_some_and(|a| SPIFI_READS.contains(&a))
            }
            Some(k) => {
                let kinds = ["otp", "eeprom", "spifi-window", "panel-uart", "panel-isp"];
                !kinds.iter().any(|n| k.starts_with(n))
            }
            None => false,
        }
    };
    log.lines()
        .filter(|l| !allowed(l))
        .map(String::from)
        .collect()
}

/// A core that the simulator has stopped for good: a reset or a lockup in a run without
/// `--chip-restarts`, which leaves no other mark.
// TRLC-LINKS: REQ-FW-024
fn stopped_cores(log: &str) -> Vec<String> {
    let is_stop = |l: &&str| l.starts_with("host ") && l.contains(" stopped: ");
    log.lines().filter(is_stop).map(String::from).collect()
}

/// Reports of misuse that are meant.
const MEANT: [&str; 1] = [
    // the reset on purpose of every exit
    "WWDT: feed sequence interrupted: watchdog event",
];

/// What the simulator says about a use of the chip by us that its manual forbids, or that is not
/// modelled; or that the simulator does not say such things.
// TRLC-LINKS: REQ-FW-024, REQ-FW-040
fn misuse(log: &str, vendor: &[Range<f64>]) -> Vec<String> {
    let ours = |l: &&str| {
        let Some((at, what)) = l
            .strip_prefix("event: ")
            .and_then(|l| l.split_once(" s misuse: ").or(l.split_once(" s unimpl: ")))
        else {
            return false;
        };
        !MEANT.contains(&what) && at.parse().map_or(true, |t| !is_vendors(vendor, t))
    };
    let mut bad: Vec<String> = log.lines().filter(ours).map(String::from).collect();
    if !log.lines().any(|l| l.starts_with("misuse reports: ")) {
        bad.push("the simulator does not report misuse".into());
    }
    bad
}

/// The simulator's account of the injected faults: `asked` of them, and each has happened.
// TRLC-LINKS: REQ-FW-024
fn injections(log: &str, asked: u32) -> Option<String> {
    let line = log.lines().find(|l| l.starts_with("injections: "));
    let want = format!("injections: asked={asked} fired={asked} partly=0 not-fired=0");
    match line {
        None if asked == 0 => None,
        None => Some("no account of the injected faults".into()),
        Some(l) if l == want => None,
        Some(l) => Some(format!("{l}, expected {asked}")),
    }
}

/// What the simulated loader says of a copy that it refuses.
// TRLC-LINKS: REQ-FW-024
fn refusals(log: &str) -> Vec<String> {
    let of_loader = |l: &&str| l.starts_with("event: ") && l.contains(" s loader: ");
    log.lines().filter(of_loader).map(String::from).collect()
}

// TRLC-LINKS: REQ-FW-024
fn in_order(seen: &[String], want: &[String]) -> bool {
    let mut seen = seen.iter();
    want.iter().all(|w| seen.any(|s| s == w))
}

/// Sectors written outside the partitions of `allowed`, and entries that are no user data.
// TRLC-LINKS: REQ-FW-024, REQ-FW-044
fn stray_writes(log: &[u8], allowed: &[u32]) -> Option<Vec<u64>> {
    const HEADER: usize = 88;
    const ENTRY: usize = 24 + SECTOR as usize;
    let ranges: Vec<_> = allowed
        .iter()
        .map(|&r| {
            let p = emmc_map::partition(u8::try_from(r).ok()?)?;
            Some(u64::from(p.header)..u64::from(emmc_map::writable_end(p)))
        })
        .collect::<Option<_>>()?;
    let (entries, rest) = log.get(HEADER..)?.as_chunks::<ENTRY>();
    let lba = |e: &[u8; ENTRY]| Some(u64::from_le_bytes(e.get(16..24)?.try_into().ok()?));
    let all: Option<Vec<u64>> = entries.iter().map(lba).collect();
    let mut stray = all?;
    stray.retain(|l| !ranges.iter().any(|r| r.contains(l)));
    rest.is_empty().then_some(stray)
}

/// Put `bytes` at byte `at` of the card.
// TRLC-LINKS: REQ-FW-024
fn poke(card: &Path, at: u64, bytes: &[u8]) -> Result<(), String> {
    let e = |e: std::io::Error| format!("{}: {e}", card.display());
    let mut f: File = OpenOptions::new().write(true).open(card).map_err(e)?;
    f.seek(SeekFrom::Start(at)).map_err(e)?;
    f.write_all(bytes).map_err(e)
}

// TRLC-LINKS: REQ-FW-024
fn partition(record: u32) -> Result<u64, String> {
    let p = hxpkg::partition::for_record(record).ok_or(format!("no record {record}"))?;
    Ok(p.header_lba * SECTOR)
}

/// What every scenario starts from.
struct Setup {
    sim: PathBuf,
    card: PathBuf,
    rules: String,
}

/// The card: the vendor's package, with our image as record 0.
// TRLC-LINKS: REQ-FW-024
fn setup(ctx: &Ctx) -> Result<Setup, String> {
    crate::rescue::package(ctx)?;
    let sim = sim::simulator(ctx)?;
    let path = vendor_package().ok_or("set OHFW_VENDOR_HXF to your own update package")?;
    let vendor = Package::parse(&read(&path)?).map_err(|e| format!("{}: {e}", path.display()))?;
    let ours = Package::parse(&read(&ctx.out.join("rescue.hxf"))?).map_err(|e| e.to_string())?;
    let (Some(r0), Some(r1)) = (ours.archive.record(0), vendor.archive.record(1)) else {
        return Err("a package without records 0 and 1".into());
    };
    let hosts = Package::new(Archive::new(vec![r0.clone(), r1.clone()]));
    let hosts = hosts.to_bytes(None).map_err(|e| e.to_string())?;
    write(&ctx.out.join("rescue-hosts.hxf"), &hosts)?;
    let rules = rules(&read(&ctx.out.join("rescue-m4.elf"))?, &r1.image)?;
    write(
        &ctx.out.join("rescue-untagged.img"),
        &untagged(&r0.image).ok_or("our image has no tag")?,
    )?;
    let card = ctx.out.join("rescue-card.img");
    if !card.exists() {
        let mut make = Command::new(&sim);
        run(make.arg("mkemmc").arg(&path).arg("-o").arg(&card))?;
    }
    poke(&card, partition(0)?, &r0.partition_bytes())?;
    Ok(Setup { sim, card, rules })
}

/// Our image without its tag: it runs, but the card does not hold an image of ours any more.
// TRLC-LINKS: REQ-FW-024
fn untagged(ours: &[u8]) -> Option<Vec<u8>> {
    let mut img = ours.to_vec();
    let at = img
        .windows(UPDATE_SERVICE.len())
        .position(|w| w == UPDATE_SERVICE)?;
    *img.get_mut(at)? ^= 1;
    hxpkg::images::fix_host(&mut img);
    Some(img)
}

/// The card of a scenario, a copy when it differs.
// TRLC-LINKS: REQ-FW-024
fn card(ctx: &Ctx, (set, s): (&Setup, &Scenario)) -> Result<PathBuf, String> {
    if s.card.is_empty() {
        return Ok(set.card.clone());
    }
    let own = ctx.out.join("rescue-card-changed.img");
    run(Command::new("cp")
        .args(["--reflink=auto", "--sparse=always"])
        .arg(&set.card)
        .arg(&own))?;
    for (record, how) in &s.card {
        let at = partition(*record)?;
        if how == "zero" {
            poke(&own, at, &[0; SECTOR as usize])?;
        } else {
            // in the image's own header, which the loader and our check read
            poke(&own, at + SECTOR + 0x20, &[0x5A; 4])?;
        }
    }
    Ok(own)
}

/// An argument, with the output folder before the name of a file that is made there.
// TRLC-LINKS: REQ-FW-024
fn in_folder(dir: &Path, arg: &str) -> String {
    if arg.ends_with(".img") || arg.ends_with(".hxf") {
        dir.join(arg).display().to_string()
    } else {
        arg.into()
    }
}

/// The command of one step of the client. `out` is the start of the names of the scenario's files.
// TRLC-LINKS: REQ-FW-024
fn client(step: &[String], (out, dir): (&str, &Path)) -> Result<Command, String> {
    let (tool, args) = match step.split_first() {
        Some((first, rest)) if first == "hxupdate" => {
            let tool = std::env::var("OHFW_HXUPDATE")
                .map_err(|_| "set OHFW_HXUPDATE to the update tool of the SDK")?;
            (PathBuf::from(tool), rest)
        }
        _ => {
            let own = std::env::current_exe().map_err(|e| e.to_string())?;
            (own.with_file_name("ohfw-diag"), step)
        }
    };
    let mut c = Command::new(tool);
    c.args(args.iter().map(|a| in_folder(dir, a)))
        .args(["--usbip", PORT]);
    // the tool keeps its record of runs there
    c.env("XDG_STATE_HOME", format!("{out}-state"));
    Ok(c)
}

/// Runs the client's steps beside the simulator and stops both; what they said.
// TRLC-LINKS: REQ-FW-024
fn with_client(
    cmd: &mut Command,
    (s, files): (&Scenario, (&str, &Path)),
) -> Result<Vec<u8>, String> {
    let steps: Result<Vec<_>, _> = s.client.iter().map(|c| client(c, files)).collect();
    let mut board = cmd
        .args(["--usbip", PORT])
        .spawn()
        .map_err(|e| e.to_string())?;
    let until = Instant::now() + CLIENT_LIMIT;
    let mut said = Vec::new();
    for mut step in steps? {
        let before = said.len();
        // the simulator needs a while until its server is there
        while Instant::now() < until && matches!(board.try_wait(), Ok(None)) && !is_lost(s, files.0)
        {
            let o = step.output().map_err(|e| format!("{step:?}: {e}"))?;
            said.truncate(before);
            said.extend([o.stdout, o.stderr].concat());
            // an answer that the scenario waits for may be a refusal
            let text = String::from_utf8_lossy(&said);
            let mut wanted = s.texts.iter().filter(|t| t.0 == "client").peekable();
            let is_answer = wanted.peek().is_some() && wanted.all(|t| text.contains(&t.1));
            // a step after the first may find the unit still taken by the one before; if it was
            // reached, its failure counts
            let unreached = ["import refused", "Connection refused"];
            let now = text.get(before..).unwrap_or_default();
            let was_reached = !unreached.iter().any(|u| now.contains(u));
            if o.status.success() || is_answer || before > 0 && was_reached {
                break;
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    }
    end(board)?;
    Ok(said)
}

/// The marks of the log that may never be reached.
// TRLC-LINKS: REQ-FW-024
fn forbidden<'a>(s: &'a Scenario, log: &str) -> impl Iterator<Item = &'a String> {
    let seen = marks(log);
    s.never.iter().filter(move |n| seen.contains(n))
}

/// A run that has reached a forbidden mark has failed, whatever it would still do.
// TRLC-LINKS: REQ-FW-024
fn is_lost(s: &Scenario, out: &str) -> bool {
    let log = std::fs::read(format!("{out}-log")).unwrap_or_default();
    let log = String::from_utf8_lossy(&log);
    forbidden(s, &log).next().is_some()
}

/// Ends the simulator, with its reports; it may have come to the end of its time.
// TRLC-LINKS: REQ-FW-024
fn end(mut board: Child) -> Result<(), String> {
    if matches!(board.try_wait(), Ok(None)) {
        run(Command::new("kill").arg(board.id().to_string()))?;
    }
    board.wait().map(|_| ()).map_err(|e| e.to_string())
}

// TRLC-LINKS: REQ-FW-024
fn errors(s: &Scenario, out: &str) -> Result<Vec<String>, String> {
    let text = |name: &str| -> String {
        std::fs::read(format!("{out}-{name}"))
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default()
    };
    let log = text("log");
    let seen = marks(&log);
    let mut bad = Vec::new();
    if !in_order(&seen, &s.reached) {
        bad.push(format!("expected {:?}, seen {seen:?}", s.reached));
    }
    bad.extend(forbidden(s, &log).map(|n| format!("reached {n}")));
    for (file, t) in &s.texts {
        if !text(file).contains(t.as_str()) {
            bad.push(format!("{file} does not contain {t:?}"));
        }
    }
    let writes = read(Path::new(&format!("{out}-writes")))?;
    let stray = stray_writes(&writes, &s.writes).ok_or("the write log cannot be read")?;
    if let Some(first) = stray.first() {
        bad.push(format!("{} stray writes, first {first:#x}", stray.len()));
    }
    let vendor = vendor_times(&log);
    let first = |mut v: Vec<String>| {
        v.truncate(5);
        v
    };
    bad.extend(first(pin_writes(&log, &vendor)));
    let access = read(Path::new(&format!("{out}-access")))?;
    let access = String::from_utf8_lossy(&access);
    bad.extend(first(stray_accesses(&access, &vendor)));
    bad.extend(injections(&log, s.injected));
    bad.extend(first(refusals(&log)));
    bad.extend(first(driven_pins(&log, &vendor)));
    bad.extend(first(misuse(&log, &vendor)));
    bad.extend(stopped_cores(&log));
    Ok(bad)
}

// TRLC-LINKS: REQ-FW-024
fn scenario(ctx: &Ctx, set: &Setup, name: &str) -> Result<Vec<String>, String> {
    let src = ctx.root.join(format!("tests/rescue/{name}.txt"));
    let out = ctx.out.join(format!("rescue-{name}")).display().to_string();
    let src = String::from_utf8(read(&src)?).map_err(|e| e.to_string())?;
    let s = parse(&src, (&out, &ctx.out))?;
    let script = format!("{out}-script");
    write(Path::new(&script), s.script.as_bytes())?;
    let mut rules = set.rules.clone();
    // the simulator refuses this rule in a run without a computer
    if !s.client.is_empty() || s.script.contains(" usb ") {
        rules += "milestone usb usb-configured\n";
    }
    let marks = format!("{out}-marks");
    write(Path::new(&marks), rules.as_bytes())?;
    let log = File::create(format!("{out}-log")).map_err(|e| e.to_string())?;
    let mut cmd = Command::new(&set.sim);
    cmd.args(["run", "--no-dsp", "--time", &s.time, "--inputs", &script])
        .arg("--emmc")
        .arg(card(ctx, (set, &s))?)
        .arg("--verdict")
        .arg(&marks)
        .arg("--driven-pins")
        .arg(ctx.root.join("fw/rescue-m4/pins.txt"))
        .arg("--pin-writes")
        .args(["--access-log", &format!("{out}-access")])
        .args(["--emmc-write-log", &format!("{out}-writes")])
        .args(["--loader", &format!("{LOADER}{}", s.loader)])
        .args(s.args.iter().map(|a| in_folder(&ctx.out, a)))
        .stdout(log.try_clone().map_err(|e| e.to_string())?)
        .stderr(log);
    if s.client.is_empty() {
        let mut board = cmd.spawn().map_err(|e| e.to_string())?;
        while matches!(board.try_wait(), Ok(None)) && !is_lost(&s, &out) {
            std::thread::sleep(Duration::from_secs(1));
        }
        end(board)?;
    } else {
        let said = with_client(&mut cmd, (&s, (&out, &ctx.out)))?;
        write(Path::new(&format!("{out}-client")), &said)?;
    }
    errors(&s, &out)
}

// TRLC-LINKS: REQ-FW-024
fn all(dir: &Path) -> Result<Vec<String>, String> {
    let files = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let stem = |p: PathBuf| Some(p.file_stem()?.to_str()?.to_string());
    let mut v: Vec<String> = files.filter_map(|f| stem(f.ok()?.path())).collect();
    v.sort();
    Ok(v)
}

// TRLC-LINKS: REQ-FW-024
pub fn test(ctx: &Ctx, names: &[String]) -> Result<(), String> {
    let set = setup(ctx)?;
    let names = if names.is_empty() {
        all(&ctx.root.join("tests/rescue"))?
    } else {
        names.to_vec()
    };
    let mut failed = 0;
    for n in &names {
        let bad = scenario(ctx, &set, n).unwrap_or_else(|e| vec![e]);
        eprintln!("{} {n}", if bad.is_empty() { "pass" } else { "FAIL" });
        bad.iter().for_each(|b| eprintln!("    {b}"));
        failed += usize::from(!bad.is_empty());
    }
    eprintln!("{} scenarios, {failed} failed", names.len());
    if failed == 0 && !names.is_empty() {
        Ok(())
    } else {
        Err("rescue-test".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn marks_are_compared_in_their_order() {
        let log = "x\n1.2 s milestone usb\nevent: 0.01 s start 1: copy 0 crc32=0x1\n\
            event: 1.3 s start 2: copy 0 crc32=0x1\n";
        let seen = marks(log);
        assert_eq!(seen, ["start", "usb", "start2"]);
        let want = |w: &[&str]| w.iter().map(ToString::to_string).collect::<Vec<_>>();
        assert!(in_order(&seen, &want(&["start", "start2"])));
        assert!(!in_order(&seen, &want(&["start2", "usb"])));
        assert!(!in_order(&seen, &want(&["service"])));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn marks_of_our_code_end_where_the_vendor_image_runs() {
        let log = "1 s milestone vendor\n1.1 s milestone fault\n";
        assert_eq!(marks(log), ["vendor"]);
        let again = format!("{log}2 s milestone service\nevent: 1.9 s start 2: copy 0 crc32=0x1\n");
        assert_eq!(marks(&again), ["vendor", "start2", "service"]);
        let other = format!("{log}event: 1.9 s start 2: copy 1 crc32=0x1\n");
        assert_eq!(marks(&other), ["vendor"]);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024, REQ-FW-044
    fn a_write_outside_the_named_records_is_found() {
        let entry = |lba: u64| {
            let mut e = vec![0; 16];
            e.extend(lba.to_le_bytes());
            e.resize(536, 0);
            e
        };
        let p = emmc_map::partition(0).unwrap();
        let beyond = u64::from(emmc_map::writable_end(p));
        let log = [
            vec![0; 88],
            entry(u64::from(p.header)),
            entry(beyond),
            entry(1 << 63),
        ]
        .concat();
        assert_eq!(stray_writes(&log, &[0]), Some(vec![beyond, 1 << 63]));
        assert_eq!(stray_writes(&log, &[]).unwrap().len(), 3);
        assert_eq!(stray_writes(&log[..100], &[0]), None);
        // record 12's capacity reaches into record 11
        let next = u64::from(emmc_map::partition(11).unwrap().header);
        let log = [vec![0; 88], entry(next)].concat();
        assert_eq!(stray_writes(&log, &[12]), Some(vec![next]));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024, REQ-FW-040
    fn a_pin_write_counts_until_the_vendor_image_runs() {
        let write = "event: 0.5 s pin write: kind=unknown pin=P8_0 m4";
        let none = "pin writes: unknown=0 spifi=0 gpio0-11=0";
        let one = "pin writes: unknown=1 spifi=0 gpio0-11=0";
        assert!(pin_writes(none, &[]).is_empty());
        assert_eq!(pin_writes(&format!("{write}\n{one}"), &[]).len(), 2);
        assert_eq!(pin_writes("", &[]).len(), 1);
        let bad = |log: &str| {
            let log = format!("{log}\n{write}\n{one}");
            pin_writes(&log, &vendor_times(&log)).len()
        };
        assert_eq!(bad("0.4 s milestone vendor"), 0);
        assert_eq!(bad("0.6 s milestone vendor"), 1);
        let again = "0.3 s milestone vendor\nevent: 0.4 s start 2: copy 0 crc32=0x1";
        assert_eq!(bad(again), 1, "our second start");
        assert_eq!(bad(&format!("{again}\n0.45 s milestone vendor2")), 0);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024, REQ-FW-040
    fn a_driven_pin_counts_until_the_vendor_image_runs() {
        let pin = "driven pins: error: host P0_1 (GPIO0[1], first at 6.309787 s): driven";
        let log = format!("driven pins: host: 1\n{pin}\n");
        assert_eq!(driven_pins(&log, &[]), [pin]);
        assert_eq!(driven_pins(&log, &[7.0..f64::INFINITY]), [pin]);
        assert!(driven_pins(&log, &[6.0..f64::INFINITY]).is_empty());
        assert_eq!(driven_pins(pin, &[]).len(), 1);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024, REQ-FW-044
    fn only_the_reads_of_the_snapshot_may_use_the_flash_interface() {
        let line = |s: &str| stray_accesses(s, &[1.0..f64::INFINITY]).len();
        assert_eq!(line("5 spifi m4 pc=0x1 addr=0x40003018 bytes=4 read"), 0);
        assert_eq!(line("5 spifi m4 pc=0x1 addr=0x40003018 write=0x1"), 1);
        assert_eq!(line("5 spifi m4 pc=0x1 addr=0x40003004 bytes=4 read"), 1);
        assert_eq!(line("5 otp m4 pc=0x1 addr=0x40045010 bytes=4 read"), 1);
        assert_eq!(line("5 panel-isp-entry"), 1);
        assert_eq!(line("5 panel-reset m4 pc=0x1 level=0"), 0);
        assert_eq!(line("2000000000000 spifi m4 write=0x1"), 0);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn a_copy_that_the_loader_refuses_is_an_error() {
        let start = "event: 0.1 s start 1: copy 0 crc32=0x1\n";
        assert!(refusals(start).is_empty());
        let none = format!("{start}event: 2.0 s loader: no acceptable copy");
        assert_eq!(refusals(&none).len(), 1);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn a_forbidden_mark_is_seen_in_the_log() {
        let s = parse(
            "#! time 1s\n#! expect start !start2 !fault\n",
            ("out", Path::new("dir")),
        )
        .unwrap();
        let log = "event: 0.01 s start 1: copy 0 crc32=0x1\n";
        assert_eq!(forbidden(&s, log).count(), 0);
        let log = format!("{log}event: 1.3 s start 2: copy 0 crc32=0x1\n");
        assert_eq!(forbidden(&s, &log).collect::<Vec<_>>(), ["start2"]);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn a_stopped_core_is_seen() {
        let log =
            "0.001019 s milestone service\nhost m4 stopped: ResetRequested at pc 0x1000531c\n";
        assert_eq!(stopped_cores(log).len(), 1);
        let good = "event: 0.000910000 s start 1: copy 0\nstopped at 6.000000 s simulated\n";
        assert!(stopped_cores(good).is_empty());
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn misuse_counts_until_the_vendor_image_runs() {
        let vendor = [2.0..f64::INFINITY];
        let log = |at: f64, what: &str| format!("event: {at} s {what}\nmisuse reports: 1\n");
        let bad = |l: String| misuse(&l, &vendor).len();
        assert_eq!(bad(log(1.0, "misuse: USB0: ENDPTCTRL1 0x0")), 1);
        assert_eq!(bad(log(1.0, "unimpl: ADC0: x")), 1);
        assert_eq!(bad(log(2.5, "misuse: USB0: ENDPTCTRL1 0x0")), 0);
        assert_eq!(bad(log(1.0, &format!("misuse: {}", MEANT[0]))), 0);
        assert_eq!(bad(log(1.0, "start 1: copy 0")), 0);
        assert_eq!(bad(String::new()), 1, "no reports at all");
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn every_injected_fault_must_happen() {
        let line = |a, f, n| format!("x\ninjections: asked={a} fired={f} partly=0 not-fired={n}");
        assert_eq!(injections(&line(2, 2, 0), 2), None);
        assert!(injections(&line(2, 1, 1), 2).is_some());
        assert!(injections(&line(1, 1, 0), 2).is_some());
        assert!(injections("x", 1).is_some());
        assert_eq!(injections("x", 0), None);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn a_scenario_needs_a_time_and_a_mark() {
        let src = "#! time 1s\n#! writes 0\n#! expect start !vendor\n1s usb enumerate dev\n";
        let o = ("o", Path::new("d"));
        let s = parse(src, o).unwrap();
        assert_eq!(
            (s.reached.len(), s.never.len(), s.writes.as_slice()),
            (1, 1, &[0][..])
        );
        assert_eq!(s.script, "1s usb enumerate o-dev\n");
        assert!(parse("#! time 1s\n", o).is_err());
        assert!(parse("#! time 1s\n#! expct start\n", o).is_err());
    }
}
