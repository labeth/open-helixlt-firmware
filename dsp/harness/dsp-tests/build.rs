// ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
//! Compiles the portable engine sources and the test shim for the build host: the reference the
//! simulator results are compared with.
use std::path::Path;

/// The header shared with sound modules, from the dsp directory.
const ABI: &str = "../../open-helixlt-sounds/crates/soundpack/abi";

// TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003
fn main() {
    let dsp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    warn_on_sim_pin(&dsp);
    let mut b = cc::Build::new();
    configure(&mut b, &dsp);
    for sub in ["lib", "engine", "blocks", "nam"] {
        add_sources(&mut b, &dsp.join(sub));
    }
    b.file("c/shim.c");
    println!("cargo:rerun-if-changed=c/shim.c");
    println!("cargo:rerun-if-changed=../../include");
    b.compile("dspref");
}

/// The simulator the harness builds against (sibling checkout) against dsp/SIM_PIN: a warning,
/// as for the SDK pin, so a moved checkout is visible in the build output.
// TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003
fn warn_on_sim_pin(dsp: &Path) {
    let pin = std::fs::read_to_string(dsp.join("SIM_PIN")).unwrap_or_default();
    let sim = dsp.join("../../open-helixlt-sim");
    println!("cargo:rerun-if-changed={}", dsp.join("SIM_PIN").display());
    let Ok(o) = std::process::Command::new("git")
        .arg("-C")
        .arg(&sim)
        .args(["rev-parse", "HEAD"])
        .output()
    else {
        return;
    };
    let head = String::from_utf8_lossy(&o.stdout).trim().to_string();
    if !head.is_empty() && head != pin.trim() {
        println!(
            "cargo:warning=open-helixlt-sim checkout is at {head}, dsp/SIM_PIN says {}",
            pin.trim()
        );
    }
}

/// Include paths, defines and the float and aliasing flags of the host reference build.
// TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003
fn configure(b: &mut cc::Build, dsp: &Path) {
    for i in [ABI, "include", "lib", "engine", "blocks", "nam"] {
        b.include(dsp.join(i));
    }
    b.define("DSP_TEST", "1").define("DSP_HOST", "1");
    // Same float semantics as the SHARC build as far as C allows: no contraction into FMA.
    b.flag_if_supported("-ffp-contract=off")
        .flag_if_supported("-fno-fast-math");
    // the engine views f32 samples and u32 words through each other's pointers (mem_zero,
    // the resource and message words), as the SHARC build may: no type-based aliasing here
    b.flag_if_supported("-fno-strict-aliasing");
    // DSP_TESTS_SANITIZE=1: the host reference build under AddressSanitizer and
    // UndefinedBehaviorSanitizer (weekly in .github/workflows/ci.yml, job dsp-complete; it needs
    // ASAN_OPTIONS=verify_asan_link_order=0, as the Rust test binary links the runtime after its own libraries)
    println!("cargo:rerun-if-env-changed=DSP_TESTS_SANITIZE");
    if std::env::var("DSP_TESTS_SANITIZE").is_ok_and(|v| v != "0") {
        // (a float that does not fit its integer is not part of "undefined")
        b.flag("-fsanitize=address,undefined,float-cast-overflow")
            .flag("-fno-sanitize-recover=all")
            .flag("-fno-omit-frame-pointer");
        println!("cargo:rustc-link-lib=dylib=asan");
        println!("cargo:rustc-link-lib=dylib=ubsan");
    }
    b.warnings(false);
}

/// Every portable C source of directory `d` (not the `hw_` ones, which are SHARC only).
// TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003
fn add_sources(b: &mut cc::Build, d: &Path) {
    println!("cargo:rerun-if-changed={}", d.display());
    let Ok(rd) = std::fs::read_dir(d) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let n = p.file_name().unwrap().to_string_lossy().to_string();
        if p.extension().is_some_and(|x| x == "c") && !n.starts_with("hw_") {
            println!("cargo:rerun-if-changed={}", p.display());
            b.file(&p);
        }
    }
}
