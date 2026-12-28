// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Decisions of the rescue image (docs/rescue-image.md), hardware-free so they run and are
//! tested on a PC. The programs `fw/rescue-m4` and `fw/rescue-m0` only add register access.
//!
//! - [`start`]: signs of the last reset, start of the vendor image or of the service (§3)
//! - [`exit`]: every deliberate way out, and the M0's supervision (§3, §7)
//! - [`policy`]: which partition may be opened (§4)
//! - [`vendor`]: checks and memory layout of the vendor image (§3)
//! - [`memtest`]: the SDRAM test before the vendor image is loaded (§3)
//! - [`clock`]: the measured core clock (§3)
//! - [`config`]: constants that packaging takes from the owner's vendor image
//! - [`link`]: the shared block between the two cores (§7)
//! - [`diag`]: the diagnostics protocol (docs/rescue-diagnostics.md)
//! - [`tag`]: search for a byte pattern in a stream of pieces
//! - [`port`]: the diagnostics stream on the message pipe (feature `service`)
//! - [`server`]: update service and diagnostics between the shared block and the card (feature `service`)
#![cfg_attr(not(test), no_std)]
#[cfg(feature = "service")]
extern crate alloc;

pub mod clock;
pub mod config;
pub mod diag;
pub mod exit;
pub mod link;
pub mod memtest;
pub mod policy;
#[cfg(feature = "service")]
pub mod port;
#[cfg(feature = "service")]
pub mod server;
pub mod start;
pub mod tag;
pub mod vendor;

/// Little-endian word at byte `at`, if it is inside `b`.
// TRLC-LINKS: REQ-FW-041
pub(crate) fn word(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..)?.first_chunk().map(|c| u32::from_le_bytes(*c))
}
