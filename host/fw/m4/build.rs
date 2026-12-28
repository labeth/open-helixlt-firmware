// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Linker script on the search path; the M0 image (`OHFW_M0_BIN`, built first by the xtask)
//! staged for `include_bytes!`.
use std::{env, fs, path::PathBuf};

// TRLC-LINKS: REQ-FW-023
fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::copy("memory.x", out.join("memory.x")).unwrap();
    println!("cargo:rustc-link-search={}", out.display());
    println!("cargo:rerun-if-changed=memory.x");
    println!("cargo:rerun-if-env-changed=OHFW_M0_BIN");
    println!("cargo:rerun-if-env-changed=OHFW_DSP_LINK_HZ");
    let bin = match env::var_os("OHFW_M0_BIN") {
        Some(p) => {
            println!("cargo:rerun-if-changed={}", PathBuf::from(&p).display());
            fs::read(&p).expect("OHFW_M0_BIN")
        }
        None => Vec::new(),
    };
    fs::write(out.join("m0.bin"), bin).unwrap();
}
