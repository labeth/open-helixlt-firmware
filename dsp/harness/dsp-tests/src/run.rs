// ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
//! Builds engine C sources for the SHARC (through the `sharc-cc` binary of open-sharc-toolchain,
//! so the tests use the same compiler as `build.sh`) and runs them in the simulated ADSP-21469
//! with the harness of `sound-bench` (ABI call stub, cycle counts).
//!
//! The compiler is located through `SHARC_CC`, `SHARC_TOOLCHAIN_BIN`, or a release build of the
//! sibling toolchain checkout.

use crate::one::{Held, One, Turn};
use sound_bench::sim::{Dsp, Program};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;

/// The `dsp/` directory.
// TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003, REQ-FW-004
pub fn dsp_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

// TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003, REQ-FW-004
fn sharc_cc() -> PathBuf {
    if let Ok(p) = std::env::var("SHARC_CC") {
        return p.into();
    }
    for c in [
        std::env::var("SHARC_TOOLCHAIN_BIN").ok().map(PathBuf::from),
        Some(dsp_dir().join("../../target-tc/release")),
        Some(dsp_dir().join("../../open-sharc-toolchain/target/release")),
    ]
    .into_iter()
    .flatten()
    {
        let p = c.join("sharc-cc");
        if p.exists() {
            return p;
        }
    }
    panic!("sharc-cc not found: set SHARC_CC or SHARC_TOOLCHAIN_BIN");
}

/// The chip's register definitions (engine/acc.c) and the header shared with sound modules, as
/// build.sh, from the dsp directory.
const SDK_DEFS: &str = "../../open-helixlt-sdk/crates/adsp2146x-defs/include";
const ABI: &str = "../../open-helixlt-sounds/crates/soundpack/abi";
/// The compiler's run-time library.
const RT: &str = "../../open-sharc-toolchain/crates/libsharc-rt/src";

/// `directory-file` of a source, as build.sh and board/hot_files.txt name it.
// TRLC-LINKS: REQ-FW-001
fn key(c: &Path) -> String {
    let part = |p: Option<&std::ffi::OsStr>| p.map(|n| n.to_string_lossy().to_string());
    let dir = part(c.parent().and_then(|p| p.file_name())).unwrap_or_default();
    format!("{dir}-{}", part(c.file_stem()).unwrap_or_default())
}

/// Optimised for speed, not for size (board/hot_files.txt), as build.sh.
// TRLC-LINKS: REQ-FW-001
fn is_hot(c: &Path) -> bool {
    let list = std::fs::read_to_string(dsp_dir().join("board/hot_files.txt")).unwrap_or_default();
    list.lines().any(|l| l == key(c))
}

/// Compiles one C file to assembly text.
// TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003, REQ-FW-004
pub fn compile(c: &Path) -> Result<String, String> {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let n = COUNT.fetch_add(1, Ordering::Relaxed);
    let name = format!("dsp-tests-{}-{n}-{}.s", std::process::id(), key(c));
    let out = std::env::temp_dir().join(name);
    let d = dsp_dir();
    let mut cmd = Command::new(sharc_cc());
    cmd.arg("-S").arg(c).arg("-o").arg(&out);
    for i in [ABI, "include", "lib", "engine", "blocks", "nam", SDK_DEFS] {
        cmd.arg("-I").arg(d.join(i));
    }
    cmd.args(["-DDSP_TEST=1", if is_hot(c) { "-O2" } else { "-Os" }]);
    // the proven optimisation passes, as build.sh (SHARC_CFLAGS overrides them; empty: none)
    let fl = std::env::var("SHARC_CFLAGS").unwrap_or_else(|_| "-fegraph -fproven-peep".into());
    cmd.args(fl.split_whitespace());
    let r = cmd.output().map_err(|e| e.to_string())?;
    if !r.status.success() {
        let text = String::from_utf8_lossy(&r.stderr);
        return Err(format!("{}: {text}", c.display()));
    }
    let s = std::fs::read_to_string(&out).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&out);
    if s.lines().any(|l| l.trim() == "IDLE;") {
        return Err(format!("{}: compiled to IDLE", c.display()));
    }
    Ok(s)
}

// TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003, REQ-FW-004
fn c_files(dir: &Path) -> Vec<PathBuf> {
    let mut fs: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension().is_some_and(|x| x == "c")
                && !p.file_name().unwrap().to_string_lossy().starts_with("hw_")
                // the way from the host link to the engine is hardware-only: tests call proto_rx (of the link itself,
                // ohl.c, the check of a module takes the CRC)
                && !["link_rx.c", "msgq.c"].contains(&&*p.file_name().unwrap().to_string_lossy())
        })
        .collect();
    fs.sort();
    fs
}

/// The C library's mathematics that modules import (LIBM of build.sh).
// TRLC-LINKS: REQ-FW-200
fn libm() -> Vec<PathBuf> {
    let script = std::fs::read_to_string(dsp_dir().join("build.sh")).unwrap_or_default();
    let list = script.lines().find_map(|l| l.strip_prefix("LIBM="));
    let names = list.expect("build.sh names LIBM").trim_matches('"');
    let dir = dsp_dir().join(RT).join("libm");
    let file = |n: &str| dir.join(format!("{n}.c"));
    names.split_whitespace().map(file).collect()
}

/// The portable sources every test image links (engine, its nodes, the neural amp, the
/// compiler's helpers, the mathematics, the test shim).
// TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003, REQ-FW-004
pub fn engine_sources() -> Vec<PathBuf> {
    let d = dsp_dir();
    let mut v = libm();
    for sub in ["lib", "engine", "blocks", "nam"] {
        v.extend(c_files(&d.join(sub)));
    }
    v.push(d.join("engine/hw_line.c")); // (it touches no hardware)
    v.push(d.join("harness/dsp-tests/c/shim.c"));
    v.push(d.join(RT).join("rt.c"));
    v
}

/// The import table of sound modules (tools/gen_imports.py), as build.sh makes it.
// TRLC-LINKS: REQ-FW-200
fn import_table() -> String {
    let d = dsp_dir();
    let out = std::env::temp_dir().join(format!("dsp-tests-{}-imports.s", std::process::id()));
    let mut cmd = Command::new("python3");
    cmd.arg("-I").arg(d.join("tools/gen_imports.py"));
    cmd.arg(d.join(ABI).join("imports.txt")).arg(&out);
    let done = cmd.status().expect("python3");
    assert!(done.success(), "gen_imports.py failed");
    let text = std::fs::read_to_string(&out).expect("the import table");
    let _ = std::fs::remove_file(&out);
    text
}

/// Assembly sources (hand-written kernels) linked into every image.
// TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003, REQ-FW-004
pub fn asm_sources() -> Vec<PathBuf> {
    let d = dsp_dir().join("asm");
    let mut fs: Vec<_> = std::fs::read_dir(&d)
        .map(|r| {
            r.filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|x| x == "s"))
                .collect()
        })
        .unwrap_or_default();
    fs.sort();
    // pure-computation helpers of the hardware layer, tested here too
    fs.push(dsp_dir().join("engine/hw_tdm.s"));
    fs
}

/// The sections of one compiled file in their places (board/sections.txt), as build.sh.
// TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003, REQ-FW-004
fn place_sections(path: &Path, asm: String) -> String {
    let key = key(path);
    let fits = |file: &str| match file.strip_suffix('*') {
        Some(start) => key.starts_with(start),
        None => key == file,
    };
    let list = std::fs::read_to_string(dsp_dir().join("board/sections.txt")).expect("the list");
    let mut moves: Vec<(&str, &str)> = vec![];
    for line in list.lines().filter(|l| !l.starts_with('#')) {
        let words: Vec<&str> = line.split_whitespace().collect();
        let [file, from, to] = words[..] else {
            panic!("sections.txt: {line}");
        };
        if fits(file) && moves.iter().all(|(had, _)| *had != from) {
            moves.push((from, to));
        }
    }
    moves.into_iter().fold(asm, |s, (from, to)| {
        s.replace(&format!(".section .{from};"), &format!(".section .{to};"))
    })
}

const STUB: &str = include_str!("stub.s");

/// Assembles and links assembly texts with the call stub and the engine image's memory map; with
/// `DSP_TEST_MAP=FILE` also writes the link's map file there (its `## Blocks` part has each
/// block's free words).
// TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003, REQ-FW-004
pub fn link(texts: &[(String, String)]) -> Result<Program, String> {
    let defs = "../../open-helixlt-sdk/crates/adsp2146x-defs/include";
    let options = sharc_as::Options {
        include_dirs: ["include", "engine", defs]
            .map(|d| dsp_dir().join(d))
            .to_vec(),
        ..Default::default()
    };
    let mut inputs = Vec::new();
    let stub = ("stub.s".to_string(), STUB.to_string());
    for (name, text) in std::iter::once(&stub).chain(texts) {
        let (obj, d) = sharc_as::assemble_str(name, text, &options);
        match obj {
            Some(o) => inputs.push(sharc_ld::Input {
                name: name.clone(),
                obj: o,
            }),
            None => return Err(format!("{}: {}", name, d.errors.join("\n"))),
        }
    }
    let memtext = std::fs::read_to_string(dsp_dir().join("board/engine21469.mem"))
        .map_err(|e| e.to_string())?;
    let mem = sharc_ld::memory::MemoryMap::parse(&memtext).map_err(|e| format!("{:?}", e))?;
    let out =
        sharc_ld::link(&inputs, &mem, &sharc_ld::Options::default()).map_err(|e| e.to_string())?;
    if let Ok(f) = std::env::var("DSP_TEST_MAP") {
        std::fs::write(&f, &out.map).map_err(|e| format!("{f}: {e}"))?;
    }
    Ok(Program { exe: out.exe })
}

/// Builds (once per test process) the image of every portable source plus the test shim.
// TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003, REQ-FW-004
pub fn image() -> Program {
    static P: OnceLock<Program> = OnceLock::new();
    P.get_or_init(|| {
        let mut texts = Vec::new();
        for f in engine_sources() {
            let asm = compile(&f).unwrap_or_else(|e| panic!("{e}"));
            texts.push((
                f.file_name().unwrap().to_string_lossy().to_string(),
                place_sections(&f, asm),
            ));
        }
        texts.push(("imports.s".to_string(), import_table()));
        for f in asm_sources() {
            texts.push((
                f.file_name().unwrap().to_string_lossy().to_string(),
                std::fs::read_to_string(&f).unwrap(),
            ));
        }
        link(&texts).unwrap_or_else(|e| panic!("{e}"))
    })
    .clone()
}

/// One loaded simulator per test process; tests serialise on it (the engine state is static).
// TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003, REQ-FW-004
#[track_caller]
pub fn dsp() -> Held<'static, Dsp> {
    static D: OnceLock<One<Dsp>> = OnceLock::new();
    D.get_or_init(|| {
        // DDR2 sections (the NAM image tables, .ext) are written once the simulator has set
        // up the DDR2 controller; Dsp::new loads the others before it does
        let mut p = image();
        let ext: Vec<_> = p
            .exe
            .sections
            .iter()
            .filter(|s| s.addr >= 0x20_0000 && !s.data.is_empty())
            .cloned()
            .collect();
        p.exe
            .sections
            .retain(|s| s.addr < 0x20_0000 || s.data.is_empty());
        let mut d = Dsp::new(&p).unwrap();
        for s in ext {
            let w: Vec<u32> = s.data.iter().map(|x| *x as u32).collect();
            d.write_u32(s.addr, &w);
        }
        One::new(Turn::Simulator, d)
    })
    .take()
}

// TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003
pub fn f(x: f32) -> u32 {
    x.to_bits()
}
