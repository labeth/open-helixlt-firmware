// ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
//! The sounds of the library that are written in C, on the engine: what they take is what their files name.

use dsp_tests::eng::{Engine, Sim};
use dsp_tests::proto::*;
use dsp_tests::snd;
use soundpack::dspx::Image;
use soundpack::limits;
use soundpack::module::PF_MODEL;

/// Words of internal memory that are free.
// TRLC-LINKS: REQ-FW-217
fn free(e: &mut Sim) -> u32 {
    const MEM_INT: u32 = 0;
    e.call("_mem_region_words", &[MEM_INT]).0
}

/// The status of one more node of module 1 in the graph that is being built.
// TRLC-LINKS: REQ-FW-217
fn add(e: &mut Sim, slot: u32, i: &Image) -> u32 {
    let mut a = vec![T_MODULE + 1, 0, 0, i.n_in, i.n_out];
    a.extend((0..i.n_in).map(|_| BUF_HW_IN));
    a.extend((0..i.n_out).map(|k| BUF_GENERAL + k));
    e.ask([OP_NODE_ADD, slot], &a)
}

/// What is wrong with the memory of a part of a sound. The first node takes its state and the module's data; as many
/// nodes as the sum of unit and studio allows, `most` at the most, all find room.
// TRLC-LINKS: REQ-FW-217
fn wrong_memory(i: &Image, most: u32) -> Option<String> {
    let mut e = Sim::new();
    e.send(&resource(1, RES_MODULE, &snd::words(i)));
    e.send(&[graph_begin()]);
    let before = free(&mut e);
    let first = add(&mut e, 1, i);
    let taken = before - free(&mut e);
    let data = i.data.len() as u32 + i.bss;
    let named = i.state_int.next_multiple_of(2) + data.next_multiple_of(2);
    let allowed = ((limits::INTERNAL_WORDS - data) / i.state_int).min(most);
    let refused = (2..=allowed).find(|&slot| add(&mut e, slot, i) != ST_OK);
    let told =
        format!("status {first}, {taken} words of {named}, refused {refused:?} of {allowed}");
    ((first, taken, refused) != (ST_OK, named, None)).then_some(told)
}

/// A sound that takes more than its file names is offered where the DSP then refuses it (REQ-SND-436). The sum of unit
/// and studio counts neural models beside the words: a DSP plays `MODEL_NODES` of them.
// TRLC-LINKS: REQ-FW-217
#[test]
fn each_c_sound_takes_the_memory_its_file_names() {
    let files = snd::library();
    assert!(files.len() >= 10, "{files:?}");
    let wrong = files.iter().flat_map(|file| {
        let sound = snd::of_library(file);
        let model = sound.params.iter().any(|p| p.flags & PF_MODEL != 0);
        let most = if model { limits::MODEL_NODES } else { 8 };
        let parts = sound.parts();
        let wrong: Vec<_> = parts.filter_map(|i| wrong_memory(i, most)).collect();
        wrong
            .into_iter()
            .map(|w| format!("{}: {w}", file.display()))
    });
    assert_eq!(wrong.collect::<Vec<_>>(), [""; 0]);
}
