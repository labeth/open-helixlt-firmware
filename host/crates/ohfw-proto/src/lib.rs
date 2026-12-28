// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Wire formats of the host firmware (our own designs, documented in `docs/`).
#![no_std]

pub mod audio;
pub mod crc;
#[cfg(kani)]
mod kani_proofs;
pub mod mbox;
pub mod msc;
pub mod ohep;
pub mod pipelink;
pub mod usb;
