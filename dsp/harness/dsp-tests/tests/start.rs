//! The start of the engine sets fields of registers that also hold other things. What the start-up program of
//! the chip leaves in them is not known, so each function of the start runs with several values there: the
//! fields that it owns get the values of the manual, and every other bit stays.
use dsp_tests::run;
use sound_bench::sim::Dsp;
use std::sync::atomic::{AtomicU32, Ordering};

/// Five fields of a register: as after a reset, every bit set, both patterns of every second bit, none.
const LEFT: [u32; 5] = [0x0D00_C28B, 0x3FFF_FFFF, 0x1555_5555, 0x2AAA_AAAA, 0];

/// How the engine writes a register of the chip. The test puts them into an array, for this simulated memory
/// has none.
const REGISTER: &str = "#define REG(a) (*(volatile unsigned int *)(a))";
const ARRAY: &str = "unsigned int registers[0x2800];\n#define REG(a) registers[a]";

/// The registers that connect ports with pins (HWR appendix B, SRU2 and SRU), and the clocks' PMCTL.
fn routing() -> impl Iterator<Item = u32> {
    (0x1C00..0x1C23)
        .chain(0x2430..0x247C)
        .chain([0x2000, 0x2001])
        .chain(0x2200..0x2204)
}

/// A register, the bits that the function owns, and what it writes there.
type Field = (u32, u32, u32);

/// PLLM 18, INDIV 0, PLLD /2, DIVEN 1, PLLBP 0, EPCKR 0, LCKR 2 (HWR table A-3; board_dsp.h).
const CLOCKS: [Field; 1] = [(0x2000, 0x7C_83FF, 18 | 1 << 9 | 2 << 21)];

/// Which peripheral has which interrupt, as after a reset (HWR appendix B), and every clock on.
const KNOWN: [Field; 5] = [
    (0x2200, !0, 0x0A41_8820),
    (0x2201, !0, 0x16A4_A0E6),
    (0x2202, !0, 0x2307_B9AC),
    (0x2203, !0, 0x12),
    (0x2001, !0, 0),
];

/// Every pin an input: 0 in each field of SRU_PBEN0 to 3 and SRU2_PBEN0 to 2, but for DPI P02 (MISO).
const PINS: [Field; 7] = [
    (0x2478, 0x3FFF_FFFF, 0),
    (0x2479, 0x3FFF_FFFF, 0),
    (0x247A, 0x3FFF_FFFF, 0),
    (0x247B, 0x3FFF_FFFF, 0),
    (0x1C20, 0x3FFF_F03F, 0),
    (0x1C21, 0x3FFF_FFFF, 0),
    (0x1C22, 0x3FFF_FFFF, 0),
];

/// DSP 1 receives the converters: P16 and P17 in for the clocks, P13 and P19 in for the data of SPORT1.
const RECEIVES: [Field; 5] = [
    (0x2430, 0x1F << 5, 16 << 5),
    (0x2450, 0x1F << 5, 15 << 5),
    (0x2440, 0xFFF << 12, 12 << 12 | 18 << 18),
    (0x247A, 0x3F << 12, 0),
    (0x247B, 0xFFF | 0x3F << 18, 0),
];

/// DSP 2 sends to them, with P18 low (source 0x7E) until the port carries sound.
const SENDS: [Field; 4] = [
    (0x2430, 0x1F << 5, 16 << 5),
    (0x2450, 0x1F << 5, 15 << 5),
    (0x2464, 0x7F << 7, 0x7E << 7),
    (0x247B, 0x3_FFFF, 1 << 12),
];

/// Then P18 has the data of SPORT1 A and its enable, and P20 those of SPORT1 B.
const OPEN: [Field; 2] = [
    (0x2464, 0x7F << 7, 0x16 << 7),
    (0x247B, 0x3F << 12, 0x0E << 12),
];
const OPEN_BOTH: [Field; 2] = [
    (0x2464, 0x7F << 7 | 0x7F << 21, 0x16 << 7 | 0x17 << 21),
    (0x247B, 0x3F << 12 | 0x3F << 24, 0x0E << 12 | 0x0F << 24),
];

/// The same with the outputs 8 to 15 on P20.
const SENDS_BOTH: [Field; 4] = [
    SENDS[0],
    SENDS[1],
    (0x2464, 0x7F << 7 | 0x7F << 21, 0x7E << 7 | 0x7E << 21),
    (0x247B, 0x3F03_FFFF, 1 << 12 | 1 << 24),
];

/// USB: P5 the data of SPORT2, P6 in for that of SPORT3, P7 in for the clock, P8 the word select of clock
/// generator A, P20 the bit clock from P17.
const USB: [Field; 9] = [
    (0x2430, 0x3FF << 10, 16 << 10 | 16 << 15),
    (0x2434, 0x1F, 6),
    (0x2441, 0x3F << 6, 5 << 6),
    (0x2450, 0x3FF << 10, 15 << 10 | 15 << 15),
    (0x2461, 0x7F | 0x7F << 21, 0x18 | 0x3A << 21),
    (0x2464, 0x7F << 21, 0x10 << 21),
    (0x2478, 0x3F << 24, 0x12 << 24),
    (0x2479, 0x3_FFFF, 1 << 12),
    (0x247B, 0x3F << 24, 1 << 24),
];

/// The host link: SPIB takes MOSI, SCK and the select from P01, P03 and P04, and has P02 (HWR appendix A).
const LINK: [Field; 4] = [
    (0x1C00, 0x1F << 20, 2 << 20),
    (0x1C01, 0x3FF, 5 | 4 << 5),
    (0x1C10, 0x3F << 6, 0x1C << 6),
    (0x1C20, 0x3F << 6, 0x11 << 6),
];

/// The text of `file` from `from` up to `to`.
fn part(file: &str, from: &str, to: &str) -> String {
    let path = run::dsp_dir().join("engine").join(file);
    let text = std::fs::read_to_string(path).expect(file);
    let (_, rest) = text.split_once(from).expect(from);
    let (body, _) = rest.split_once(to).expect(to);
    format!("{from}{body}\n")
}

/// The functions of hw_main.c that connect the ports, with what they need from the rest of the engine.
fn main_part() -> String {
    let around = "engine g_eng; float g_buf[BUF_COUNT][DSP_BLOCK];
        uint32_t reports, risen, heals;
        /* the DMA that is a word ahead is in its place after `heals` looks at the clock */
        uint32_t hw_cycles(void)
        {
            static uint32_t now;
            if (heals > 0u && --heals == 0u)
                REG(IISP1A) = REG(IISP1A) - 1u;
            return now += 50u;
        }
        int engine_report(uint32_t id, const uint32_t *p, uint32_t n) { return (int)(reports += id == 0x0Cu && p[1] == 6u && n == 4u); }
        void volume_again(void) { risen++; }
        void spi_dma_snap(uint32_t n) { (void)n; }
        void mem_zero(void *p, uint32_t n) { (void)p; (void)n; }
        static void lp_isr_take(void) {}
        static void lp_isr_send(void) {}
        void line_silence(line_block *b) { (void)b; }
        void start_clocks(void) { pll_init(); }
        void start_pins(void) { pins_to_inputs(); }
        void start_known(void) { known_state(); }
        void start_audio(uint32_t tx, uint32_t pins) { g_eng.pins = pins; audio_start(tx); }
        void start_usb(void) { usb_start(); }
        void start_pins_open(uint32_t pins) { g_eng.pins = pins; tdm_pins(1); }
        void start_role(uint32_t dsp) { role = dsp; port_starts = port_moved = 0; audio_start(dsp == 2u); }
        uint32_t start_watch(uint32_t late) { audio_t = hw_cycles() - late; return (uint32_t)tdm_watch(); }
        uint32_t start_starts(void) { return port_starts; }
        uint32_t start_filled(void) { return (uint32_t)tx_filled(SPCTL1, SPCTL_DXS_A | SPCTL_DXS_B); }";
    let file = "hw_main.c";
    let head = part(file, "#include <sharc.h>", "void ready_init(void);");
    let clocks = part(file, "static void spin(", "/* ------");
    let ports = part(
        file,
        "static void set_field(",
        "/* The buffer of a two-buffer",
    );
    let watch = part(file, "#define SLOT_CYCLES", "/* ------");
    let (stubs, calls) = around
        .split_once("        void start_clocks")
        .expect("calls");
    format!("{head}{clocks}{stubs}{ports}{watch}        void start_clocks{calls}")
}

/// The part of `spi_dma_start` that connects the pins.
fn link_part() -> String {
    let file = "hw_spi_dma.c";
    let head = part(file, "#include \"board_dsp.h\"", "#define N OHL");
    let field = part(file, "static void set_field(", "/* Word order");
    let lines = part(file, "    set_field(SRU2_INPUT0", "    for (i = 0;");
    format!("{head}{field}void start_link(void)\n{{\n{lines}}}\n")
}

fn program(name: &str, code: String) -> Dsp {
    assert!(code.contains(REGISTER));
    // the tests run side by side, with programs of the same name
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let own = (std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
    let file = std::env::temp_dir().join(format!("start-{name}-{}-{}.c", own.0, own.1));
    std::fs::write(&file, code.replace(REGISTER, ARRAY)).expect("source");
    let started = run::compile(&file);
    std::fs::remove_file(&file).expect("source");
    let sources = run::engine_sources();
    let runtime = sources.iter().find(|f| f.ends_with("rt.c"));
    let runtime = run::compile(runtime.expect("the compiler's helpers"));
    let kernels = run::asm_sources()
        .into_iter()
        .find(|f| f.ends_with("hw_tdm.s"));
    let kernels = std::fs::read_to_string(kernels.expect("hw_tdm.s"));
    // the larger memory, as the engine's own data
    let started = started
        .expect("compiled")
        .replace(".section .bss;", ".section .bss2;");
    let texts = [
        ("start.s", started),
        ("rt.s", runtime.expect("compiled")),
        ("hw_tdm.s", kernels.expect("hw_tdm.s")),
    ];
    let texts = texts.map(|(name, text)| (name.to_string(), text));
    Dsp::new(&run::link(&texts).expect("linked")).expect("loaded")
}

/// Calls `function` with each value in every register, and compares all of them afterwards.
fn sets(d: &mut Dsp, (function, args): (&str, &[u32]), fields: &[Field]) {
    let registers = d.sym("_registers");
    for left in LEFT {
        for a in routing() {
            d.write_u32(registers + a, &[left]);
        }
        d.call(function, args).expect(function);
        for a in routing() {
            let own = fields.iter().find(|f| f.0 == a);
            let (_, mask, value) = *own.unwrap_or(&(a, 0, 0));
            let now = d.read_u32(registers + a, 1)[0];
            let want = left & !mask | value;
            assert_eq!(
                now, want,
                "{function}{args:?}: {a:#x} from {left:#x}: {now:#x}, not {want:#x}"
            );
        }
    }
}

// TRLC-LINKS: REQ-FW-342, REQ-FW-124, REQ-FW-429
#[test]
fn the_start_sets_its_fields_whatever_the_boot_left() {
    let mut d = program("ports", main_part());
    sets(&mut d, ("_start_clocks", &[]), &CLOCKS);
    sets(&mut d, ("_start_known", &[]), &KNOWN);
    sets(&mut d, ("_start_pins", &[]), &PINS);
    sets(&mut d, ("_start_audio", &[0, 0]), &RECEIVES);
    sets(&mut d, ("_start_audio", &[1, 0]), &SENDS);
    sets(&mut d, ("_start_audio", &[1, 2]), &SENDS_BOTH);
    sets(&mut d, ("_start_pins_open", &[0]), &OPEN);
    sets(&mut d, ("_start_pins_open", &[2]), &OPEN_BOTH);
    sets(&mut d, ("_start_usb", &[]), &USB);
}

/// SPCTL1 with both buffers full, and its error bits; SPMCTL1 and its enables; the DMA's place of channel A.
const SPCTL1: u32 = 0xC01;
const FULL: u32 = 3 << 30 | 3 << 27;
const ERRORS: [u32; 2] = [1 << 29, 1 << 26];
const SPMCTL1: u32 = 0xC17;
const ENABLES: u32 = 1 | 1 << 23;
const IISP1A: u32 = 0xC48;

/// The registers of SPORT1 in the array.
struct Port {
    d: Dsp,
    registers: u32,
}

impl Port {
    /// The port of `dsp` after its start, with full buffers and the DMA `lead` words ahead of slot 5.
    fn started(dsp: u32, lead: u32) -> Port {
        let d = program("port", main_part());
        let registers = d.sym("_registers");
        let mut p = Port { d, registers };
        p.start(dsp, lead);
        p
    }
    fn start(&mut self, dsp: u32, lead: u32) {
        for counter in ["_reports", "_risen"] {
            let at = self.d.sym(counter);
            self.d.write_u32(at, &[0]);
        }
        self.d.call("_start_role", &[dsp]).expect("start");
        self.stands(lead, 0);
    }
    fn set(&mut self, register: u32, value: u32) {
        self.d.write_u32(self.registers + register, &[value]);
    }
    fn get(&mut self, register: u32) -> u32 {
        self.d.read_u32(self.registers + register, 1)[0]
    }
    fn stands(&mut self, lead: u32, errors: u32) {
        self.at_slot(5, lead);
        self.set(SPCTL1, FULL | errors);
    }
    fn at_slot(&mut self, slot: u32, lead: u32) {
        self.set(SPMCTL1, ENABLES | slot << 16);
        self.set(IISP1A, 0x4_0000 + slot + lead);
    }
    /// One period: whether the port may carry sound.
    fn period(&mut self) -> bool {
        self.late_period(0)
    }
    /// One that the main loop comes to so many cycles late.
    fn late_period(&mut self, cycles: u32) -> bool {
        self.d.call_ret("_start_watch", &[cycles]).expect("watch").1 != 0
    }
    /// The source of P18.
    fn pin(&mut self) -> u32 {
        self.get(0x2464) >> 7 & 0x7F
    }
    /// How often the port has started anew.
    fn starts(&mut self) -> u32 {
        self.d.call_ret("_start_starts", &[]).expect("starts").1
    }
    fn word(&mut self, name: &str) -> u32 {
        let at = self.d.sym(name);
        self.d.read_u32(at, 1)[0]
    }
}

// TRLC-LINKS: REQ-FW-434
#[test]
fn a_port_without_words_stays_off() {
    let mut p = Port::started(2, 2);
    p.set(SPMCTL1, 0);
    p.d.call("_start_role", &[2]).expect("start");
    // the array gives back what was written: no full buffer
    assert_eq!(p.get(SPMCTL1) & ENABLES, 0);
    for (status, filled) in [
        (3 << 30, 0),
        (3 << 27, 0),
        (2 << 30 | 3 << 27, 0),
        (FULL, 1),
    ] {
        p.set(SPCTL1, status);
        let got = p.d.call_ret("_start_filled", &[]).expect("filled").1;
        assert_eq!(got, filled, "{status:#x}");
    }
    p.d.call("_start_role", &[1]).expect("start");
    assert_eq!(p.get(SPMCTL1) & ENABLES, ENABLES, "a receiver");
}

/// A fault of a port that carries sound, the DMA `moved` words ahead or with `errors`: silence in the same period,
/// a report, a new start and the sound again.
// TRLC-LINKS: REQ-FW-435
fn heals(p: &mut Port, lead: u32, (moved, errors): (u32, u32)) {
    let fault = format!("{lead} to {moved}, {errors:#x}");
    p.start(2, lead);
    assert_eq!([p.period(), p.period(), p.period()], [false, false, true]);
    assert!(p.period());
    let said = (p.word("_reports"), p.word("_risen"));
    assert_eq!((p.pin(), said), (0x16, (0, 0)));
    p.stands(moved, errors);
    assert!(!p.period(), "{fault}");
    assert_eq!((p.pin(), p.word("_reports")), (0x7E, 1), "{fault}");
    if errors == 0 {
        // the three looks took most of a slot: the port waits for the start of the next period
        assert_eq!(p.starts(), 0, "{fault}");
        assert!(!p.period());
    }
    assert_eq!(p.starts(), 1, "{fault}");
    p.stands(lead, 0);
    assert_eq!([p.period(), p.period(), p.period()], [false, false, true]);
    assert_eq!((p.pin(), p.word("_risen")), (0x16, 1), "{fault}");
}

// TRLC-LINKS: REQ-FW-435
#[test]
fn a_port_that_lost_its_place_goes_silent() {
    let mut p = Port::started(2, 0);
    for lead in [0, 2, 7] {
        let moved = (1..8).map(|k| ((lead + k) % 8, 0));
        let faults = moved.chain(ERRORS.map(|e| (lead, e)));
        faults.for_each(|fault| heals(&mut p, lead, fault));
    }
}

/// DSP 1 has no pins to hold low: its watch says no in the same period, and the block takes silence for the input.
// TRLC-LINKS: REQ-FW-435
#[test]
fn a_receiver_that_lost_its_place_gives_no_sound() {
    let mut p = Port::started(1, 0);
    for fault in (1..8).map(|k| (k, 0)).chain(ERRORS.map(|e| (0, e))) {
        p.start(1, 0);
        assert_eq!([p.period(), p.period(), p.period()], [false, false, true]);
        p.stands(fault.0, fault.1);
        assert!(!p.period(), "{fault:?}");
        assert_eq!(p.word("_reports"), 1, "{fault:?}");
        p.stands(0, 0);
        let sound = (0..4).any(|_| p.period());
        assert!(sound && p.starts() == 1, "{fault:?}");
    }
}

/// The slot goes on without the DMA for a moment, or the other way round; and the main loop can come late.
// TRLC-LINKS: REQ-FW-435
#[test]
fn a_port_in_its_place_plays_on_and_starts_again_only_in_time() {
    let mut p = Port::started(2, 2);
    assert_eq!([p.period(), p.period(), p.period()], [false, false, true]);
    for slot in 0..8 {
        p.at_slot(slot, 2);
        assert!(p.period(), "slot {slot}");
        p.at_slot(slot, 3);
        let heals = p.d.sym("_heals");
        p.d.write_u32(heals, &[4]);
        assert!(p.period(), "slot {slot}, for a moment");
    }
    p.stands(3, 0);
    assert!(!p.late_period(2000));
    assert_eq!((p.pin(), p.starts()), (0x7E, 0), "silent at once");
    assert!(!p.period());
    assert_eq!(p.starts(), 1);
}

// TRLC-LINKS: REQ-FW-435
#[test]
fn a_port_that_loses_its_place_too_often_stays_silent() {
    let mut p = Port::started(2, 2);
    for start in 1..=8 {
        p.stands(2, ERRORS[0]);
        assert!(!p.period());
        assert_eq!(p.starts(), start);
    }
    p.stands(2, ERRORS[0]);
    assert!(!p.period());
    p.stands(2, 0);
    assert!((0..20).all(|_| !p.period()));
    assert_eq!((p.pin(), p.starts()), (0x7E, 8));
}

// TRLC-LINKS: REQ-FW-342, REQ-FW-124
#[test]
fn the_host_link_sets_its_fields_whatever_the_boot_left() {
    sets(
        &mut program("link", link_part()),
        ("_start_link", &[]),
        &LINK,
    );
}
