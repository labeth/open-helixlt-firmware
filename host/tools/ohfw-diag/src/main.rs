// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Reads the diagnostics of the rescue image (docs/rescue-diagnostics.md).
//!
//! ```text
//! ohfw-diag [--usbip ADDR [--busid ID]] COMMAND
//!
//! hello | headers | card | copies | pins      one request, printed
//! entry [FILE]                                state at the entry, printed; raw copy to FILE
//! crc RECORD                                  CRC-32 of a partition's data against its header
//! loader LENGTH FILE                          start of the resident loader's flash
//! unlock                                      allow the next update session to write record 0 when
//!                                             no host copy can be read
//! unlock PACKAGE                              the same, and then that session on the same
//!                                             connection; only in the simulator
//! ```
//!
//! This public version opens no real unit: without `--usbip` it stops ([`OPENS_A_UNIT`]). Everything but
//! `unlock` is read-only.
mod client;
mod device;

use client::{word, Client};
use hxpkg::package::Package;
use hxupdate::client::{Access, HostRecords, Log, Options, Session, SessionOpts};
use hxupdate::proto::Guesses;
use hxupdate::transport::Transport;
use hxupdate::usbip_transport::UsbIpTransport;
use ohfw_rescue::diag::{entry, BUILD_LEN, ENTRY_LEN, HASH_LEN, PIECE, SNAPSHOT, UNLOCK_WORD};
use std::time::Duration;

/// Whether this build may open a unit on real USB. The public version may not: `unlock` lets a write to the unit
/// begin, the tools are not proven on real units, and a failed update can make one unusable. Whoever changes the
/// source can build it back; then the risk is theirs.
const OPENS_A_UNIT: bool = false;
const SIMULATOR_ONLY: &str = "\
this public version does not open a real unit: give --usbip ADDR for the simulator. The switch is there \
because this tool is not proven on real units, and a failed update can make one unusable. Whoever changes the \
source can build it back (OPENS_A_UNIT in host/tools/ohfw-diag/src/main.rs); then the risk is theirs";

/// The longest answer: the host copies on a card that does not answer (docs/rescue-image.md §7).
const REAL_LIMIT: Duration = Duration::from_secs(40);
/// The simulator runs much slower than a unit.
const SIM_LIMIT: Duration = Duration::from_secs(3600);

const STATUS: [&str; 7] = [
    "ok",
    "unknown request",
    "bad argument",
    "refused while a partition is open or record 0 is not valid",
    "the card cannot be read",
    "the loader's flash cannot be read in its present state",
    "two reads of the loader's flash differ",
];

// TRLC-LINKS: REQ-FW-041
fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let r = option(&mut args, "--usbip").and_then(|sim| {
        let busid = option(&mut args, "--busid")?.unwrap_or_else(|| "1-1".into());
        match sim {
            Some(addr) => {
                let t = UsbIpTransport::connect(&addr, &busid).map_err(|e| e.to_string())?;
                let mut c = Client::new(t, SIM_LIMIT);
                match args.as_slice() {
                    [a, package] if a == "unlock" => {
                        unlock(&mut c)?;
                        write_package(&mut c.into_transport(), package)
                    }
                    _ => run(&mut c, &args),
                }
            }
            None if !OPENS_A_UNIT => Err(SIMULATOR_ONLY.into()),
            None => run(&mut Client::new(device::Device::open()?, REAL_LIMIT), &args),
        }
    });
    if let Err(e) = r {
        eprintln!("ohfw-diag: {e}");
        std::process::exit(1);
    }
}

/// Take `NAME VALUE` out of the arguments.
// TRLC-LINKS: REQ-FW-041
fn option(args: &mut Vec<String>, name: &str) -> Result<Option<String>, String> {
    let Some(i) = args.iter().position(|a| a == name) else {
        return Ok(None);
    };
    if i + 1 >= args.len() {
        return Err(format!("{name} needs a value"));
    }
    args.remove(i);
    Ok(Some(args.remove(i)))
}

// TRLC-LINKS: REQ-FW-041
fn run<T: Transport>(c: &mut Client<T>, args: &[String]) -> Result<(), String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let number = |s: &str| s.parse::<u32>().map_err(|e| format!("{s}: {e}"));
    match args.as_slice() {
        ["hello"] => hello(&get(c, 1, [0; 3])?),
        ["entry"] => show_entry(&read_entry(c)?),
        ["entry", file] => {
            let e = read_entry(c)?;
            save(file, &e)?;
            show_entry(&e);
        }
        ["headers"] => headers(&get(c, 3, [0; 3])?),
        ["crc", record] => crc(c, number(record)?)?,
        ["card"] => card(&get(c, 5, [0; 3])?),
        ["copies"] => copies(&get(c, 6, [0; 3])?),
        ["pins"] => pins(&get(c, 7, [0; 3])?),
        ["loader", len, file] => {
            let mut b = Vec::new();
            for at in (0..number(len)?).step_by(PIECE as usize) {
                b.extend(get(c, 8, [at, 0, 0])?);
            }
            save(file, &b)?;
        }
        ["unlock"] => unlock(c)?,
        _ => return Err("usage: see docs/rescue-diagnostics.md".into()),
    }
    Ok(())
}

// TRLC-LINKS: REQ-FW-041, REQ-FW-043
fn unlock<T: Transport>(c: &mut Client<T>) -> Result<(), String> {
    get(c, 9, [UNLOCK_WORD, 0, 0])?;
    println!("the next update session may write record 0");
    Ok(())
}

/// The session of the update tool, on a connection that is there already.
// TRLC-LINKS: REQ-FW-043
fn write_package(t: &mut UsbIpTransport, package: &str) -> Result<(), String> {
    let bytes = std::fs::read(package).map_err(|e| format!("{package}: {e}"))?;
    let package = Package::parse(&bytes).map_err(|e| format!("{package}: {e}"))?;
    let options = Options {
        host: HostRecords::Write,
        rescue_unit: true,
        ..Options::default()
    };
    let how = SessionOpts {
        access: Access::ReadWrite,
        log: Log::memory(),
    };
    let done = Session::connect(t, Guesses::default(), how)
        .and_then(|mut s| hxupdate::client::update(&mut s, &package, &options))
        .map_err(|e| e.to_string())?;
    println!("written: records {:?}", done.records);
    Ok(())
}

/// A request that must succeed.
// TRLC-LINKS: REQ-FW-041
fn get<T: Transport>(c: &mut Client<T>, op: u32, args: [u32; 3]) -> Result<Vec<u8>, String> {
    match c.ask(op, args)? {
        (0, payload) => Ok(payload),
        (s, _) => Err(STATUS
            .get(s as usize)
            .map_or_else(|| format!("status {s}"), ToString::to_string)),
    }
}

// TRLC-LINKS: REQ-FW-041
fn save(file: &str, b: &[u8]) -> Result<(), String> {
    std::fs::write(file, b).map_err(|e| format!("{file}: {e}"))
}

// TRLC-LINKS: REQ-FW-041
fn hello(b: &[u8]) {
    let signs = word(b, 1);
    println!("protocol version    {}", word(b, 0));
    println!(
        "last reset          watchdog flag {}, marker {}",
        signs & 1,
        signs >> 1 & 1
    );
    let start = match word(b, 2) {
        0 => "not tried".into(),
        0x100 => "not tried: a sign could not be cleared".into(),
        n => format!("failed, reason {n}"),
    };
    println!("vendor start        {start}");
    println!("running for         {} ms", word(b, 3));
    println!("starts of the M0    {}", word(b, 4));
    if word(b, 5) != 0 {
        let [pc, lr, s] = [6, 7, 8].map(|k| word(b, k));
        println!("fault of the M0     pc {pc:#010x} lr {lr:#010x} status {s:#010x}");
    }
    let (text, hash) = b
        .get(36..)
        .and_then(|b| b.get(..BUILD_LEN + HASH_LEN))
        .and_then(|b| b.split_at_checked(BUILD_LEN))
        .unwrap_or_default();
    println!(
        "build               {}",
        String::from_utf8_lossy(text).trim_end_matches('\0')
    );
    let hash: String = hash.iter().map(|x| format!("{x:02x}")).collect();
    println!("programs, SHA-256   {hash}");
    let clock = (36 + BUILD_LEN + HASH_LEN) / 4;
    println!(
        "core clock          {} kHz, {}",
        word(b, clock) / 1000,
        if word(b, clock + 1) == 1 {
            "measured"
        } else {
            "assumed: no measurement"
        }
    );
}

// TRLC-LINKS: REQ-FW-041
fn headers(b: &[u8]) {
    println!("record  readable  magic     version   crc32     size");
    for r in 0..16 {
        let w = [0, 1, 2, 3, 4].map(|k| word(b, 5 * r + k));
        println!(
            "{r:>6}  {:>8}  {:08x}  {:08x}  {:08x}  {}",
            w[0], w[1], w[2], w[3], w[4]
        );
    }
}

// TRLC-LINKS: REQ-FW-041
fn crc<T: Transport>(c: &mut Client<T>, record: u32) -> Result<(), String> {
    let (mut offset, mut sum) = (0, 0);
    loop {
        let b = get(c, 4, [record, offset, sum])?;
        let (len, size, stored) = (word(&b, 0), word(&b, 2), word(&b, 3));
        sum = word(&b, 1);
        offset += len;
        if offset >= size || len == 0 {
            let same = if sum == stored { "same" } else { "DIFFERENT" };
            println!("record {record}: {size} bytes, crc32 {sum:08x}, header {stored:08x}: {same}");
            return Ok(());
        }
    }
}

// TRLC-LINKS: REQ-FW-041
fn card(b: &[u8]) {
    let four = |at: usize| {
        [0, 1, 2, 3]
            .map(|k| format!("{:08x}", word(b, at + k)))
            .join(" ")
    };
    println!("OCR         {:08x}", word(b, 0));
    println!("CID         {}", four(1));
    println!("CSD         {}", four(5));
    println!("addressing  {}", word(b, 9));
    println!("sectors     {}", word(b, 10));
}

// TRLC-LINKS: REQ-FW-041
fn copies(b: &[u8]) {
    let state = ["valid", "invalid", "unreadable"];
    let why = [
        "may be written",
        "refused: the other copy is not valid",
        "refused: kept as the way back",
        "refused: no copy can be read (unlock)",
        "refused: the addressing of the card is not proven",
    ];
    for r in 0..2 {
        let (s, w) = (word(b, 2 * r) as usize, word(b, 2 * r + 1) as usize);
        println!(
            "record {r}: {}, {}",
            state.get(s).unwrap_or(&"?"),
            why.get(w).unwrap_or(&"?")
        );
    }
    println!("record 0 carries our tag:              {}", word(b, 4) == 1);
    println!("record 1 is the vendor image expected: {}", word(b, 5) == 1);
    println!("addressing proven:                     {}", word(b, 6) == 1);
}

// TRLC-LINKS: REQ-FW-041
fn pins(b: &[u8]) {
    for (k, name) in ["P1_1", "P1_2", "P2_8", "P2_9"].iter().enumerate() {
        let (function, level) = (word(b, 2 * k), word(b, 2 * k + 1));
        let input = if function & 1 << 6 != 0 {
            ""
        } else {
            " (input buffer off: no level)"
        };
        println!("{name}: pin register {function:#x}, level {level}{input}");
    }
}

// TRLC-LINKS: REQ-FW-041
fn read_entry<T: Transport>(c: &mut Client<T>) -> Result<Vec<u8>, String> {
    let mut b = Vec::new();
    for at in (0..ENTRY_LEN).step_by(PIECE as usize) {
        b.extend(get(c, 2, [at, 0, 0])?);
    }
    Ok(b)
}

// TRLC-LINKS: REQ-FW-041
fn show_entry(b: &[u8]) {
    const NAMES: [(&str, usize); 28] = [
        ("lr", entry::LR),
        ("xpsr", entry::XPSR),
        ("primask", entry::PRIMASK),
        ("basepri", entry::BASEPRI),
        ("faultmask", entry::FAULTMASK),
        ("control", entry::CONTROL),
        ("msp", entry::MSP),
        ("psp", entry::PSP),
        ("vtor", entry::VTOR),
        ("cpacr", entry::CPACR),
        ("ccr", entry::CCR),
        ("shcsr", entry::SHCSR),
        ("mpu_ctrl", entry::MPU_CTRL),
        ("syst_csr", entry::SYST_CSR),
        ("demcr", entry::DEMCR),
        ("dwt_ctrl", entry::DWT_CTRL),
        ("wwdt_mod", entry::WDMOD),
        ("marker", entry::MARKER),
        ("nvic_iser0", entry::ISER),
        ("nvic_iser1", entry::ISER + 1),
        ("nvic_ispr0", entry::ISPR),
        ("nvic_ispr1", entry::ISPR + 1),
        ("icsr", entry::ICSR),
        ("wwdt_tc", entry::WDTC),
        ("wwdt_tv", entry::WDTV),
        ("protected", entry::PROTECTED),
        ("scr", entry::SCR),
        ("rgu.active1", entry::RESETS),
    ];
    for k in 0..12 {
        println!("r{k:<20} {:08x}", word(b, k));
    }
    for (name, k) in NAMES {
        println!("{name:<21} {:08x}", word(b, k));
    }
    let mut at = entry::SNAPSHOT;
    let clocks = word(b, entry::CLOCKS);
    for block in &SNAPSHOT {
        if clocks & block.clock.bit() == 0 {
            println!("{:<16} clock off", block.name);
            at += block.words as usize;
            continue;
        }
        for k in 0..block.words {
            println!(
                "{:<16} {:08x}  {:08x}",
                block.name,
                block.base + 4 * k,
                word(b, at)
            );
            at += 1;
        }
    }
}
