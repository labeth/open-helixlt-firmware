// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M0
//! Linker script on the search path.
use std::{env, fs, path::PathBuf};

// TRLC-LINKS: REQ-FW-023
fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::copy("memory.x", out.join("memory.x")).unwrap();
    println!("cargo:rustc-link-search={}", out.display());
    println!("cargo:rerun-if-changed=memory.x");
}
