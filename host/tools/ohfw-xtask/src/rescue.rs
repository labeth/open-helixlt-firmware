// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The rescue image (docs/rescue-image.md): build, checks of §4 on both programs, and the package
//! with record 0 alone. The constants of the owner's vendor image go into the image here; the
//! package is written only into `target/`.
use crate::build::{cargo_build, flatten, host_image, record_sdk, segments, symbol, FwBuild};
use crate::package::vendor_package;
use crate::rescuetest::{address, SERVICE};
use crate::{read, verdict, write, Ctx};
use helixlt_bsp::emmc_map::PartitionHeader;
use hxpkg::archive::{Archive, Record};
use hxpkg::package::Package;
use object::{Object, ObjectSection, ObjectSymbol, SectionKind};
use ohfw_rescue::config::{Config, LEN as CONFIG_LEN};
use soundpack::sha256::sha256;
use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;

/// Soft float: the FPU stays as the loader left it.
const M4_TARGET: &str = "thumbv7em-none-eabi";
const M0_TARGET: &str = crate::build::M0_TARGET;
const M0_BASE: u32 = 0x2000_0000;
/// The shared block and its buffers start here (`ohfw_rescue::link::ADDR`).
const M0_LIMIT: u32 = 0xB000;
/// End of the M4's code and data in the image (fw/rescue-m4/memory.x).
const M4_CODE: std::ops::Range<u32> = 0x1000_0000..0x1001_4000;

/// The SWITCH arguments of the SDK's card driver: high-speed timing and 8 data lines. Any other
/// value would write something else into the card's registers.
const SWITCH_ARGS: [u32; 2] = [0x03B9_0100, 0x03B7_0200];
/// Parts of symbol names of code that programs a memory of the board.
const FORBIDDEN: [&str; 7] = [
    "semihost",
    "panel_isp",
    "eeprom",
    "otp",
    "iap",
    "spifi_",
    "flash_write",
];

// TRLC-LINKS: REQ-FW-023
fn word(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// Symbols of forbidden code in an ELF. Names of unused interrupts, all at the default handler,
/// do not count.
// TRLC-LINKS: REQ-FW-023, REQ-FW-044
fn forbidden_symbols(elf: &[u8]) -> Result<Vec<String>, String> {
    let unused = symbol(elf, "DefaultHandler")?;
    let file = object::File::parse(elf).map_err(|e| format!("ELF: {e}"))?;
    Ok(file
        .symbols()
        .filter(|s| s.address() != u64::from(unused))
        .filter_map(|s| s.name().ok().map(str::to_lowercase))
        .filter(|n| FORBIDDEN.iter().any(|f| n.contains(f)))
        .collect())
}

/// Every 32-bit constant that Thumb-2 code loads: the words of its PC-relative loads, and
/// MOVW/MOVT pairs. `is_code` tells instructions from the literals between them.
// TRLC-LINKS: REQ-FW-023, REQ-FW-044
fn code_constants(code: &[u8], is_code: impl Fn(usize) -> bool) -> BTreeSet<u32> {
    let half = |at: usize| {
        code.get(at..at + 2)
            .map_or(0, |b| u32::from(u16::from_le_bytes([b[0], b[1]])))
    };
    let mut found = BTreeSet::new();
    let mut low = [0u32; 16];
    let mut at = 0;
    while at < code.len() {
        let (a, b) = (half(at), half(at + 2));
        // the base of a PC-relative load: this address + 4, rounded down to a word
        let pc = (at + 4) & !3;
        let here = at;
        at += 2;
        if !is_code(here) {
            continue;
        }
        if a >> 11 == 0b01001 {
            found.extend(word(code, pc + 4 * (a & 0xFF) as usize));
        }
        if a >> 11 < 0b11101 {
            continue;
        }
        at += 2;
        let imm = (a & 0xF) << 12 | (a >> 10 & 1) << 11 | (b >> 12 & 7) << 8 | b & 0xFF;
        let rd = (b >> 8 & 0xF) as usize;
        match (a & 0xFBF0, b & 0x8000) {
            _ if a == 0xF8DF => found.extend(word(code, pc + (b & 0xFFF) as usize)),
            (0xF240, 0) => low[rd] = imm,
            (0xF2C0, 0) => {
                found.insert(imm << 16 | low[rd]);
            }
            _ => {}
        }
    }
    found
}

/// The constants of a program: what its code loads, and every aligned word of its data. The
/// mapping symbols `$t` and `$d` (Arm ELF ABI) tell code from data inside a section. The bytes of
/// `inner`, a program inside this one that is checked by itself, are left out.
// TRLC-LINKS: REQ-FW-023, REQ-FW-044
fn constants(elf: &[u8], inner: &[u8]) -> Result<BTreeSet<u32>, String> {
    let file = object::File::parse(elf).map_err(|e| format!("ELF: {e}"))?;
    let kinds: BTreeMap<u64, bool> = file
        .symbols()
        .filter_map(|s| match s.name() {
            Ok(n) if n.starts_with("$t") => Some((s.address(), true)),
            Ok(n) if n.starts_with("$d") => Some((s.address(), false)),
            _ => None,
        })
        .collect();
    if !kinds.values().any(|&code| code) {
        return Err("the ELF has no mapping symbols".into());
    }
    let mut found = BTreeSet::new();
    for s in file.sections() {
        let data = s.data().map_err(|e| format!("section: {e}"))?;
        match s.kind() {
            SectionKind::Text => found.extend(code_constants(data, |at| {
                let before = kinds.range(..=s.address() + at as u64).next_back();
                before.is_some_and(|(_, &code)| code)
            })),
            SectionKind::ReadOnlyData | SectionKind::Data => {
                let mut data = data.to_vec();
                let at = data.windows(inner.len().max(1)).position(|w| w == inner);
                if let Some(d) = at.and_then(|at| data.get_mut(at..at + inner.len())) {
                    d.fill(0);
                }
                found.extend((0..data.len() / 4).filter_map(|k| word(&data, 4 * k)));
            }
            _ => {}
        }
    }
    Ok(found)
}

/// Constants with the form of a CMD6 argument that writes a byte of EXT_CSD. Byte 0 is reserved in
/// the card, and its zero is a common mask.
// TRLC-LINKS: REQ-FW-023, REQ-FW-044
fn switch_args(c: &BTreeSet<u32>) -> Vec<u32> {
    c.iter()
        .copied()
        .filter(|w| w >> 24 == 3 && w & 0xFF == 0 && *w != 0x0300_0000)
        .collect()
}

/// The checks of §4 on one program.
// TRLC-LINKS: REQ-FW-023, REQ-FW-044
fn check_program(name: &str, elf: &[u8], inner: &[u8]) -> Result<(), String> {
    let bad = forbidden_symbols(elf)?;
    if !bad.is_empty() {
        return Err(format!("{name}: forbidden code: {}", bad.join(", ")));
    }
    // BKPT 0xAB, the semihosting call
    let call = |(_, b): &(u32, Vec<u8>)| b.as_chunks::<2>().0.contains(&[0xAB, 0xBE]);
    if segments(elf)?.iter().any(call) {
        return Err(format!("{name}: semihosting call"));
    }
    let c = constants(elf, inner)?;
    if let Some(w) = switch_args(&c).iter().find(|w| !SWITCH_ARGS.contains(w)) {
        return Err(format!(
            "{name}: constant {w:#010x} may be an argument of CMD6"
        ));
    }
    // the EEPROM's memory and registers
    let eeprom = |w: &&u32| {
        (0x2004_0000..0x2004_4000).contains(*w) || (0x4000_E000..0x4000_F000).contains(*w)
    };
    if let Some(w) = c.iter().find(eeprom) {
        return Err(format!("{name}: address {w:#010x} of the EEPROM"));
    }
    Ok(())
}

struct Built {
    image: Vec<u8>,
    /// Offset of the configuration block in the image.
    config: usize,
}

/// Build text of the diagnostics: the whole commit, `+` with local changes.
// TRLC-LINKS: REQ-FW-023
fn build_id(ctx: &Ctx) -> String {
    let git = |args: &[&str]| {
        Command::new("git")
            .arg("-C")
            .arg(&ctx.root)
            .args(args)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    let commit = git(&["rev-parse", "HEAD"]).unwrap_or_else(|| "unknown".into());
    let changed = git(&["status", "--porcelain", "--untracked-files=no"]);
    let mark = if changed.is_some_and(|c| c.is_empty()) {
        ""
    } else {
        "+"
    };
    format!("rescue {commit}{mark}")
}

/// Both programs, checked, as a host image that still needs the vendor's constants.
// TRLC-LINKS: REQ-FW-023, REQ-FW-044
fn build(ctx: &Ctx) -> Result<Built, String> {
    record_sdk(ctx)?;
    let m0 = read(&cargo_build(
        ctx,
        &FwBuild {
            pkg: "ohfw-rescue-m0",
            target: M0_TARGET,
            env: &[],
            feats: &[],
        },
    )?)?;
    check_program("M0", &m0, &[])?;
    let m0_bin = flatten(&segments(&m0)?, M0_BASE, M0_LIMIT)?;
    if m0_bin.is_empty() {
        return Err("the M0 program is empty".into());
    }
    let m0_path = ctx.out.join("rescue-m0.bin");
    write(&m0_path, &m0_bin)?;
    let id = build_id(ctx);
    let m4 = read(&cargo_build(
        ctx,
        &FwBuild {
            pkg: "ohfw-rescue-m4",
            target: M4_TARGET,
            env: &[("OHFW_M0_BIN", &m0_path), ("OHFW_BUILD_ID", id.as_ref())],
            feats: &[],
        },
    )?)?;
    check_program("M4", &m4, &m0_bin)?;
    write(&ctx.out.join("rescue-m0.elf"), &m0)?;
    write(&ctx.out.join("rescue-m4.elf"), &m4)?;

    let segs = segments(&m4)?;
    let inside =
        |(at, b): &(u32, Vec<u8>)| *at >= M4_CODE.start && at + b.len() as u32 <= M4_CODE.end;
    if !segs.iter().all(inside) {
        return Err("a section of the M4 program loads outside its code area".into());
    }
    // one section, so that nothing depends on how the loader treats several
    let code = flatten(&segs, M4_CODE.start, M4_CODE.end - M4_CODE.start)?;
    if !code.windows(m0_bin.len()).any(|w| w == m0_bin) {
        return Err("the M0 program is not in the M4 program".into());
    }
    let image = host_image(&[(M4_CODE.start, code)], symbol(&m4, "rescue_entry")?);
    let config = (symbol(&m4, "RESCUE_CONFIG")? - M4_CODE.start) as usize + 0x34 + 12;
    if image.get(config..config + CONFIG_LEN) != Some(&[0; CONFIG_LEN]) {
        return Err("the configuration block is not where it should be".into());
    }
    eprintln!(
        "rescue image ({id}): {} bytes, M0 {} bytes",
        image.len(),
        m0_bin.len()
    );
    Ok(Built { image, config })
}

/// The image with the constants of the vendor's record 1: header words 0x18 and 0x1C, and the
/// configuration block.
// TRLC-LINKS: REQ-FW-023, REQ-FW-040
fn with_vendor(b: &Built, vendor: &Record) -> Result<Vec<u8>, String> {
    let mut img = b.image.clone();
    let theirs = vendor
        .image
        .get(0x18..0x20)
        .ok_or("vendor image too short")?;
    if word(theirs, 0) == Some(0) {
        return Err("header word 0x18 of the vendor image is 0".into());
    }
    let header = PartitionHeader::parse(&vendor.storage_header());
    let c = Config::of((header, &vendor.image), sha256(&b.image))
        .map_err(|e| format!("this vendor image cannot be started: {e:?}"))?;
    for (at, bytes) in [(0x18, theirs), (b.config, &c.to_bytes()[..])] {
        img.get_mut(at..at + bytes.len())
            .ok_or("image too short")?
            .copy_from_slice(bytes);
    }
    hxpkg::images::fix_host(&mut img);
    let bad = hxpkg::images::check_host(&img);
    if !bad.is_empty() {
        return Err(format!("rescue image: {}", bad.join("; ")));
    }
    if !hxpkg::images::declares_update_service(&img) {
        return Err("the rescue image does not carry the update-service tag".into());
    }
    eprintln!(
        "vendor image: {} bytes, staged at {:#010x}",
        header.size, c.staging
    );
    Ok(img)
}

// TRLC-LINKS: REQ-FW-023
fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Write the rules for the sweeps of this build, if the owner has rules for the maker's firmware.
// TRLC-LINKS: REQ-FW-024
fn verdict_rules(ctx: &Ctx, vendor: &Record, hashes: &[String]) -> Result<(), String> {
    let Some(path) = std::env::var_os("OHFW_VENDOR_RULES") else {
        eprintln!("no rules for sweeps: OHFW_VENDOR_RULES is not set");
        return Ok(());
    };
    let base = String::from_utf8(read(path.as_ref())?).map_err(|e| e.to_string())?;
    let elf = read(&ctx.out.join("rescue-m4.elf"))?;
    let file = object::File::parse(&*elf).map_err(|e| format!("ELF: {e}"))?;
    let text = file.section_by_name(".text").ok_or("no .text")?;
    let start = text.address() as u32;
    let rules = verdict::rules(
        &base,
        &verdict::Build {
            hashes,
            code: start..start + text.size() as u32,
            service: address(&elf, SERVICE)? as u32,
            maker: word(&vendor.image, 0x14).ok_or("vendor image too short")?,
        },
    )?;
    for (name, text) in ["rescue-install.rules", "rescue-way-back.rules"]
        .iter()
        .zip(rules)
    {
        write(&ctx.out.join(name), text.as_bytes())?;
    }
    eprintln!("rescue-install.rules, rescue-way-back.rules: for sweeps of this build");
    Ok(())
}

/// Build, check, and write `rescue.img` and `rescue.hxf` (record 0 alone).
// TRLC-LINKS: REQ-FW-023, REQ-FW-040, REQ-FW-044
// ENGMODEL-LINKS: FLOW-FW-BUILD, EVT-BUILD
pub fn package(ctx: &Ctx) -> Result<(), String> {
    let b = build(ctx)?;
    let path = vendor_package().ok_or("set OHFW_VENDOR_HXF to your own update package")?;
    let vendor = Package::parse(&read(&path)?).map_err(|e| format!("{}: {e}", path.display()))?;
    let (Some(r0), Some(r1)) = (vendor.archive.record(0), vendor.archive.record(1)) else {
        return Err("the vendor package has no records 0 and 1".into());
    };
    let img = with_vendor(&b, r1)?;
    write(&ctx.out.join("rescue.img"), &img)?;
    let mut ours = r0.clone();
    ours.image = img.clone();
    ours.refresh().map_err(|e| e.to_string())?;
    let p = Package::new(Archive::new(vec![ours]));
    let bytes = p.to_bytes(None).map_err(|e| e.to_string())?;
    write(&ctx.out.join("rescue.hxf"), &bytes)?;
    let programs = hex(&sha256(&b.image));
    eprintln!("programs: SHA-256 {programs}");
    verdict_rules(
        ctx,
        r1,
        &[
            format!("rescue.hxf: SHA-256 {}", hex(&sha256(&bytes))),
            format!("its image: SHA-256 {}", hex(&sha256(&img))),
            format!("as built: SHA-256 {programs}"),
        ],
    )?;
    eprintln!(
        "rescue.hxf: record 0 alone, archive SHA-256 {}",
        p.sha256_hex()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // TRLC-LINKS: REQ-FW-023, REQ-FW-044
    #[test]
    fn finds_constants_in_code() {
        // movw r3, #0x0100; movt r3, #0x03AF; ldr r0, [pc, #0]; nop; two words
        let mut code = vec![0x40, 0xF2, 0x00, 0x13, 0xC0, 0xF2, 0xAF, 0x33];
        code.extend([0x00, 0x48, 0x00, 0xBF]);
        code.extend(0x03B9_0100u32.to_le_bytes());
        code.extend(0x03B7_0200u32.to_le_bytes());
        let c = code_constants(&code, |at| at < 12);
        assert_eq!(switch_args(&c), [0x03AF_0100, 0x03B9_0100]);
    }

    // TRLC-LINKS: REQ-FW-023, REQ-FW-040
    #[test]
    fn needs_the_word_of_the_vendor_image() {
        let b = Built {
            image: vec![0; 256],
            config: 128,
        };
        let head = hxpkg::archive::RecordHead {
            index: 1,
            version: 1,
            kind: 3,
        };
        let r = Record::new(head, vec![0; 64]).unwrap();
        assert!(with_vendor(&b, &r).unwrap_err().contains("0x18"));
    }
}
