//! Regressions found by the Quint models in formal/engine/ (looper.qnt, tempo.qnt): each test
//! replays the counterexample on the engine and checks the fixed behaviour.
use dsp_tests::eng::{Engine, Host, Sim, BLOCK};
use dsp_tests::proto::*;
use dsp_tests::sig;

/// Absolute steps of the STEP reports taken so far.
fn steps_reported(e: &mut dyn Engine) -> Vec<u32> {
    e.take()
        .into_iter()
        .filter(|m| m[0] == MSG_STEP)
        .map(|m| m[4])
        .collect()
}

/// Runs `blocks` blocks of silence to the main outputs, collecting the steps reported.
fn run_collecting_steps(e: &mut dyn Engine, blocks: usize, all: &mut Vec<u32>) {
    let z = vec![0f32; BLOCK];
    let out = [0, 0, BUF_HW_OUT, BUF_HW_OUT + 1];
    for _ in 0..blocks {
        e.run(out, &z, &z);
        all.extend(steps_reported(e));
    }
}

/// A swing change while playing neither repeats nor skips the current step (tempo.qnt,
/// docs/dsp-protocol.md §7): the step's swing offset is fixed when it starts.
// TRLC-LINKS: REQ-FW-003
#[test]
fn swing_change_neither_repeats_nor_skips_a_step() {
    for (sw0, sw1) in [(0.0f32, 0.5f32), (0.5, 0.0)] {
        for e in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()] {
            let p = vec![vec![100u8; 1]; 16];
            e.send(&[graph_begin(), pattern(0, &p), chain(&[0]), graph_end()]);
            // 120 bpm: a step is 6000 samples; change the swing a quarter step into step 1
            e.send(&[transport(true, [120.0, sw0], Some(0.0))]);
            e.take();
            let mut all = Vec::new();
            run_collecting_steps(e, 7500 / BLOCK, &mut all);
            e.send(&[transport(true, [120.0, sw1], None)]);
            run_collecting_steps(e, 20000 / BLOCK, &mut all);
            let want: Vec<u32> = (0..all.len() as u32).collect();
            assert_eq!(all, want, "swing {sw0} -> {sw1}: steps {all:?}");
            assert!(all.len() >= 4, "steps {all:?}");
        }
    }
}

/// RECORD and PLAY (or STOP, OVERDUB) in one batch record nothing: the looper stays empty
/// instead of looping one stale frame (looper.qnt).
// TRLC-LINKS: REQ-FW-074
#[test]
fn empty_first_take_leaves_the_looper_empty() {
    for second in [3u32, 4, 2] {
        for e in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()] {
            e.send(&[
                graph_begin(),
                node(
                    [1, 8, 0, 0],
                    &[BUF_HW_IN, BUF_HW_IN + 1],
                    &[BUF_HW_OUT, BUF_HW_OUT + 1],
                ),
                param(1, 1, 0.0), // no dry
                graph_end(),
            ]);
            let ids = [BUF_HW_IN, BUF_HW_IN + 1, BUF_HW_OUT, BUF_HW_OUT + 1];
            let z = vec![0.0f32; BLOCK * 10];
            e.run(ids, &z, &z);
            // a loop of 0.7, played, then cleared
            e.send(&[command(1, 1, &[])]);
            e.run(ids, &vec![0.7; 256], &vec![0.7; 256]);
            e.send(&[command(1, 3, &[])]);
            let (l, _) = e.run(ids, &vec![0.0; 256], &vec![0.0; 256]);
            assert_eq!(sig::peak(&l), 0.7, "the loop plays before it is cleared");
            e.send(&[command(1, 6, &[])]);
            e.run(ids, &vec![0.0; 256], &vec![0.0; 256]);
            // RECORD and a second command in one batch: no sample recorded
            e.send(&[command(1, 1, &[]), command(1, second, &[])]);
            let (l, r) = e.run(ids, &vec![0.0; 256], &vec![0.0; 256]);
            let peak = sig::peak(&[l, r].concat());
            assert!(peak < 1e-6, "command {second}: stale frame plays ({peak})");
        }
    }
}

/// States of the LOOPER reports taken so far.
fn looper_states(e: &mut dyn Engine) -> Vec<u32> {
    e.take()
        .into_iter()
        .filter(|m| m[0] == MSG_LOOPER)
        .map(|m| m[2])
        .collect()
}

/// An overdub asked for during an undo sweep while stopped starts when the sweep ends, and no
/// overdub waits on after it: STOP, UNDO, RECORD, RECORD, UNDO ends playing, with no overdub
/// nobody asked for (model/behavior.yml SM-FW-LOOPER, INV-LOOP-PENDING-DURING-UNDO).
// TRLC-LINKS: REQ-FW-074, REQ-FW-075
#[test]
fn no_overdub_is_left_waiting_after_an_undo_sweep_while_stopped() {
    for e in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()] {
        e.send(&[
            graph_begin(),
            node(
                [1, 8, 0, 0],
                &[BUF_HW_IN, BUF_HW_IN + 1],
                &[BUF_HW_OUT, BUF_HW_OUT + 1],
            ),
            param(1, 1, 0.0), // no dry
            graph_end(),
        ]);
        let ids = [BUF_HW_IN, BUF_HW_IN + 1, BUF_HW_OUT, BUF_HW_OUT + 1];
        let z = vec![0.0f32; BLOCK * 10];
        e.run(ids, &z, &z);
        // a 1024-frame take, then an overdub over all of it (the layer the undo sweeps)
        e.send(&[command(1, 1, &[])]);
        e.run(ids, &vec![0.5; 1024], &vec![0.5; 1024]);
        e.send(&[command(1, 2, &[])]);
        e.run(ids, &vec![0.25; 1024], &vec![0.25; 1024]);
        // STOP; UNDO and RECORD in one batch: the overdub waits for the sweep
        e.send(&[command(1, 4, &[])]);
        e.send(&[command(1, 5, &[]), command(1, 1, &[])]);
        e.take();
        e.run(ids, &vec![0.0; 1024], &vec![0.0; 1024]);
        let s = looper_states(e);
        assert_eq!(
            s.last(),
            Some(&3),
            "the waiting overdub starts after the sweep: {s:?}"
        );
        // RECORD while overdubbing changes nothing; UNDO undoes that overdub and plays on
        e.send(&[command(1, 1, &[])]);
        e.run(ids, &vec![0.0; 512], &vec![0.0; 512]);
        e.take();
        e.send(&[command(1, 5, &[])]);
        e.run(ids, &vec![0.0; 2048], &vec![0.0; 2048]);
        let s = looper_states(e);
        assert!(
            !s.contains(&3),
            "an overdub nobody asked for started: {s:?}"
        );
        assert_eq!(s.last(), Some(&2), "{s:?}");
    }
}
