// ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
//! What files and modules from strangers must not do to the engine (docs/memory-safety.md): faults
//! found by reading, by sir-bounds and by the fuzzer, and the loader against the reader of the
//! computer (soundpack), which must agree about every image.

use dsp_tests::eng::{Engine, Host, Sim, BLOCK};
use dsp_tests::host::{mod_sum, proto_check_step, proto_rx};
use dsp_tests::proto::*;
use dsp_tests::snd;
use soundpack::dspx::{import_names, Base, Image, HEADER_WORDS};

const IN: u32 = BUF_HW_IN;
const G: u32 = BUF_GENERAL;

/// Three relays (tests module `relay`) of the part that events go to, with the outputs G, G+1, G+2.
// TRLC-LINKS: REQ-FW-210
fn relays() -> Sim {
    let mut e = Sim::new();
    e.send(&snd::load(1, "relay"));
    e.send(&[msg(OP_MIDI_ROUTE, NONE, &[PART_SYNTH, 1]), graph_begin()]);
    for slot in 0..3 {
        e.send(&[node(
            [slot, T_MODULE + 1, PART_SYNTH, 0],
            &[IN],
            &[G + slot],
        )]);
    }
    e.send(&[graph_end()]);
    e.run([0; 4], &[0.0; BLOCK * 8], &[]);
    e.take();
    e
}

/// An event sent outside process() has no sender: nobody gets it. The place of the node that ran last
/// would name one that is gone.
// TRLC-LINKS: REQ-FW-210, REQ-FW-211, REQ-FW-212
#[test]
fn events_and_meters_outside_a_block_are_dropped() {
    let mut e = relays();
    let alone = node([0, T_MODULE + 1, PART_SYNTH, 0], &[IN], &[G]);
    e.send(&[graph_begin()]); // (the fade-out begins)
    e.run([0; 4], &[0.0; BLOCK * 8], &[]);
    e.send(&[graph_begin(), alone, graph_end()]);
    e.run([0; 4], &[0.0; BLOCK * 8], &[]);
    e.take();
    e.send(&[msg(OP_COMMAND, 0, &[1])]);
    let got = e.run_v(80, &[], &[G]);
    assert_eq!((got[0][0], got[0][BLOCK * 79]), (1.0, 1.0));
    let sent = |m: &Vec<u32>| m[0] == MSG_NODE_EVENT || m[0] == MSG_NODE_METERS;
    assert_eq!(e.take().into_iter().filter(sent).count(), 0);
}

/// Meters sent outside process() change nothing: they would be written behind the last node, into the rest of the state.
// TRLC-LINKS: REQ-FW-212
#[test]
fn meters_outside_a_block_are_written_nowhere() {
    let mut e = Sim::new();
    let (values, _) = e.global("_g_buf", 1);
    let (start, _) = e.global("_g_eng", 1);
    let words = (values - start) as usize; // all of it: the buffers come after it
    let engine = |e: &mut Sim| e.global("_g_eng", words).1;
    assert!(words > 6000);
    let before = engine(&mut e);
    e.call("_mod_meters", &[values, 1]);
    assert_eq!(engine(&mut e), before);
}

/// A size that wraps when it is rounded up is no size 0. (A word is one unit of size on the SHARC
/// only, so the build host cannot show it.)
// TRLC-LINKS: REQ-FW-122
#[test]
fn a_size_near_the_end_of_a_word_is_refused() {
    let mut e = Sim::new();
    let mut refused = |function: &str, size: u32| {
        let got = [0, 1, 2].map(|region| e.call(function, &[size, region]).0);
        assert_eq!(got, [0; 3], "{function}({size:#x})");
    };
    for size in [u32::MAX, u32::MAX - 1, 1 << 31] {
        refused("_mem_alloc", size);
        refused("_mem_alloc_raw", size);
    }
}

/// Memory goes out in pairs of words, so the last word of an odd region belongs to nobody.
// TRLC-LINKS: REQ-FW-122
#[test]
fn an_odd_region_ends_before_its_last_word() {
    let mut e = Sim::new();
    let (memory, _) = e.global("_g_buf", 1);
    for function in ["_mem_alloc", "_mem_alloc_raw"] {
        let mut got = |size: u32| {
            e.call("_mem_set_loop", &[memory, 5]);
            e.call(function, &[size, 2]).0
        };
        assert_eq!([4, 5].map(&mut got), [memory, 0], "{function}");
    }
}

// ---- resources that arrive among each other ----

/// Words of a bank of resource memory.
const BANK_WORDS: u32 = 0x8_0000;

// TRLC-LINKS: REQ-FW-209
fn begin(id: u32, kind: u32, words: u32) -> Vec<u32> {
    msg(OP_RES_BEGIN, NONE, &[id, kind, words])
}

// TRLC-LINKS: REQ-FW-209
fn data(id: u32, offset: usize, words: &[u32]) -> Vec<u32> {
    msg(OP_RES_DATA, NONE, &[&[id, offset as u32], words].concat())
}

/// The words of a module in two parts. Its checksum is that of the first part, which is right in itself; the
/// second is a relocation that writes 2^28 words behind the module's data.
// TRLC-LINKS: REQ-FW-201
fn forged() -> [Vec<u32>; 2] {
    let mut image = snd::image("shape");
    image.imports.clear(); // so that the relocations come last
    image.relocs.retain(|r| !matches!(r.base, Base::Import(_)));
    let mut first = snd::words(&image);
    first[2] += 2; // words
    first[7] += 1; // relocations
    snd::seal(&mut first);
    [first, vec![0x0101_0000, 1 << 28]]
}

/// The two parts as messages for the resource `id`, after the message that begins it.
// TRLC-LINKS: REQ-FW-201, REQ-FW-209
fn forged_messages(id: u32) -> [Vec<u32>; 3] {
    let [first, last] = forged();
    let words = (first.len() + last.len()) as u32;
    let begins = begin(id, RES_MODULE, words);
    [begins, data(id, 0, &first), data(id, first.len(), &last)]
}

/// Whether the module `id` can be a node: its image is relocated then.
// TRLC-LINKS: REQ-FW-202
fn loads(e: &mut Sim, id: u32) -> bool {
    e.send(&[graph_begin()]);
    let status = e.ask([OP_NODE_ADD, 0], &[T_MODULE + id, 0, 0, 1, 1, IN, G]);
    assert!([ST_OK, ST_BAD_TYPE].contains(&status), "{status}");
    status == ST_OK
}

/// A resource without words would have the address of the next one, in its bank or at the start of the
/// other: its end must not stand for the end of a module that still arrives.
// TRLC-LINKS: REQ-FW-201, REQ-FW-209
#[test]
fn an_empty_resource_ends_no_module() {
    for (before, module) in [(2, 2), (BANK_WORDS, 33)] {
        let mut e = Sim::new();
        let [begins, first, last] = forged_messages(module);
        e.send(&[
            begin(3, RES_IR, before),
            begin(1, RES_MODULE, 0),
            begins,
            first,
            msg(OP_RES_END, NONE, &[1]),
            last,
        ]);
        assert!(!loads(&mut e, 1), "module {module}");
    }
}

/// The same end while not even the header has come: the place of the class is not read from it.
// TRLC-LINKS: REQ-FW-201, REQ-FW-209
#[test]
fn a_header_that_has_not_come_is_not_read() {
    let mut e = Sim::new();
    let start = [0, 0, 0, 0, 0, 0, 0, 0, 0, 1 << 31];
    e.send(&[
        begin(1, RES_MODULE, 0),
        begin(2, RES_MODULE, 38),
        data(2, 0, &start),
    ]);
    assert_eq!(e.ask([OP_RES_END, NONE], &[1]), ST_BAD_ARG);
}

/// Words for an empty resource must not take back those of the module that wait for the check.
// TRLC-LINKS: REQ-FW-201, REQ-FW-209
#[test]
fn no_words_of_an_empty_resource_spare_a_module_the_check() {
    let mut e = Host::new();
    let [begins, first, last] = forged_messages(2);
    e.send(&[begin(1, RES_MODULE, 0), begins, first]);
    e.take();
    // no step of the check between these
    let end = msg_tag([OP_RES_END, NONE, TAG_ACK | 2], &[2]);
    for m in [last, data(1, 0, &[]), end] {
        // SAFETY: `m` has as many words as the call says, and `e` holds the engine.
        assert_ne!(unsafe { proto_rx(m.as_ptr(), m.len() as u32) }, 0);
    }
    // SAFETY: `e` holds the engine.
    while unsafe { proto_check_step() } != 0 {}
    let answers = e.take();
    assert_eq!(answers.last().unwrap()[2..], [2, OP_RES_END, ST_BAD_MODULE]);
}

/// The host sends no resource without words, and the engine takes none.
// TRLC-LINKS: REQ-FW-209
#[test]
fn a_resource_without_words_is_refused() {
    for e in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()] {
        for kind in [RES_IR, RES_MODEL, RES_MODULE] {
            assert_eq!(e.ask([OP_RES_BEGIN, NONE], &[1, kind, 0]), ST_BAD_ARG);
        }
    }
}

/// The check of a module belongs to its number, whatever is asked about another one, and does not end well
/// before the last word.
// TRLC-LINKS: REQ-FW-201
#[test]
fn the_check_belongs_to_one_resource() {
    let mut e = Sim::new();
    let [begins, first, _] = forged_messages(1);
    e.send(&[begins, first]);
    assert_eq!(e.call("_mod_check_end", &[1]).0, 0, "words are missing");
    let mut whole = snd::load(1, "shape");
    whole.pop();
    e.send(&whole);
    e.call("_mod_check_words", &[2, 1 << 16]);
    e.call("_mod_check_forget", &[2]);
    assert_eq!(e.call("_mod_check_end", &[2]).0, 0, "another resource");
    assert_eq!(e.ask([OP_RES_END, NONE], &[1]), ST_OK);
}

/// A module of which few words have come is checked no further than these, however many come for another one.
// TRLC-LINKS: REQ-FW-201, REQ-FW-209
#[test]
fn the_words_of_another_module_do_not_count_for_the_one_that_is_checked() {
    let mut e = Sim::new();
    let words = snd::words(&snd::image("shape"));
    let (some, rest) = words.split_at(16);
    let begins = |id| begin(id, RES_MODULE, words.len() as u32);
    e.send(&[begins(1), begins(2), data(2, 0, some), data(1, 0, &words)]);
    e.send(&[data(2, some.len(), rest)]);
    assert_eq!(e.ask([OP_RES_END, NONE], &[2]), ST_OK);
}

// ---- the loader against the reader of the computer ----

/// xorshift32: the same changes in every run.
struct Random(u32);

impl Random {
    // TRLC-LINKS: REQ-FW-201
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as usize % n
    }

    /// A number near a limit of the format, a small one or any.
    // TRLC-LINKS: REQ-FW-201
    fn number(&mut self) -> u32 {
        const EDGES: [u32; 12] = [
            0,
            12,
            40,
            256,
            0x4000,
            0x7000,
            0x1_0000,
            0x10_0000,
            0x5555_5556,
            0x8000_0000,
            0x0111_0000,
            0x0620_0000,
        ];
        match self.below(3) {
            0 => EDGES[self.below(EDGES.len())]
                .wrapping_add(self.below(3) as u32)
                .wrapping_sub(1),
            1 => self.below(300) as u32,
            _ => (self.below(1 << 16) << 16 | self.below(1 << 16)) as u32,
        }
    }

    /// One to three words of the header, the class, the relocations or the imports are other ones.
    // TRLC-LINKS: REQ-FW-201
    fn damage(&mut self, w: &mut [u32]) {
        let data = HEADER_WORDS + (3 * w[4] as usize).div_ceil(2);
        let relocs = data + w[5] as usize;
        let parts = [4..HEADER_WORDS, data..data + 40, relocs..w.len()];
        for _ in 0..=self.below(3) {
            let part = parts[self.below(3)].clone();
            let at = (part.start + self.below(part.len())).min(w.len() - 1);
            let number = self.number();
            w[at] = match self.below(3) {
                0 => w[at].wrapping_add(self.below(5) as u32).wrapping_sub(2),
                1 => w[at] ^ 1 << self.below(32),
                _ => number,
            };
        }
    }
}

/// The build host has room for more imports than the engine offers: those ids say nothing.
// TRLC-LINKS: REQ-FW-201
fn only_the_host_knows(w: &[u32]) -> bool {
    let imports = &w[w.len().saturating_sub(w[8] as usize)..];
    let known = import_names().count() as u32;
    imports.iter().any(|id| (known..256).contains(id))
}

/// The loader and soundpack agree about 20 000 damaged images with right checksums, and both take some.
// TRLC-LINKS: REQ-FW-201
#[test]
fn the_loader_and_the_reader_agree() {
    let good = snd::words(&snd::image("shape"));
    let (mut e, mut random, mut taken) = (Host::new(), Random(0x5EED), 0);
    for round in 0..20_000 {
        let mut w = good.clone();
        random.damage(&mut w);
        snd::seal(&mut w);
        if only_the_host_knows(&w) {
            continue;
        }
        let bytes: Vec<u8> = w.iter().flat_map(|x| x.to_le_bytes()).collect();
        let reader = Image::parse(&bytes);
        let mut messages = resource(1, RES_MODULE, &w);
        messages.pop();
        e.send(&messages);
        let loader = e.ask([OP_RES_END, NONE], &[1]);
        assert_eq!(loader == ST_OK, reader.is_ok(), "round {round}: {reader:?}");
        taken += u32::from(loader == ST_OK);
    }
    assert!((500..15_000).contains(&taken), "{taken} taken");
}

/// Sends one message and plays 20 blocks of a constant.
// TRLC-LINKS: REQ-FW-055
fn play(e: &mut Sim, y: &mut Vec<f32>, m: Vec<u32>) {
    e.send(&[m]);
    y.extend(e.run([IN, 0, BUF_HW_OUT, 0], &[0.25; BLOCK * 20], &[]).0);
}

/// What `modules/spoils.c` plays, and how the engine answers, when it has written over its class in way
/// `spoil` (0: not at all) while its graph is built: a second node of it, with another sound's state behind,
/// a ramp, a tempo, bypasses, a note, a reset and a control that it has not. Last, whether what it wrote is
/// still there.
// TRLC-LINKS: REQ-FW-055, REQ-FW-001
fn played(spoil: u32) -> (Vec<f32>, [u32; 6], f32) {
    let mut e = Sim::new();
    e.send(&snd::load(1, "spoils"));
    e.send(&snd::load(2, "spoils"));
    let add = |e: &mut Sim, slot: u32, id: u32| {
        let added = [T_MODULE + id, 0, NF_ADD, 1, 1, IN, BUF_HW_OUT];
        e.ask([OP_NODE_ADD, slot], &added)
    };
    e.send(&[graph_begin()]);
    let first = add(&mut e, 3, 1);
    let spoilt = e.ask([OP_PARAM_SET, 3], &[0, (spoil as f32).to_bits(), 0]);
    let [second, other] = [(4, 1), (5, 2)].map(|(slot, id)| add(&mut e, slot, id));
    e.send(&[graph_end()]);
    e.run([0; 4], &[0.0; BLOCK * 8], &[]);
    let mut y = Vec::new();
    for m in [
        param_ramp(3, 1, [4.0, 5.0]),
        transport(true, [90.0, 0.0], None),
        bypass(3, BYP_TRAILS),
        bypass(3, BYP_ACTIVE),
        note_on(0, 60, 0.5),
        msg(OP_NODE_RESET, 3, &[]),
    ] {
        play(&mut e, &mut y, m);
    }
    play(&mut e, &mut y, param_ramp(4, 1, [2.0, 5.0]));
    play(&mut e, &mut y, transport(true, [80.0, 0.0], None));
    play(&mut e, &mut y, bypass(3, BYP_BYPASS));
    let [has, has_not] = [1, 39].map(|idx| e.ask([OP_PARAM_SET, 4], &[idx, 0, 0]));
    e.send(&[param(4, 0, 50.0)]);
    // of silence nothing else is heard once the echoes are over
    let silence = [0.0; BLOCK * 20];
    let shown = e.run([IN, 0, BUF_HW_OUT, 0], &silence, &[]).0;
    (
        y,
        [first, spoilt, second, other, has, has_not],
        shown[shown.len() - 1],
    )
}

/// The class of a sound lies in its own memory. A sound that writes over it there changes nothing for the
/// engine, which goes by the copy that it made when the module was loaded: not for itself, not for a second
/// node of the sound, not for its neighbour in memory.
// TRLC-LINKS: REQ-FW-055, REQ-FW-001, REQ-FW-120
#[test]
fn a_sound_cannot_change_its_class() {
    const WAYS: [&str; 15] = [
        "no inputs",
        "99 inputs",
        "no outputs",
        "99 outputs",
        "no controls",
        "40 controls",
        "a table elsewhere",
        "a small state",
        "a large state",
        "init elsewhere",
        "param elsewhere",
        "process elsewhere",
        "event elsewhere",
        "reset elsewhere",
        "idle elsewhere",
    ];
    let good = played(0);
    assert_eq!(good.1[..5], [ST_OK; 5]);
    assert_eq!(good.1[5], ST_BAD_PARAM);
    assert_eq!(good.2, 0.0, "it wrote nothing");
    // the ramp takes its time, and the tempo is heard
    let at = |block: usize| good.0[BLOCK * block - 1];
    assert!(at(2) != at(6) && at(20) != at(40), "{good:?}");
    for (way, name) in WAYS.iter().enumerate() {
        let spoilt = played(way as u32 + 1);
        assert_eq!(spoilt.2, 1.0, "{name}: not written");
        assert_eq!(spoilt.1, good.1, "{name}");
        assert!(spoilt.0 == good.0, "{name}");
    }
}

/// A buffer that moves to internal memory at the end of the graph is copied from where the engine gave it,
/// whatever the sound has written over its address.
// TRLC-LINKS: REQ-FW-122, REQ-FW-055
#[test]
fn a_buffer_moves_from_where_it_was() {
    let mut e = Sim::new();
    e.send(&snd::load(1, "spoils"));
    let mut heard = [0.0, 16.0].map(|way| {
        e.send(&[
            graph_begin(),
            node([3, T_MODULE + 1, 0, 0], &[IN], &[BUF_HW_OUT]),
            param(3, 0, way),
            graph_end(),
        ]);
        let mut y = Vec::new();
        play(&mut e, &mut y, msg(OP_NODE_RESET, 3, &[]));
        y
    });
    assert!(heard[0].iter().any(|&y| y != 0.0));
    let spoilt = heard[1].split_off(0);
    assert!(heard[0] == spoilt);
}

/// The engine tells a sound where its outputs go, and goes by its own numbers afterwards, whatever the sound
/// has written there: when it plays, when it fades into its bypass and while it is bypassed.
// TRLC-LINKS: REQ-FW-004, REQ-FW-008, REQ-FW-055
#[test]
fn a_sound_cannot_move_its_outputs() {
    let [good, spoilt] = [0, 17].map(played);
    assert_eq!(spoilt.1, good.1);
    assert!(spoilt.0 == good.0);
}

/// Metronome and drums at 300 beats per minute, then at 240, beside a sound that spoils something in way `way`:
/// what the metronome plays and which steps are reported.
// TRLC-LINKS: REQ-FW-003, REQ-FW-055, REQ-FW-073, REQ-FW-213
fn beats(way: f32) -> (Vec<f32>, Vec<Vec<u32>>) {
    const METRONOME: u32 = 9;
    let mut e = Sim::new();
    e.send(&snd::load(1, "spoils"));
    e.send(&[
        graph_begin(),
        node([3, T_MODULE + 1, 0, 0], &[IN], &[BUF_HW_OUT]),
        node([4, METRONOME, 0, 0], &[], &[G, G + 1]),
        param(3, 0, way),
        graph_end(),
        pattern(0, &vec![vec![100]; 16]),
        chain(&[0]),
        transport(true, [300.0, 0.0], Some(0.0)),
    ]);
    e.take();
    let mut heard = e.run_v(600, &[], &[G]).remove(0);
    e.send(&[transport(true, [240.0, 0.25], None)]);
    heard.extend(e.run_v(600, &[], &[G]).remove(0));
    let steps = e.take().into_iter().filter(|m| m[0] == MSG_STEP);
    (heard, steps.collect())
}

/// Sounds are given a copy of the tempo and the steps. One that writes over it changes nothing for the metronome,
/// the drums and the engine's own count.
// TRLC-LINKS: REQ-FW-003, REQ-FW-055, REQ-FW-073, REQ-FW-213
#[test]
fn a_sound_cannot_change_the_tempo() {
    let [good, spoilt] = [0.0, 18.0].map(beats);
    assert!(good.0.iter().any(|&y| y.abs() > 0.1));
    assert!((14..18).contains(&good.1.len()), "{:?}", good.1);
    assert_eq!(good.1, spoilt.1);
    assert!(good.0 == spoilt.0);
}

/// Every sound gets the event as it was sent, and so does the host, whatever a sound before it has written over
/// its words.
// TRLC-LINKS: REQ-FW-210, REQ-FW-211, REQ-FW-055
#[test]
fn a_sound_cannot_change_an_event_for_others() {
    let mut e = Sim::new();
    e.send(&snd::load(1, "relay"));
    e.send(&snd::load(2, "source"));
    e.send(&snd::load(3, "tone"));
    let listener = |slot, id, outs: &[u32]| node([slot, T_MODULE + id, PART_SYNTH, 0], &[IN], outs);
    e.send(&[
        msg(OP_MIDI_ROUTE, NONE, &[PART_SYNTH, 1]),
        graph_begin(),
        node([7, T_MODULE + 2, PART_GUITAR, 0], &[IN], &[G]),
        listener(1, 1, &[G + 1]),
        node(
            [2, T_MODULE + 3, PART_SYNTH, 0],
            &[],
            &[G + 4, G + 5, G + 6, G + 7],
        ),
        graph_end(),
    ]);
    e.run([0; 4], &[0.0; BLOCK * 8], &[]);
    e.take();
    let got = e.run_v(1, &[(IN, &[2.0; BLOCK])], &[G + 1, G + 4]);
    assert_eq!([got[0][0], got[1][0]], [2.0, 121.0], "60 and 61");
    let sent: Vec<_> = e
        .take()
        .into_iter()
        .filter(|m| m[0] == MSG_NODE_EVENT)
        .collect();
    let notes: Vec<_> = sent.iter().map(|m| (m[2], m[4], m[5])).collect();
    let half = 0.5f32.to_bits();
    assert_eq!(notes, [(7, 60, half), (7, 61, half)]);
}

/// What `modules/echoes.c` plays in 6 blocks, first with a right channel and then with one that it spoils in
/// way `way`: what came back, and the foreign memory with the words behind the place for it.
// TRLC-LINKS: REQ-FW-001, REQ-FW-055
fn filtered(way: u32) -> [(Vec<f32>, Vec<f32>); 2] {
    let mut e = Sim::new();
    e.send(&snd::load(1, "echoes"));
    e.send(&[
        graph_begin(),
        node(
            [3, T_MODULE + 1, 0, 0],
            &[IN, G],
            &[BUF_HW_OUT, BUF_HW_OUT + 1],
        ),
        graph_end(),
    ]);
    let input: Vec<f32> = (0..BLOCK * 6).map(|i| (i % 7) as f32 * 0.1).collect();
    [0, way].map(|way| {
        e.send(&[param(3, 0, way as f32)]);
        e.run([IN, 0, BUF_HW_OUT, BUF_HW_OUT + 1], &input, &[])
    })
}

/// The FIR accelerator writes and reads only in the block arena, whatever a sound writes into its channel:
/// with a wrong address or length the channel does not run and the last result stays; the largest window, or
/// a word that is written too late, changes nothing. (Way 10 is none. Ways 12, 15 and 16 show nothing
/// here: the simulator ignores the high bits of an address and the count of coefficients.)
// TRLC-LINKS: REQ-FW-001, REQ-FW-055
#[test]
fn a_sound_cannot_send_the_accelerator_elsewhere() {
    let [_, good] = filtered(0);
    let block = |y: &[f32], k: usize| y[BLOCK * k..BLOCK * (k + 1)].to_vec();
    assert!(block(&good.0, 5) != block(&good.0, 4));
    for way in 1..=19 {
        let [_, (back, elsewhere)] = filtered(way);
        assert!(elsewhere.iter().all(|&y| y == 0.0), "way {way}");
        if way > 8 {
            assert!(back == good.0, "way {way}");
        } else {
            assert!(block(&back, 5).iter().any(|&y| y != 0.0), "way {way}");
            assert!(block(&back, 5) == block(&back, 4), "way {way}");
        }
    }
}

/// A run of the accelerator that is late goes on for one more block, whose own channels are left out; when it
/// is late again it is stopped for the next. A new graph waits for the run in progress. Of every block the
/// sounds are told whether the outputs they read now are whole: those of the block before, whose run ends here.
// TRLC-LINKS: REQ-FW-001, REQ-FW-055
#[test]
fn a_late_run_of_the_accelerator_ends_before_its_memory_is_given_away() {
    let mut e = Sim::new();
    let mut blocks = |n: u32, late: u32| {
        let r = e.call("_shim_acc_late", &[n, late]).0;
        (r >> 16, r >> 8 & 255, r & 255)
    };
    assert_eq!(blocks(1, 0), (0, 0b1, 0b1));
    assert_eq!(blocks(4, 0), (0, 0b1111, 0b1111));
    assert_eq!(blocks(2, 0b10), (1, 0b01, 0b01));
    assert_eq!(blocks(5, 0b10), (1, 0b1_1001, 0b1_1101));
    let (late, ready, whole) = blocks(5, 0b110);
    // (Block 0 was cut short. In block 3 one word may be missing: the simulator gives what the stopped run had
    // still to write to the next one, its place in the list of channels included.)
    assert_eq!((late, ready, whole & 0b1_0110), (2, 0b1_1001, 0b1_0100));
}

/// Eight channels run in a block. A ninth is refused and counted, and the eight still give their results.
// TRLC-LINKS: REQ-FW-001, REQ-FW-055
#[test]
fn a_ninth_channel_of_the_accelerator_is_refused_and_counted() {
    let mut e = Sim::new();
    for (n, refused) in [(8, 0), (9, 1), (8, 1), (11, 4)] {
        assert_eq!(
            e.call("_shim_acc_full", &[n]).0,
            0x00FF_00FF,
            "{n} channels"
        );
        let counted = e.call("_shim_acc_refused", &[]).0 >> 8;
        assert_eq!(counted, refused, "{n} channels");
    }
}

/// The host can tell whose sound was left out: the last that found no room.
// TRLC-LINKS: REQ-FW-001, REQ-FW-055
#[test]
fn the_sound_whose_channel_is_refused_is_known() {
    let mut e = Sim::new();
    let ten = (0..10).map(|k| node([20 + k, T_MODULE + 1, 0, 0], &[IN, G], &[BUF_HW_OUT, G + 1]));
    e.send(&snd::load(1, "echoes"));
    e.send(&[graph_begin()]);
    e.send(&ten.collect::<Vec<_>>());
    e.send(&[graph_end()]);
    e.run([IN, 0, BUF_HW_OUT, 0], &[0.0; BLOCK], &[]);
    let (two, last) = (2, 29); // the slots that the host gave them
    assert_eq!(e.call("_shim_acc_refused", &[]).0, two << 8 | last);
}

/// The sum of a module changes when `len` words of `was` in it are written over with one other value; formed in
/// two pieces it is the same.
// TRLC-LINKS: REQ-FW-201, REQ-FW-055
fn check_sum(around: &[u32], len: usize, was: u32) {
    const AT: usize = 40;
    const NEW: [u32; 8] = [
        1,
        2,
        60,
        0x1000,
        0x7FFF_FFFF,
        0x8000_0000,
        0x3F00_0000,
        u32::MAX,
    ];
    let sum = |from: u32, w: &[u32]| unsafe { mod_sum(from, w.as_ptr(), w.len() as u32) };
    let mut w = around.to_vec();
    w[AT..AT + len].fill(was);
    let good = sum(0, &w);
    assert_eq!(sum(sum(0, &w[..len]), &w[len..]), good);
    for value in NEW {
        w[AT..AT + len].fill(value);
        assert_ne!(sum(0, &w), good, "{value:#x} over {len} words of {was:#x}");
    }
}

/// The sum of a module sees any one word that changes, and the same value written over many words, which an
/// overrun does most; in how many pieces it is formed makes no difference.
// TRLC-LINKS: REQ-FW-201, REQ-FW-055
#[test]
fn the_sum_of_a_module_sees_what_an_overrun_writes() {
    let mut x = 0x1234_5678u32;
    let mut random = || {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        x
    };
    for _ in 0..20 {
        let around: Vec<u32> = (0..400).map(|_| random()).collect();
        for len in (1..=96).chain([128, 160, 192, 256]) {
            check_sum(&around, len, 0);
            check_sum(&around, len, 0x3F80_0000);
        }
    }
}

/// A module waits in the resource store until a node asks for it, and a sound can write over it there: the
/// loader takes it only if the sum of its words is still that of the ones it has checked.
// TRLC-LINKS: REQ-FW-201, REQ-FW-055
#[test]
fn a_module_that_changed_while_it_waited_is_refused() {
    let w = snd::words(&snd::image("shape"));
    let data = HEADER_WORDS + (3 * w[4] as usize).div_ceil(2);
    let relocs = data + w[5] as usize;
    let imports = relocs + 2 * w[7] as usize;
    let class = data + w[9] as usize;
    assert!(imports < w.len(), "it has relocations and imports");
    let mut e = Sim::new();
    e.send(&snd::load(1, "shape"));
    e.send(&[graph_begin()]);
    let add = [T_MODULE + 1, 0, 0, 1, 1, IN, G];
    for (k, v) in [
        (4, u32::MAX),              // instructions
        (5, 0x5555_5555),           // words of data
        (7, 0x4000_0000),           // relocations
        (9, u32::MAX),              // the place of the class
        (relocs, 0x0510_0000),      // a relocation of another type
        (relocs + 1, 0x4000_0000),  // its offset
        (HEADER_WORDS + 3, 0x1234), // an instruction
        (data, 0x5678),             // a word of data
        (imports, 0x1_0000),        // the number of an import
        (class + 2, 99),            // outputs
        (class + 5, 1),             // words of the state
        (class + 8, 0x8000_0000),   // the function that plays
    ] {
        let old = e.call("_shim_poke", &[1, k as u32, v]).0;
        assert_eq!(old, w[k], "word {k}");
        assert_eq!(e.ask([OP_NODE_ADD, 3], &add), ST_BAD_MODULE, "word {k}");
        e.call("_shim_poke", &[1, k as u32, old]);
    }
    assert_eq!(e.ask([OP_NODE_ADD, 3], &add), ST_OK);
}

/// So many modules can be loaded within one graph, and a new graph starts again. (A node with other inputs
/// than the sound has is refused once the sound is loaded, so the list of nodes does not fill.)
// TRLC-LINKS: REQ-FW-202, REQ-FW-203
#[test]
fn the_loads_of_a_graph_have_a_limit() {
    let mut e = Sim::new();
    let module = snd::load(1, "wire");
    let add = [T_MODULE + 1, 0, 0, 0, 1, G];
    for _ in 0..2 {
        e.send(&[graph_begin()]);
        let mut load = |_| {
            e.send(&module);
            e.ask([OP_NODE_ADD, 3], &add)
        };
        assert_eq!((0..48).map(&mut load).find(|&s| s != ST_BAD_ARG), None);
        assert_eq!(load(48), ST_NO_MEMORY);
    }
}
