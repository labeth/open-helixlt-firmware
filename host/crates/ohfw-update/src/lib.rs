// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Update service of the host firmware (spec 08 §7), hardware-free so it runs and is tested on a
//! PC. The firmware wires it to the M0's message pipe (spec 08 §6, [`link`]) and to the BSP's
//! `PartitionWrite` (header-last partition writes through `WritePolicy::FirmwarePartitions`).
//!
//! The device contract of spec 08 §7.8 is kept as explicit invariants ([`invariants`]):
//! - **I1 header last**: a partition's header is written only after all of its data, and only
//!   by a successful finish (cmd 9): the read-back data match the descriptor's Fletcher pair and
//!   the storage header, and a host copy is a host image;
//!   from open (cmd 6) until then the header is zero, so the partition is invalid.
//! - **I2 twin rule**: a host partition (0/1) is selected and opened only while the other copy is
//!   valid (storage header, storage CRC, host image checks) or it is itself invalid, and
//!   opened only directly after its accepted select: from the moment one copy is valid, one
//!   stays valid whatever the computer sends, and two bad copies can both be repaired.
//! - **I3 nothing outside**: writes stay within the 16 partitions (header sector and data
//!   area, cut at the next area).
//! - **I4 next start**: after a power cut at any instant, the start-up rule ([`startup`]) gives
//!   either a normal start with all 16 partitions valid and equal versions, or update mode.
#![cfg_attr(not(test), no_std)]
extern crate alloc;

pub mod fletcher;
pub mod invariants;
pub mod link;
pub mod pipe;
pub mod proto;
pub mod sector;
pub mod service;
pub mod starts;
pub mod startup;
pub mod store;
pub mod supervise;

pub use service::Service;
pub use store::{PartStore, Partition};
