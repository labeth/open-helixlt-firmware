// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
mod backup;
mod clock;
mod drums;
mod ears;
mod editing;
mod failing;
mod feet;
mod finding;
mod gig;
mod guard;
mod holding;
mod keeping;
mod keys;
mod labels;
mod lights;
mod limit;
mod link;
mod loading;
mod meanwhile;
mod order;
mod pages;
mod pedals;
mod pictures;
mod pitch;
mod playing;
mod promises;
mod reports;
mod robust;
mod scale;
mod shapes;
mod stage;
mod stops;
mod strangers;
mod tuning;
mod volume;
mod words;

use super::nav::Page;
use super::*;
use crate::bench::Unit;
use crate::controls::{Control, Enc, SwEv};
use crate::engine::wire::{msg, op, Msg as DspMsg};
use crate::fixture::{self, MemFiles};
use crate::preset::*;
use ohfw_screen::samples::{self, Sample};

/// The pitch so many cents above A4.
// TRLC-LINKS: REQ-FW-070
fn from_a(cents: f32) -> f32 {
    440.0 * ohfw_screen::ui::exp2(cents / 1200.0)
}

/// How many messages have operation `o`.
// TRLC-LINKS: REQ-FW-010
fn count(m: &[Vec<DspMsg>; 2], o: u8) -> usize {
    m.iter().flatten().filter(|m| m.op == o).count()
}
