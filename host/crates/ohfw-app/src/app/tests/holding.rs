// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! A preset waits for its data while the one before plays.
use super::loading::store;
use super::*;
use crate::engine::LooperState;
use crate::files::Kind;

/// `ms` of time in which DSP `stuck` takes nothing; whether a DSP was sent a new graph.
// TRLC-LINKS: REQ-FW-284
fn wait_stuck(u: &mut Unit, (stuck, ms): (usize, u64)) -> bool {
    let mut changed = false;
    for _ in 0..ms / 10 {
        u.app.tick(u.app.now + 10_000);
        u.app.service(&mut u.files);
        while let Some(m) = u.app.engine.next(1 - stuck, &mut u.files).cloned() {
            changed |= m.op == op::GRAPH_BEGIN;
            crate::bench::take(&mut u.app.engine, 1 - stuck, &m);
        }
    }
    changed
}

#[test]
// TRLC-LINKS: REQ-FW-284, REQ-FW-283
fn when_a_dsp_never_gets_its_data_the_old_preset_plays_on() {
    let (mut u, stuck) = with_a_stuck_dsp();
    let changed = wait_stuck(&mut u, (stuck, 1500));
    assert_eq!((changed, &u.message()[..]), (false, ""));
    assert!(!wait_stuck(&mut u, (stuck, 1000)), "the old graph stays");
    let shown = (u.message(), u.sounds()[0].join(", "));
    assert_eq!(
        shown,
        (
            "The preset could not be loaded".into(),
            samples::DRIVE.name.into()
        )
    );
    let level = u.app.preset.mixer[GUITAR as usize].level_db;
    let edited = (u.app.preset_index, level, u.app.dirty);
    assert_eq!(edited, (0, -7.0, true), "with its edits");
}

#[test]
// TRLC-LINKS: REQ-FW-284, REQ-FW-074
fn a_loop_survives_a_preset_that_could_not_be_loaded() {
    let (mut u, stuck) = with_a_stuck_dsp();
    assert_eq!(u.app.engine.now.looper, LooperState::Empty);
    wait_stuck(&mut u, (stuck, 2500));
    assert_eq!(u.app.engine.now.looper, LooperState::Playing);
}

#[test]
// TRLC-LINKS: REQ-FW-284, REQ-FW-260
fn a_dsp_that_takes_messages_again_can_load_the_preset() {
    let (mut u, stuck) = with_a_stuck_dsp();
    wait_stuck(&mut u, (stuck, 2500));
    assert_eq!(count(&u.wait(100), op::GRAPH_BEGIN), 0);
    u.app.load_preset(5);
    let m = u.wait(100);
    assert_eq!(count(&m, op::GRAPH_BEGIN), 2);
    assert!(count(&m, op::RES_END) >= 1);
}

#[test]
// TRLC-LINKS: REQ-FW-284
fn a_dsp_that_stays_stuck_is_told_every_two_seconds() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.wait(20);
    let (stuck, _) = u.app.engine.now.route.nodes((GUITAR, 0)).unwrap().slots[0];
    u.app.stopped(stuck);
    u.start_dsps();
    let told = [2500, 1000, 1000].map(|ms| {
        u.app.message = None;
        wait_stuck(&mut u, (stuck, ms));
        !u.message().is_empty()
    });
    assert_eq!(told, [true, false, true]);
}

/// Preset 0, edited and with a loop, plays; preset 5 has been chosen, and the DSP that is
/// returned lacks data for it.
// TRLC-LINKS: REQ-FW-284
fn with_a_stuck_dsp() -> (Unit, usize) {
    let mut u = Unit::new();
    let mut p = Preset::empty("Other");
    let find = |i: &&crate::module::Item| i.title == samples::REVERB.name;
    let item = u.app.library.items().iter().find(find).unwrap();
    let open = crate::library::Open::read(item, &mut u.files).unwrap();
    p.insert((GUITAR, 0), open.block());
    u.app.store_preset(5, &p);
    store(&mut u, 0, &[&samples::DRIVE]);
    u.app.engine.now.looper = LooperState::Playing;
    u.app.set_level(GUITAR, -7.0);
    u.wait(10);
    u.app.load_preset(5);
    u.app.service(&mut u.files);
    u.until_loaded();
    let stuck = [0, 1]
        .into_iter()
        .find(|d| u.app.engine.ports[*d].has_transfers());
    let stuck = stuck.unwrap();
    u.app.message = None;
    (u, stuck)
}

#[test]
// TRLC-LINKS: REQ-FW-279, REQ-FW-283
fn a_refused_image_of_a_whole_unit_sound_leaves_the_old_graphs() {
    for d in [0, 1] {
        let mut files = fixture::library();
        let whole = fixture::whole_unit(fixture::module(&samples::PIANO), "Grand");
        files.add(Kind::Module, &whole);
        let mut u = Unit::with(files);
        store(&mut u, 0, &[&samples::DRIVE]);
        let grand = Sample {
            name: "Grand",
            ..samples::PIANO
        };
        u.app.remove_block(0);
        u.add(KEYS, &grand);
        let id = send_image(&mut u, d);
        u.app.report(d, (msg::ACK, &[id, op::RES_END as u32, 7]));
        assert_eq!(u.message(), "Grand could not be loaded");
        let sent = count(&u.wait(100), op::GRAPH_BEGIN);
        assert_eq!(sent, 0, "processor {}", d + 1);
        assert!(u.sounds()[1].is_empty());
    }
}

/// Send DSP `d` the first resource that waits; the tag of its end.
// TRLC-LINKS: REQ-FW-283
fn send_image(u: &mut Unit, d: usize) -> u32 {
    while let Some(m) = u.app.engine.next(d, &mut u.files).cloned() {
        u.app.engine.sent(d);
        if m.op == op::RES_END {
            return m.operands[0];
        }
    }
    panic!("no resource waits");
}

/// One pass in which each DSP takes one message.
// TRLC-LINKS: REQ-FW-286
fn send_one(u: &mut Unit) {
    u.app.service(&mut u.files);
    let e = &mut u.app.engine;
    for d in 0..2 {
        let m = e.next(d, &mut u.files).cloned();
        m.into_iter().for_each(|m| crate::bench::take(e, d, &m));
    }
}

#[test]
// TRLC-LINKS: REQ-FW-286
fn other_work_rests_while_the_dsps_wait_for_their_graphs() {
    let mut u = Unit::new();
    store(&mut u, 0, &[&samples::DRIVE]);
    store(&mut u, 5, &[&samples::REVERB]);
    u.app.load_preset(5);
    assert!((0..5000).any(|_| {
        send_one(&mut u);
        u.app.engine.is_switching()
    }));
    let mut late = u.app.now + 9_999;
    u.app.tick(late);
    assert!(u.app.engine.is_switching());
    late += 1;
    u.app.tick(late);
    assert!(
        !u.app.engine.is_switching(),
        "a stuck DSP does not stop the unit"
    );
}

#[test]
// TRLC-LINKS: REQ-FW-286
fn other_work_goes_on_when_both_graphs_are_sent() {
    let mut u = Unit::new();
    store(&mut u, 0, &[&samples::DRIVE]);
    assert!(!u.app.engine.is_switching());
    u.app.load_preset(0);
    u.wait(10);
    assert!(!u.app.engine.is_switching());
}

#[test]
// TRLC-LINKS: REQ-FW-296
fn the_library_is_not_read_while_a_preset_is_sent() {
    let (mut u, _) = with_a_stuck_dsp();
    u.app.rescan();
    for _ in 0..1000 {
        u.app.service(&mut u.files);
    }
    assert!(u.app.library.is_scanning(), "the preset goes first");
    u.wait(1000);
    assert!(!u.app.library.is_scanning());
    assert_eq!(u.app.preset.name, "Other");
}

#[test]
// TRLC-LINKS: REQ-FW-302
fn reports_of_the_graph_before_are_not_put_down_to_the_new_preset() {
    let mut u = Unit::new();
    store(&mut u, 5, &[&samples::REVERB]);
    store(&mut u, 0, &[&samples::DRIVE]);
    let (dsp, slot) = u.app.engine.now.route.nodes((GUITAR, 0)).unwrap().slots[0];
    let report = |u: &mut Unit| {
        u.app.message = None;
        u.app.report(dsp, (msg::NODE_METERS, &[slot, 0, 0]));
        u.fault((dsp, slot), 1);
        let r = &u.app.readings;
        (r.meters.len(), r.faults.len(), u.message().is_empty())
    };
    u.app.load_preset(5);
    assert_eq!(report(&mut u), (0, 0, true), "its modules are not open yet");
    u.until_loaded();
    assert_eq!(report(&mut u), (0, 0, true), "its graph is not sent yet");
    while u.app.engine.ports[dsp].has_graph() {
        u.app.engine.next(dsp, &mut u.files);
        u.app.engine.sent(dsp);
    }
    assert_eq!(report(&mut u), (0, 0, true), "it does not play yet");
}
