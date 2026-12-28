// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! M0 image (flattened at 0x2000_0000), M4 ELF with it embedded, and the spec 02 §4.1 host
//! image with the entry at the local-SRAM trampoline `ohfw_entry`.
use crate::{read, run, write, Ctx};
use object::{Object, ObjectSegment, ObjectSymbol};
use std::path::{Path, PathBuf};
use std::process::Command;

const M4_TARGET: &str = "thumbv7em-none-eabihf";
pub const M0_TARGET: &str = "thumbv6m-none-eabi";
const M0_BASE: u32 = 0x2000_0000;
const M0_LIMIT: u32 = 0xA000;
/// The simulator's panel is a Cortex-M3 with its program at the start of the flash.
const PANEL_TARGET: &str = "thumbv7m-none-eabi";
const PANEL_LIMIT: u32 = 0x2_0000;
/// Image magic and header length (spec 02 §4.1).
const IMAGE_MAGIC: u32 = 0x230B_0C5E;
const HEADER_LEN: usize = 0x34;

/// One firmware package to build: for which target, with which environment and features.
pub struct FwBuild<'a> {
    pub pkg: &'a str,
    pub target: &'a str,
    pub env: &'a [(&'a str, &'a Path)],
    pub feats: &'a [&'a str],
}

// TRLC-LINKS: REQ-FW-023
pub fn cargo_build(ctx: &Ctx, b: &FwBuild) -> Result<PathBuf, String> {
    let FwBuild {
        pkg,
        target,
        env,
        feats,
    } = *b;
    let fw = ctx.root.join("fw");
    // per output directory, so parallel runs (OHFW_OUT) never share firmware artefacts
    let tdir = ctx.out.join("fw-build");
    let mut cmd = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    cmd.current_dir(&fw)
        .env_remove("CARGO_TARGET_DIR")
        .args(["build", "-q", "-p", pkg, "--target", target, "--target-dir"])
        .arg(&tdir);
    for (k, v) in env {
        cmd.env(k, v);
    }
    if !feats.is_empty() {
        cmd.arg("--features").arg(feats.join(","));
    }
    if ctx.release {
        cmd.arg("--release");
    }
    run(&mut cmd)?;
    Ok(tdir.join(target).join(ctx.profile()).join(pkg))
}

/// Load segments (physical address, bytes) of an ELF32.
// TRLC-LINKS: REQ-FW-023
pub fn segments(elf: &[u8]) -> Result<Vec<(u32, Vec<u8>)>, String> {
    let file = object::File::parse(elf).map_err(|e| format!("ELF: {e}"))?;
    let object::File::Elf32(f) = &file else {
        return Err("not ELF32".into());
    };
    use object::read::elf::ProgramHeader;
    let e = f.endian();
    let mut out = Vec::new();
    for s in file.segments() {
        let data = s.data().map_err(|e| format!("segment: {e}"))?;
        if data.is_empty() {
            continue;
        }
        let ph = f
            .elf_program_headers()
            .iter()
            .find(|p| p.p_offset(e) as u64 == s.file_range().0 && p.p_filesz(e) > 0)
            .ok_or("segment without program header")?;
        out.push((ph.p_paddr(e), data.to_vec()));
    }
    Ok(out)
}

// TRLC-LINKS: REQ-FW-023
pub fn symbol(elf: &[u8], name: &str) -> Result<u32, String> {
    let file = object::File::parse(elf).map_err(|e| format!("ELF: {e}"))?;
    file.symbols()
        .find(|s| s.name() == Ok(name))
        .map(|s| s.address() as u32)
        .ok_or(format!("symbol {name} not in the M4 ELF"))
}

// TRLC-LINKS: REQ-FW-023
pub fn flatten(segs: &[(u32, Vec<u8>)], base: u32, limit: u32) -> Result<Vec<u8>, String> {
    let mut img = Vec::new();
    for (a, d) in segs {
        let off = a
            .checked_sub(base)
            .ok_or(format!("segment {a:#x} below {base:#x}"))? as usize;
        let end = off + d.len();
        if end > limit as usize {
            return Err(format!("image of {end:#x} bytes, limit {limit:#x}"));
        }
        if img.len() < end {
            img.resize(end, 0);
        }
        img[off..end].copy_from_slice(d);
    }
    Ok(img)
}

/// Host image of spec 02 §4.1.
// TRLC-LINKS: REQ-FW-023
// ENGMODEL-LINKS: DO-FW-PARTITION
pub fn host_image(segs: &[(u32, Vec<u8>)], entry: u32) -> Vec<u8> {
    let mut img = vec![0u8; HEADER_LEN];
    let w = |img: &mut Vec<u8>, o: usize, v: u32| img[o..o + 4].copy_from_slice(&v.to_le_bytes());
    w(&mut img, 0x00, IMAGE_MAGIC);
    w(&mut img, 0x0C, 2);
    w(&mut img, 0x10, segs.len() as u32);
    w(&mut img, 0x14, entry | 1);
    // 0x18: meaning UNVERIFIED (spec 02 §4.1); 0.
    w(&mut img, 0x1C, 0x20);
    for (addr, data) in segs {
        let hdr = img.len();
        let padded = data.len().div_ceil(4) * 4;
        let next = hdr + 12 + padded;
        img.extend_from_slice(&(padded as u32).to_le_bytes());
        img.extend_from_slice(&addr.to_le_bytes());
        img.extend_from_slice(&(next as u32).to_le_bytes());
        img.extend_from_slice(data);
        img.resize(next, 0);
    }
    hxpkg::images::fix_host(&mut img);
    img
}

/// Build both images; `sim` adds the semihosting exit (simulator only).
/// The SDK commit the firmware is pinned to (`host/SDK_PIN`) and the one actually checked out
/// beside it; both go into `sdk-pin.txt` with the images, and a difference is reported.
pub fn record_sdk(ctx: &Ctx) -> Result<(), String> {
    let pin = std::fs::read_to_string(ctx.root.join("SDK_PIN"))
        .map_err(|e| format!("host/SDK_PIN: {e}"))?
        .trim()
        .to_string();
    let sdk = ctx.root.join("../../open-helixlt-sdk");
    let head = Command::new("git")
        .arg("-C")
        .arg(&sdk)
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "unknown".into());
    let dirty = Command::new("git")
        .arg("-C")
        .arg(&sdk)
        .args(["status", "--porcelain", "--untracked-files=no"])
        .output()
        .map(|o| !o.stdout.is_empty())
        .unwrap_or(false);
    if head != pin || dirty {
        eprintln!(
            "warning: SDK checkout {head}{} differs from host/SDK_PIN {pin}",
            if dirty { " (modified)" } else { "" }
        );
    }
    write(
        &ctx.out.join("sdk-pin.txt"),
        format!(
            "pin {pin}\nbuilt-with {head}{}\n",
            if dirty { " modified" } else { "" }
        )
        .as_bytes(),
    )
}

/// The M0 ELF, its flattened image, and where that image was written (`m0.bin`).
// TRLC-LINKS: REQ-FW-023
fn build_m0(ctx: &Ctx) -> Result<(Vec<u8>, Vec<u8>, PathBuf), String> {
    let m0_elf = read(&cargo_build(
        ctx,
        &FwBuild {
            pkg: "ohfw-m0",
            target: M0_TARGET,
            env: &[],
            feats: &[],
        },
    )?)?;
    let m0_bin = flatten(&segments(&m0_elf)?, M0_BASE, M0_LIMIT)?;
    let m0_path = ctx.out.join("m0.bin");
    write(&m0_path, &m0_bin)?;
    Ok((m0_elf, m0_bin, m0_path))
}

/// By this text the stand-in for the panel's program is recognised.
pub const STAND_IN_MARK: &[u8] = b"open-helixlt:panel-stand-in";

/// The stand-in for the panel's program that behaves as `kind` says, as a flash image for `--panel` of the
/// simulator. It has a file of its own and is in no image or package.
// TRLC-LINKS: REQ-FW-024
pub fn panel_stand_in(ctx: &Ctx, kind: &str) -> Result<PathBuf, String> {
    let elf = cargo_build(
        ctx,
        &FwBuild {
            pkg: "ohfw-panel-stand-in",
            target: PANEL_TARGET,
            env: &[("OHFW_PANEL_KIND", Path::new(kind))],
            feats: &[],
        },
    )?;
    let mut img = flatten(&segments(&read(&elf)?)?, 0, PANEL_LIMIT)?;
    if !contains(&img, STAND_IN_MARK) {
        return Err("the stand-in for the panel lacks its mark".into());
    }
    sign_vectors(&mut img);
    let path = ctx.out.join(format!("panel-stand-in-{kind}.bin"));
    write(&path, &img)?;
    Ok(path)
}

/// The boot program starts an image whose first eight words add up to zero.
// TRLC-LINKS: REQ-FW-024
fn sign_vectors(img: &mut [u8]) {
    let word = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let sum = img[..28].chunks(4).map(word).fold(0, u32::wrapping_add);
    img[28..32].copy_from_slice(&sum.wrapping_neg().to_le_bytes());
}

// TRLC-LINKS: REQ-FW-023
pub fn contains(img: &[u8], text: &[u8]) -> bool {
    img.windows(text.len()).any(|w| w == text)
}

/// Strings that only the `sim-test-hooks` code contains: what the main loop logs when a scenario
/// starves it or sets the word `pins`, and what a start logs that hangs on purpose.
const TEST_HOOKS: [&[u8]; 9] = [
    b"test: this start hangs",
    b"test: starving the main loop",
    b"test: the DSPs may drive the pins",
    b"test: the host stops with cause",
    b"test: full level at the outputs",
    b"test: DSP 2 gets half an engine",
    b"test: the player pushes switch",
    b"test: the backup is",
    b"test: full level may be chosen",
];
/// By this text the update tool of the SDK recognises programs of this project.
const OWN_MARK: &[u8] = b"open-helixlt:own-program";
/// The start of the text by which a host declares an update service that keeps every promise of
/// spec 08 §7.8. Ours does not, so its image must not say so.
const SERVICE_CLAIM: &[u8] = b"open-helixlt:update-service:";

/// What the texts in a host image say that they must not, or do not say.
// TRLC-LINKS: REQ-FW-023, REQ-FW-345, REQ-FW-347
fn check_texts(img: &[u8], sim: bool) -> Result<(), String> {
    let has = |text: &[u8]| contains(img, text);
    if has(STAND_IN_MARK) {
        return Err(
            "host.img contains the stand-in for the panel (open-helixlt:panel-stand-in)".into(),
        );
    }
    if !has(OWN_MARK) {
        return Err("host.img does not contain the mark open-helixlt:own-program".into());
    }
    if has(SERVICE_CLAIM) {
        return Err("host.img claims an update service (open-helixlt:update-service:)".into());
    }
    // the hooks must be in every simulator image, or their check would look for a wrong text
    match TEST_HOOKS.iter().find(|t| has(t) != sim) {
        Some(_) if sim => Err("host.img lacks a simulator test hook".into()),
        Some(_) => Err("host.img contains the simulator test hooks (sim-test-hooks)".into()),
        None => Ok(()),
    }
}

// TRLC-LINKS: REQ-FW-023
// ENGMODEL-LINKS: FLOW-FW-BUILD, EVT-BUILD
pub fn build(ctx: &Ctx, sim: bool) -> Result<PathBuf, String> {
    record_sdk(ctx)?;
    let (m0_elf, m0_bin, m0_path) = build_m0(ctx)?;
    let feats: &[&str] = if sim {
        &["semihosting-exit", "sim-test-hooks"]
    } else {
        &[]
    };
    let m4_elf = read(&cargo_build(
        ctx,
        &FwBuild {
            pkg: "ohfw-m4",
            target: M4_TARGET,
            env: &[("OHFW_M0_BIN", &m0_path)],
            feats,
        },
    )?)?;
    let segs = segments(&m4_elf)?;
    let img = host_image(&segs, symbol(&m4_elf, "ohfw_entry")?);
    check_texts(&img, sim)?;
    let problems = hxpkg::images::check_host(&img);
    if !problems.is_empty() {
        return Err(format!("host.img: {}", problems.join("; ")));
    }
    write(&ctx.out.join("host.elf"), &m4_elf)?;
    write(&ctx.out.join("m0.elf"), &m0_elf)?;
    let p = ctx.out.join("host.img");
    write(&p, &img)?;
    eprintln!(
        "host.img: {} bytes, {} segments, M0 {} bytes",
        img.len(),
        segs.len(),
        m0_bin.len()
    );
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // TRLC-LINKS: REQ-FW-023, REQ-FW-345, REQ-FW-347
    fn the_texts_of_an_image_are_checked() {
        let check = |texts: &[&[u8]], sim| check_texts(&texts.join(&b"\0"[..]), sim);
        let mark = [OWN_MARK];
        assert_eq!(check(&[OWN_MARK], false), Ok(()));
        assert_eq!(check(&[&mark[..], &TEST_HOOKS].concat(), true), Ok(()));
        let refused = |texts: &[&[u8]], sim| check(texts, sim).unwrap_err();
        assert!(refused(&[], false).contains("the mark"));
        assert!(refused(&[OWN_MARK, SERVICE_CLAIM], false).contains("claims"));
        assert!(refused(&[OWN_MARK, STAND_IN_MARK], false).contains("stand-in for the panel"));
        for hook in TEST_HOOKS {
            assert!(refused(&[OWN_MARK, hook], false).contains("contains the simulator"));
            assert!(refused(&[OWN_MARK, hook], true).contains("lacks"));
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn the_first_eight_words_of_the_panel_add_up_to_zero() {
        let mut img: Vec<u8> = (1..=40).collect();
        sign_vectors(&mut img);
        let words = img[..32]
            .chunks(4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()));
        assert_eq!(words.fold(0, u32::wrapping_add), 0);
        assert_eq!((img[27], img[32]), (28, 33), "the rest stays");
    }

    #[test]
    // TRLC-LINKS: REQ-FW-023
    fn image_header_and_chain() {
        let segs = vec![
            (0x1000_0000, vec![1, 2, 3, 4, 5]),
            (0x2800_0000, vec![9; 8]),
        ];
        let img = host_image(&segs, 0x1000_0000);
        assert!(hxpkg::images::check_host(&img).is_empty());
        let w = |o: usize| u32::from_le_bytes(img[o..o + 4].try_into().unwrap());
        assert_eq!(w(0x14), 0x1000_0001);
        let s2 = w(0x3C) as usize;
        assert_eq!(w(s2 + 8) as usize, img.len());
    }
}
