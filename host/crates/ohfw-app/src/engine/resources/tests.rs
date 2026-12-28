// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
use super::super::want::tests::wants;
use super::*;
use crate::fixture::MemFiles;

// TRLC-LINKS: REQ-FW-260
fn drain(p: &mut Port, files: &mut MemFiles) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(m) = p.front(files, false) {
        out.push(m.op);
        let tag = m.operands[0];
        p.pop();
        if tag & TAG_PIECE != 0 {
            p.arrived(tag, true);
        }
    }
    out
}

/// Send a graph with `w` and let it play.
// TRLC-LINKS: REQ-FW-260
fn play(p: &mut Port, w: &[Want], files: &mut MemFiles) -> Vec<u8> {
    p.provide(w);
    p.send(Msg::new(op::GRAPH_END, &[]));
    let m = drain(p, files);
    p.settled();
    m
}

#[test]
// TRLC-LINKS: REQ-FW-476
fn a_value_that_is_no_finite_number_is_not_sent() {
    let mut files = MemFiles::default();
    let one = 1f32.to_bits();
    // an operation, its operands, and which of them are floats
    let all: [(u8, &[u32], &[usize]); 7] = [
        (op::PARAM_SET, &[3, one, one], &[1, 2]),
        (op::NOTE_ON, &[0, 60, one], &[2]),
        (op::CONTROL, &[0, 1, one], &[2]),
        (op::PITCHBEND, &[0, one], &[1]),
        (op::TRANSPORT, &[1, one, one, one], &[1, 2, 3]),
        (op::METER_SUB, &[one, 0], &[0]),
        (op::LOAD_SUB, &[one], &[0]),
    ];
    for (op, words, floats) in all {
        let mut p = Port::default();
        p.send(Msg::new(op, words));
        assert_eq!(drain(&mut p, &mut files), [op]);
        for (at, x) in floats
            .iter()
            .flat_map(|at| [f32::NAN, f32::INFINITY, f32::NEG_INFINITY].map(|x| (*at, x)))
        {
            let mut bad = words.to_vec();
            bad[at] = x.to_bits();
            p.send(Msg::new(op, &bad));
            p.send_live(Msg::new(op, &bad));
            assert!(drain(&mut p, &mut files).is_empty(), "{op:#x} {at}: {x}");
        }
        assert_eq!(p.dropped as usize, 6 * floats.len());
    }
    // words that are no floats go as they are
    let mut p = Port::default();
    p.send(Msg::new(op::PATTERN_SET, &[u32::MAX; 4]));
    assert_eq!(drain(&mut p, &mut files), [op::PATTERN_SET]);
}

#[test]
// TRLC-LINKS: REQ-FW-260
fn an_item_is_sent_once() {
    let mut files = MemFiles::default();
    let w = wants(&mut files, 2, 10);
    let mut p = Port::default();
    let whole = [op::RES_BEGIN, op::RES_DATA, op::RES_END, op::GRAPH_END];
    assert_eq!(play(&mut p, &w[..1], &mut files), whole);
    assert_eq!(play(&mut p, &w, &mut files), whole);
    assert_eq!(play(&mut p, &w, &mut files), [op::GRAPH_END]);
}

#[test]
// TRLC-LINKS: REQ-FW-260
fn a_bank_is_emptied_only_when_nothing_plays_from_it() {
    let mut files = MemFiles::default();
    let w = wants(&mut files, 60, 1);
    let mut p = Port::default();
    play(&mut p, &w[..20], &mut files);
    assert_eq!(p.provide(&w[20..40])[0].1, 33, "the other bank");
    p.send(Msg::new(op::GRAPH_END, &[]));
    drain(&mut p, &mut files);
    p.provide(&w[40..]);
    assert_eq!(
        p.front(&mut files, false),
        None,
        "the first graph may still play"
    );
    p.settled();
    let m = drain(&mut p, &mut files);
    let freed = m.iter().take_while(|o| **o == op::RES_FREE).count();
    assert_eq!((freed, m[20]), (20, op::RES_BEGIN));
}

#[test]
// TRLC-LINKS: REQ-FW-260
fn a_newer_graph_replaces_one_that_waits() {
    let mut files = MemFiles::default();
    let w = wants(&mut files, 1, 10);
    let mut p = Port::default();
    p.provide(&w);
    p.send(Msg::new(op::GRAPH_BEGIN, &[]));
    let want = [op::RES_BEGIN, op::RES_DATA, op::RES_END, op::GRAPH_END];
    assert_eq!(play(&mut p, &w, &mut files), want);
}

#[test]
// TRLC-LINKS: REQ-FW-264
fn a_right_guess_leaves_nothing_to_load() {
    let mut files = MemFiles::default();
    let w = wants(&mut files, 4, 10);
    let mut p = Port::default();
    play(&mut p, &w[..2], &mut files);
    p.provide_ahead(&w[2..]);
    assert!(p.is_idle(), "loading ahead does not count as work");
    assert_eq!(drain(&mut p, &mut files).len(), 6);
    assert_eq!(play(&mut p, &w[2..], &mut files), [op::GRAPH_END]);
    // and back again: the first bank still has its items
    assert_eq!(play(&mut p, &w[..2], &mut files), [op::GRAPH_END]);
}

#[test]
// TRLC-LINKS: REQ-FW-264
fn a_wrong_guess_is_given_up() {
    let mut files = MemFiles::default();
    let w = wants(&mut files, 5, 500);
    let mut p = Port::default();
    play(&mut p, &w[..1], &mut files);
    p.provide_ahead(&w[1..3]);
    p.front(&mut files, false);
    p.pop();
    // the player stays with the first bank: nothing of the guess is sent any more
    let m = play(&mut p, &w[..1], &mut files);
    assert_eq!(m, [op::GRAPH_END]);
    // and what was given up is loaded whole when it is wanted after all
    let m = play(&mut p, &w[1..3], &mut files);
    assert_eq!(m.iter().filter(|o| **o == op::RES_BEGIN).count(), 2);
}

#[test]
// TRLC-LINKS: REQ-FW-263
fn too_much_data_is_refused() {
    let mut files = MemFiles::default();
    assert!(check(&wants(&mut files, 32, 1)).is_ok());
    assert!(check(&wants(&mut files, 33, 1)).is_err());
    assert!(check(&wants(&mut files, 3, 200_000)).is_err());
    assert!(check(&wants(&mut files, 2, BANK_WORDS / 2)).is_ok());
    // the DSP rounds up: two odd ones of this sum do not fit
    let mut odd = wants(&mut files, 3, BANK_WORDS / 2 - 1);
    odd[2].words = 1;
    assert!(check(&odd[..2]).is_ok() && check(&odd).is_err());
}

#[test]
// TRLC-LINKS: REQ-FW-264, REQ-FW-260
fn a_wrong_guess_does_not_delay_the_preset_that_is_chosen() {
    let mut files = MemFiles::default();
    let w = wants(&mut files, 4, 500);
    let mut p = Port::default();
    // a playing preset that leaves no room beside it, so that the next one goes where the guess is
    let mut full = wants(&mut files, 5, BANK_WORDS)[4..].to_vec();
    full[0].words = BANK_WORDS;
    play(&mut p, &full, &mut files);
    p.provide_ahead(&w[..3]);
    p.front(&mut files, false);
    p.pop();
    let m = play(&mut p, &w[2..], &mut files);
    let whole = [
        op::RES_BEGIN,
        op::RES_DATA,
        op::RES_DATA,
        op::RES_DATA,
        op::RES_END,
    ];
    let end = [op::GRAPH_END];
    assert_eq!(
        m,
        [&whole[..], &whole[..], &end[..]].concat(),
        "the wanted two only"
    );
    // the rest of the guess is not taken for loaded
    let m = play(&mut p, &w[..2], &mut files);
    assert_eq!(m.iter().filter(|o| **o == op::RES_BEGIN).count(), 2);
}

#[test]
// TRLC-LINKS: REQ-FW-264, REQ-FW-260
fn a_bank_that_was_to_be_emptied_ahead_is_emptied_for_the_chosen_preset() {
    let mut files = MemFiles::default();
    let w = wants(&mut files, 60, 1);
    let mut p = Port::default();
    play(&mut p, &w[..20], &mut files);
    play(&mut p, &w[20..40], &mut files);
    p.provide_ahead(&w[40..]);
    let m = play(&mut p, &w[40..], &mut files);
    let freed = m.iter().take_while(|o| **o == op::RES_FREE).count();
    assert_eq!((freed, m[20]), (20, op::RES_BEGIN));
}

/// A room of three seconds is 144000 words; a bank has space for three.
#[test]
// TRLC-LINKS: REQ-FW-294, REQ-FW-264
fn presets_with_long_rooms_play_whatever_the_banks_hold() {
    let mut files = MemFiles::default();
    let w = wants(&mut files, 9, 144_000);
    let mut p = Port::default();
    let begins = |m: Vec<u8>| m.iter().filter(|o| **o == op::RES_BEGIN).count();
    // one room each: the next one is there before it is wanted
    play(&mut p, &w[..1], &mut files);
    p.provide_ahead(&w[1..2]);
    assert_eq!(begins(drain(&mut p, &mut files)), 1);
    assert_eq!(play(&mut p, &w[1..2], &mut files), [op::GRAPH_END]);
    // three each fill a bank: every preset finds a place, loaded ahead or not
    for (preset, ahead) in [(0..3, 3..6), (6..9, 0..3), (3..6, 6..9)] {
        assert!(check(&w[preset.clone()]).is_ok());
        play(&mut p, &w[preset.clone()], &mut files);
        let here = &p.banks[p.playing];
        assert_eq!(here.lacks(&w[preset]), Some(0));
        assert!(here.0.iter().map(|k| k.words).sum::<u32>() <= BANK_WORDS);
        p.provide_ahead(&w[ahead]);
        p.front(&mut files, false);
    }
}

#[test]
// TRLC-LINKS: REQ-FW-010
fn a_flood_of_notes_is_bounded() {
    let mut p = Port::default();
    for _ in 0..MAX_WAITING + 5 {
        p.send_live(Msg::new(op::NOTE_ON, &[1, 60, 0]));
    }
    assert_eq!((p.queue.len(), p.dropped), (MAX_WAITING, 5));
}

#[test]
// TRLC-LINKS: REQ-FW-287
fn a_long_item_waits_for_the_dsp_and_notes_do_not() {
    let mut files = MemFiles::default();
    let w = wants(&mut files, 1, 100 * CHUNK);
    let mut p = Port::default();
    p.provide_ahead(&w);
    let mut sent = |p: &mut Port| {
        let mut ops = Vec::new();
        while let Some(m) = p.front(&mut files, false) {
            ops.push((m.op, m.operands[0]));
            p.pop();
        }
        ops
    };
    let first = sent(&mut p);
    assert_eq!(first.len(), 65, "the begin and 64 pieces");
    let asks = first.iter().filter(|m| m.1 & TAG_PIECE != 0);
    let tag = TAG_ACK | TAG_RES | TAG_PIECE | 33;
    assert!(asks.clone().all(|m| m.1 == tag) && asks.count() == 2);
    p.send_live(Msg::new(op::NOTE_ON, &[60]));
    assert_eq!(sent(&mut p), [(op::NOTE_ON, 0)]);
    p.arrived(tag & 0xFFFF, true);
    assert_eq!(sent(&mut p).len(), 32);
    p.arrived(tag & 0xFFFF, false);
    assert_eq!(sent(&mut p).last().unwrap().0, op::RES_END);
}

#[test]
// TRLC-LINKS: REQ-FW-284, REQ-FW-287
fn answers_that_never_came_do_not_hold_up_the_next_preset() {
    let mut files = MemFiles::default();
    let w = wants(&mut files, 2, 100 * CHUNK);
    let mut p = Port::default();
    p.provide(&w[..1]);
    while p.front(&mut files, false).is_some() {
        p.pop();
    }
    assert!(p.has_transfers(), "it waits for an answer");
    p.abandon();
    p.provide(&w[1..]);
    assert_eq!(drain(&mut p, &mut files).last(), Some(&op::RES_END));
}

/// Send a graph with `w`, whose end the link does not take yet.
// TRLC-LINKS: REQ-FW-260
fn stop_before_the_end(p: &mut Port, w: &[Want], files: &mut MemFiles) {
    p.provide(w);
    p.send(Msg::new(op::GRAPH_END, &[]));
    while p.front(files, false).unwrap().op != op::GRAPH_END {
        p.pop();
    }
    (33..33 + w.len() as u32).for_each(|id| p.arrived(id, true));
}

#[test]
// TRLC-LINKS: REQ-FW-260
fn nothing_is_freed_that_a_graph_on_its_way_plays_from() {
    let mut files = MemFiles::default();
    let w = wants(&mut files, 60, 1);
    let mut p = Port::default();
    play(&mut p, &w[..20], &mut files);
    stop_before_the_end(&mut p, &w[20..40], &mut files);
    // its items are those from 33 on: the first bank is the one to empty
    assert_eq!(p.provide(&w[40..])[0].1, 1);
    p.pop();
    p.settled();
    let freed: Vec<u32> = (0..20)
        .map(|_| {
            let m = p.front(&mut files, false).unwrap().clone();
            p.pop();
            m.operands[1]
        })
        .collect();
    assert_eq!(freed, (1..=20).collect::<Vec<u32>>());
}

#[test]
// TRLC-LINKS: REQ-FW-260, REQ-FW-284
fn a_graph_that_is_given_up_too_late_still_plays() {
    let mut files = MemFiles::default();
    let w = wants(&mut files, 60, 1);
    let mut p = Port::default();
    play(&mut p, &w[..20], &mut files);
    stop_before_the_end(&mut p, &w[20..40], &mut files);
    p.abandon();
    drain(&mut p, &mut files);
    p.settled();
    assert_eq!(p.provide(&w[20..40])[0].1, 33);
    assert!(p.is_quiet(), "all of it is there");
    assert_eq!(p.provide(&w[40..])[0].1, 1);
}

#[test]
// TRLC-LINKS: REQ-FW-406, REQ-FW-260
fn a_bank_is_emptied_only_when_the_last_of_two_graphs_plays() {
    let mut files = MemFiles::default();
    let w = wants(&mut files, 60, 1);
    let mut p = Port::default();
    play(&mut p, &w[..20], &mut files);
    for _ in 0..2 {
        p.provide(&w[20..40]);
        p.send(Msg::new(op::GRAPH_END, &[]));
        drain(&mut p, &mut files);
    }
    p.provide(&w[40..]);
    p.settled();
    assert_eq!(
        p.front(&mut files, false),
        None,
        "one graph is still to come"
    );
    p.settled();
    assert_eq!(drain(&mut p, &mut files)[0], op::RES_FREE);
}

#[test]
// TRLC-LINKS: REQ-FW-406, REQ-FW-337
fn a_refusal_of_the_graph_before_does_not_count_for_the_last_one() {
    let mut files = MemFiles::default();
    let mut p = Port::default();
    for _ in 0..2 {
        p.send(Msg::new(op::GRAPH_END, &[]));
    }
    drain(&mut p, &mut files);
    p.refused();
    assert!(p.is_settling() && !p.plays_the_last());
    p.settled();
    assert!(p.plays_the_last(), "nothing more comes of the refused one");
    p.send(Msg::new(op::GRAPH_END, &[]));
    drain(&mut p, &mut files);
    p.refused();
    assert!(!p.is_settling() && !p.plays_the_last(), "nothing plays");
}

#[test]
// TRLC-LINKS: REQ-FW-401, REQ-FW-455
fn what_is_for_a_single_node_goes_to_the_graph_that_plays() {
    let mut p = Port::default();
    p.send_live(Msg::param(3, (0, 0.0), 20.0));
    p.send_live(Msg::new(op::ALL_NOTES_OFF, &[1]));
    p.provide(&[]);
    p.send(Msg::new(op::GRAPH_BEGIN, &[]));
    p.send(Msg::param(3, (0, 1.0), 0.0));
    // another preset is chosen: what was for the nodes of the graph that waits is void
    p.provide(&[]);
    p.send(Msg::new(op::GRAPH_BEGIN, &[]));
    let sent = drain(&mut p, &mut MemFiles::default());
    assert_eq!(sent, [op::PARAM_SET, op::ALL_NOTES_OFF, op::GRAPH_BEGIN]);
}
