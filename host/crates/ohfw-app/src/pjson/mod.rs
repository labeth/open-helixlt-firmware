// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Presets as JSON (`docs/preset-format.md` §5): how they travel over the editor protocol and are
//! shared. Reading is tolerant: what is left out takes its first value, what is out of range is
//! brought into it.
mod read;
#[cfg(test)]
mod tests;
mod write;

pub use read::{from_json, Bad};
pub use write::to_json;

use crate::preset::{FsFunc, PARTS};

/// Names of the parts.
const PART_KEYS: [&str; PARTS] = ["guitar", "keys", "drums"];

/// Footswitch functions without arguments and their names.
const PLAIN: [(&str, FsFunc); 6] = [
    ("none", FsFunc::None),
    ("tap", FsFunc::Tap),
    ("tuner", FsFunc::Tuner),
    ("preset_up", FsFunc::PresetUp),
    ("preset_down", FsFunc::PresetDown),
    ("play", FsFunc::Play),
];

/// Names of the velocity curves, in the order of their codes.
const CURVES: [&str; 3] = ["linear", "soft", "hard"];
