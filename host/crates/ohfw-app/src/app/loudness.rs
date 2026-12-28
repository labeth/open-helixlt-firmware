// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Which sound of a preset is too loud, from the mean squares of what all of them put out: now, and
//! one to two seconds before.
use crate::preset::At;
use alloc::vec::Vec;
use ohfw_screen::ui::log2;

/// What a sound adds to the level counts from 6 dB on, in octaves.
const RISE: f32 = 1.0;
/// Rises that differ by less than 3 dB are the same: what follows a loud sound is loud with it.
const SAME: f32 = 0.5;
/// Below this level everything is silence, in octaves.
const SILENCE: f32 = -20.0;

/// The level of a sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    pub at: At,
    pub now: f32,
    /// None when the sound has not run so long.
    pub before: Option<f32>,
}

/// A mean square in octaves of the level, 0 at full scale.
// TRLC-LINKS: REQ-FW-319
fn octaves(level: f32) -> f32 {
    (log2(level.max(f32::MIN_POSITIVE)) / 2.0).max(SILENCE)
}

/// How far a mean square is over full scale; what is not over it troubles nobody.
// TRLC-LINKS: REQ-FW-319
fn over(level: f32) -> f32 {
    octaves(level).max(0.0)
}

/// The first of those that rise as much as the one that rises most, if that is enough.
// TRLC-LINKS: REQ-FW-319
fn first_of_the_highest(rises: &[(At, f32)]) -> Option<At> {
    let most = rises.iter().fold(0.0f32, |m, r| m.max(r.1));
    let is_high = |r: &&(At, f32)| r.1 >= RISE.max(most - SAME);
    rises.iter().find(is_high).map(|r| r.0)
}

/// The sound that rose most over full scale.
// TRLC-LINKS: REQ-FW-319
fn rose_most(chains: &[Vec<Reading>]) -> Option<At> {
    let rise = |r: &Reading| (r.at, r.before.map_or(0.0, |b| over(r.now) - over(b)));
    let rises: Vec<(At, f32)> = chains.iter().flatten().map(rise).collect();
    first_of_the_highest(&rises)
}

/// The sound that adds most to what goes into it. The input of a chain counts as full scale.
// TRLC-LINKS: REQ-FW-319, REQ-FW-335
pub fn adds_most(chains: &[Vec<Reading>]) -> Option<At> {
    let gains = chains.iter().flat_map(|chain| {
        let into = core::iter::once(0.0).chain(chain.iter().map(|r| over(r.now)));
        chain.iter().zip(into).map(|(r, i)| (r.at, over(r.now) - i))
    });
    first_of_the_highest(&gains.collect::<Vec<_>>())
}

/// What goes into each sound of a chain and what comes out, in dB over full scale. `input` is the mean square
/// of what goes into the first one.
// TRLC-LINKS: REQ-FW-499
pub fn in_and_out(chain: &[Reading], input: f32) -> impl Iterator<Item = (At, [f32; 2])> + '_ {
    let db = |level| 20.0 * core::f32::consts::LOG10_2 * octaves(level);
    let into = core::iter::once(input).chain(chain.iter().map(|r| r.now));
    chain
        .iter()
        .zip(into)
        .map(move |(r, i)| (r.at, [i, r.now].map(db)))
}

/// The sound that has made the output too loud.
// TRLC-LINKS: REQ-FW-319
pub fn too_loud(chains: &[Vec<Reading>]) -> Option<At> {
    rose_most(chains).or_else(|| adds_most(chains))
}
