// ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
//! Builds the engine's portable C (lib/, engine/ without the hw_* hardware files, blocks/, nam/) and
//! c/ux_shim.c for the build host as one shared library, which the crate loads once per DSP.
//! The C compiler is `CC` or `cc`.
use std::path::Path;
use std::process::Command;

/// The header shared with sound modules, from the dsp directory.
const ABI: &str = "../../open-helixlt-sounds/crates/soundpack/abi";

// TRLC-LINKS: REQ-FW-001, REQ-FW-051
fn main() {
    let dsp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = Path::new(&std::env::var("OUT_DIR").unwrap()).join("libdspux.so");
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let mut cmd = Command::new(&cc);
    cmd.args(["-O2", "-g0", "-fPIC", "-shared", "-DDSP_HOST=1"])
        // the same float semantics as the reference build (dsp-tests): no FMA contraction
        .args([
            "-ffp-contract=off",
            "-fno-fast-math",
            "-fno-strict-aliasing",
            "-w",
        ]);
    for i in [ABI, "include", "lib", "engine", "blocks", "nam"] {
        cmd.arg("-I").arg(dsp.join(i));
    }
    for sub in ["lib", "engine", "blocks", "nam"] {
        let d = dsp.join(sub);
        println!("cargo:rerun-if-changed={}", d.display());
        let mut files: Vec<_> = std::fs::read_dir(&d)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension().is_some_and(|x| x == "c")
                    && !p.file_name().unwrap().to_string_lossy().starts_with("hw_")
            })
            .collect();
        files.sort();
        cmd.args(files);
    }
    println!("cargo:rerun-if-changed=c/ux_shim.c");
    println!("cargo:rerun-if-changed={}", dsp.join("include").display());
    println!("cargo:rerun-if-env-changed=CC");
    cmd.arg("c/ux_shim.c").arg("-lm").arg("-o").arg(&out);
    let st = cmd.status().unwrap_or_else(|e| panic!("{cc}: {e}"));
    assert!(st.success(), "building the engine for the PC failed");
    println!("cargo:rustc-env=DSP_NATIVE_LIB={}", out.display());
}
