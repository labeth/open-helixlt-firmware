// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The tuner beside sounds that leave it no room, and what they do when it closes.
use super::*;
use crate::engine::place::Tool;
use crate::engine::wire::ty;
use crate::files::Kind;
use alloc::collections::BTreeMap;
use soundpack::limits;

/// What the DSPs do, as far as the messages say: the bypass mode of each node and the mute of each
/// strip since its graph began, and whether the tuner runs.
#[derive(Debug, Default)]
struct Heard {
    bypass: BTreeMap<(usize, u32), u32>,
    strips: BTreeMap<u32, bool>,
    tuner: bool,
}

/// The engine's parameter "mute" of a strip.
const MUTE: u32 = 2;

impl Heard {
    // TRLC-LINKS: REQ-FW-282, REQ-FW-071
    fn hear(&mut self, dsp: usize, m: &DspMsg) {
        let node = (dsp, m.target);
        let o = &m.operands[1..];
        match m.op {
            op::GRAPH_BEGIN => {
                self.bypass.retain(|(d, _), _| *d != dsp);
                self.tuner &= dsp != 0;
            }
            op::NODE_ADD => self.node(node, o[0]),
            op::BYPASS => {
                self.bypass.insert(node, o[0]);
            }
            op::PARAM_SET if dsp == 1 => self.param(m.target, (o[0], f32::from_bits(o[1]))),
            op::COMMAND if dsp == 0 => self.tuner = o[1] == 1,
            _ => {}
        }
    }
    // TRLC-LINKS: REQ-FW-282, REQ-FW-071
    fn node(&mut self, node: (usize, u32), ty: u32) {
        if ty >= ty::MODULE {
            self.bypass.insert(node, 0);
        } else if ty == ty::STRIP {
            self.strips.insert(node.1, false);
        }
    }
    // TRLC-LINKS: REQ-FW-071
    fn param(&mut self, slot: u32, (k, v): (u32, f32)) {
        if let Some(muted) = self.strips.get_mut(&slot).filter(|_| k == MUTE) {
            *muted = v > 0.5;
        }
    }
    /// Let `ms` pass.
    // TRLC-LINKS: REQ-FW-282
    fn wait(&mut self, u: &mut Unit, ms: u64) {
        for (dsp, all) in u.wait(ms).iter().enumerate() {
            all.iter().for_each(|m| self.hear(dsp, m));
        }
    }
    /// Whether each block of a part sounds.
    // TRLC-LINKS: REQ-FW-282
    fn sounds(&self, u: &Unit, part: u8) -> Vec<bool> {
        let blocks = &u.app.engine.now.route.parts[part as usize];
        let is_on = |n: &(usize, u32)| self.bypass[n] == 0;
        blocks.iter().map(|b| b.slots.iter().all(is_on)).collect()
    }
}

const HEAVY: Sample = Sample {
    name: "Heavy",
    ..samples::AMP
};

/// A unit whose guitar has a gate, turned off, and two sounds that fill both DSPs; the first two
/// are on the tuner's. Preset 1 has two heavy sounds alone.
// TRLC-LINKS: REQ-FW-282
fn full() -> (Unit, Heard) {
    let mut files = fixture::library();
    let mut heavy = fixture::module(&samples::AMP);
    heavy.provenance.title = HEAVY.name.into();
    heavy.cycles = limits::free(0) - limits::TUNER + 1;
    files.add(Kind::Module, &fixture::file(&heavy));
    let mut u = Unit::with(files);
    u.app.load_preset(1);
    u.wait(10);
    u.add(GUITAR, &HEAVY);
    u.add(GUITAR, &HEAVY);
    u.app.save_preset(1);
    u.app.load_preset(0);
    u.wait(10);
    u.add(GUITAR, &samples::GATE);
    u.add(GUITAR, &HEAVY);
    u.add(GUITAR, &HEAVY);
    u.app.toggle_block((GUITAR, 0));
    let mut h = Heard::default();
    u.app.reload();
    h.wait(&mut u, 100);
    assert!(!u.app.engine.has_room(Tool::Tuner));
    assert_eq!(h.sounds(&u, GUITAR), [false, true, true]);
    (u, h)
}

#[test]
// TRLC-LINKS: REQ-FW-282, REQ-FW-070, REQ-FW-071
fn the_tuner_starts_when_the_sounds_have_faded_out() {
    let (mut u, mut h) = full();
    u.app.set_tuner(true);
    h.wait(&mut u, 10);
    assert_eq!(h.sounds(&u, GUITAR), [false, false, true]);
    assert!(
        h.strips.values().all(|muted| *muted),
        "silent from the start"
    );
    assert!(!h.tuner, "the sounds still run");
    let more = (1..10).find(|_| {
        h.wait(&mut u, 10);
        h.tuner
    });
    assert_eq!(more, Some(3), "20 ms after the pass that sees them end");
    u.app.set_tuner(false);
    h.wait(&mut u, 10);
    assert!(!h.tuner);
    assert_eq!(h.sounds(&u, GUITAR), [false, true, true]);
    assert!(h.strips.values().all(|muted| !*muted));
}

#[test]
// TRLC-LINKS: REQ-FW-282, REQ-FW-070
fn with_room_the_tuner_starts_at_once_and_sounds_go_on() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    let mut h = Heard::default();
    u.app.reload();
    h.wait(&mut u, 10);
    u.app.set_tuner(true);
    h.wait(&mut u, 10);
    assert!(h.tuner);
    assert_eq!(h.sounds(&u, GUITAR), [true]);
}

#[test]
// TRLC-LINKS: REQ-FW-282, REQ-FW-008
fn what_is_switched_while_the_tuner_is_open_counts_when_it_closes() {
    let (mut u, mut h) = full();
    u.app.set_tuner(true);
    h.wait(&mut u, 50);
    u.app.toggle_block((GUITAR, 0));
    u.app.toggle_block((GUITAR, 1));
    h.wait(&mut u, 10);
    assert_eq!(h.sounds(&u, GUITAR), [false, false, true], "both rest");
    u.app.set_tuner(false);
    h.wait(&mut u, 10);
    assert_eq!(h.sounds(&u, GUITAR), [true, false, true]);
}

#[test]
// TRLC-LINKS: REQ-FW-282, REQ-FW-007
fn a_snapshot_chosen_while_the_tuner_is_open_counts_when_it_closes() {
    let (mut u, mut h) = full();
    u.app.select_snapshot(1);
    u.app.toggle_block((GUITAR, 1));
    let want: Vec<bool> = (0..3).map(|i| u.app.preset.is_on((GUITAR, i))).collect();
    u.app.select_snapshot(0);
    u.app.set_tuner(true);
    h.wait(&mut u, 50);
    u.app.select_snapshot(1);
    h.wait(&mut u, 10);
    assert_eq!(h.sounds(&u, GUITAR), [false, false, true]);
    u.app.set_tuner(false);
    h.wait(&mut u, 10);
    assert_eq!(h.sounds(&u, GUITAR), want);
    assert_ne!(want, [false, true, true], "the snapshots differ");
}

#[test]
// TRLC-LINKS: REQ-FW-282, REQ-FW-257
fn a_sound_the_engine_stopped_stays_so_after_the_tuner() {
    let (mut u, mut h) = full();
    let (dsp, slot) = u.app.engine.now.route.nodes((GUITAR, 1)).unwrap().slots[0];
    u.app.set_tuner(true);
    u.fault((dsp, slot), 1);
    h.wait(&mut u, 50);
    u.app.set_tuner(false);
    h.wait(&mut u, 10);
    assert_eq!(h.sounds(&u, GUITAR), [false, false, true]);
}

#[test]
// TRLC-LINKS: REQ-FW-282, REQ-FW-012
fn a_preset_chosen_while_the_tuner_is_open_rests_too() {
    let (mut u, mut h) = full();
    u.app.set_tuner(true);
    h.wait(&mut u, 50);
    u.app.load_preset(1);
    h.wait(&mut u, 10);
    assert_eq!(h.sounds(&u, GUITAR), [false, true]);
    assert!(!h.tuner, "the new sounds fade out first");
    h.wait(&mut u, 30);
    assert!(h.tuner);
    u.app.set_tuner(false);
    h.wait(&mut u, 10);
    assert_eq!(h.sounds(&u, GUITAR), [true, true]);
}

#[test]
// TRLC-LINKS: REQ-FW-282, REQ-FW-271
fn both_parts_of_a_whole_unit_sound_rest_and_return_together() {
    let mut files = MemFiles::default();
    let mut m = fixture::module(&samples::PIANO);
    m.cycles = limits::free(0) - limits::TUNER + 1;
    files.add(Kind::Module, &fixture::whole_unit(m, "Grand"));
    let grand = Sample {
        name: "Grand",
        ..samples::PIANO
    };
    let mut u = Unit::with(files);
    u.add(KEYS, &grand);
    let mut h = Heard::default();
    u.app.reload();
    h.wait(&mut u, 10);
    u.app.set_tuner(true);
    h.wait(&mut u, 50);
    let modes: Vec<u32> = h.bypass.values().copied().collect();
    assert_eq!((modes, h.tuner), ([1, 1].into(), true));
    u.app.set_tuner(false);
    h.wait(&mut u, 10);
    assert_eq!(h.bypass.values().copied().collect::<Vec<_>>(), [0, 0]);
}

#[test]
// TRLC-LINKS: REQ-FW-282, REQ-FW-060
fn a_footswitch_that_closes_the_tuner_brings_the_sounds_back() {
    let (mut u, mut h) = full();
    u.app.set_tuner(true);
    h.wait(&mut u, 10);
    u.press(Control::Fs(1));
    h.wait(&mut u, 50);
    assert!(!h.tuner, "closed before it started");
    assert_eq!(h.sounds(&u, GUITAR), [false, true, true]);
}
