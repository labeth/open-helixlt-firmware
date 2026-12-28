//! The assembly of the engine keeps the rules of the compiler (open-sharc-toolchain
//! docs/abi.md): a function gives its caller's registers and modes back, an interrupt gives back
//! everything, in its whole width.

use dsp_tests::{regs, run};
use sharc::core::Core;
use sound_bench::sim::{Bank, Dsp};
use std::collections::BTreeSet;

/// The functions of an assembly file: labels with a C name in its code.
fn functions(text: &str) -> BTreeSet<String> {
    let sections = text.split(".section").map(str::trim_start);
    let code = sections.filter(|s| s.starts_with(".text"));
    let lines = code.flat_map(str::lines).map(str::trim);
    let labels = lines.filter_map(|l| l.strip_suffix(':'));
    let named = labels.filter(|l| l.starts_with('_'));
    named.map(String::from).collect()
}

fn hardware(file: &str) -> String {
    std::fs::read_to_string(run::dsp_dir().join("engine").join(file)).expect(file)
}

/// `words` in memory of block 2.
fn put(d: &mut Dsp, words: &[u32]) -> u32 {
    let a = d.alloc(Bank::B2, words.len());
    d.write_u32(a, words);
    a
}

/// The functions that need nothing but memory, each with its arguments.
fn plain_calls(d: &mut Dsp) -> Vec<(&'static str, Vec<u32>)> {
    let (a, b) = (d.alloc(Bank::B1, 300), d.alloc(Bank::B2, 300));
    let half = 0.5f32.to_bits();
    let (h, history) = (put(d, &[half; 12]), put(d, &[0; 32]));
    let fir = put(d, &[h, history, 8, 8]);
    let addresses = put(d, &[a, b]);
    let reloc = put(d, &[1 << 24, 1]);
    // the four kinds of a run: offset, count, step, kind, weights, step, weights, step, scale
    let run = |kind: u32| [0, 0, 4, 1, kind, 0, 1, 4, 1, half];
    let runs: Vec<u32> = (0..4).flat_map(run).collect();
    let map = put(d, &[&[4], &runs[..]].concat());
    let regions = put(d, &[1, a, 16]);
    let weights = put(d, &[half; 16]);
    let inputs = put(d, &[b, b]);
    // the first place stands, the next one moves on, the third one has its last step
    let ramps = put(
        d,
        &[[0; 4], [0, half, half, 2], [0, half, half, 1]].concat(),
    );
    let call = [d.sym("_hw_cycles"), 0];
    let call = put(d, &call);
    vec![
        ("_eng_copy", vec![a, b, 32]),
        ("_eng_add", vec![a, b, 32]),
        ("_eng_ramp", vec![a, 32, half, 0]),
        ("_eng_mix", vec![a, b, weights]),
        ("_eng_fade", vec![a, inputs, weights, 2]),
        ("_eng_power", vec![a]),
        ("_eng_ramps", vec![ramps, call, 2]),
        ("_fir_f_run", vec![fir, a, b]),
        ("_mem_zero", vec![a, 32]),
        ("_mem_copy", vec![a, b, 32]),
        ("_mem_sum", vec![a, 33]),
        ("_hw_cycles", vec![]),
        ("_mod_code_changed", vec![]),
        ("_hw_tdm_in", vec![a, b]),
        ("_hw_tdm_out", vec![b, a]),
        ("_hw_tdm_out_usb", vec![b, a]),
        ("_hw_tdm_signs", vec![a]),
        ("_wl_reloc", vec![reloc, 1, addresses]),
        ("_wl_load", vec![map, regions, weights, 8]),
    ]
}

/// The kernels of the neural amp, called with a model in tests/nam.rs.
const AMPS: [&str; 3] = ["_wn_run", "_wnf_run", "_wnc_run"];

/// The functions of the hardware layer that a test can call; `_hw_idle` waits for an interrupt.
const HARDWARE: [&str; 2] = ["_ready_init", "_ready_assert"];

// TRLC-LINKS: REQ-FW-001
#[test]
fn every_assembly_function_is_called_here() {
    let mut called: BTreeSet<String> = plain_calls(&mut run::dsp())
        .into_iter()
        .map(|c| c.0.to_string())
        .collect();
    called.extend(AMPS.map(String::from));
    called.extend(HARDWARE.map(String::from));
    called.insert("_hw_idle".into());
    let read = |p: &std::path::PathBuf| std::fs::read_to_string(p).expect("assembly");
    let mut texts: Vec<_> = run::asm_sources().iter().map(read).collect();
    texts.push(hardware("hw_asm.s"));
    let found: BTreeSet<_> = texts.iter().flat_map(|t| functions(t)).collect();
    assert_eq!(found, called);
}

// TRLC-LINKS: REQ-FW-001, REQ-FW-006
#[test]
fn a_function_gives_the_registers_of_its_caller_back() {
    let mut d = run::dsp();
    for (function, args) in plain_calls(&mut d) {
        assert_eq!(
            regs::changed(&mut d, function, &args),
            [""; 0],
            "{function}"
        );
    }
}

/// Instructions that load all 40 bits of each data register, and PX, with a value of its own: `v` in each byte
/// but the number of the register.
fn data(v: u32) -> String {
    let both = |k: u32| {
        format!(
            "R0 = {}; PX1 = R0; PX2 = R0; R{k} = PX;",
            (v + k) * 0x0101_0101
        )
    };
    (0..16).rev().map(both).collect()
}

fn address(v: u32) -> String {
    ["I4", "I12", "I13", "M4", "M12"]
        .map(|r| format!("{r} = {};", v + r[1..].parse::<u32>().unwrap()))
        .concat()
}

fn products(v: u32) -> String {
    ["MR0F", "MR1F", "MR2F", "MR0B", "MR1B", "MR2B"]
        .map(|r| format!("R0 = {}; {r} = R0;", v + u32::from(r.as_bytes()[2])))
        .concat()
}

/// `f` of every buffer length but those of the frame and the stack.
fn lengths(f: impl Fn(u32) -> String) -> String {
    (0..16).filter(|k| ![6, 7].contains(k)).map(f).collect()
}

/// The program of the interrupt tests: `_probe(bits)` latches the interrupts `bits` while every
/// register that the routes save, the buffer lengths and the modes hold values of their own; the
/// handler overwrites what a C function may, and notes the state that it starts with.
fn probe() -> String {
    let table = ".word _handler;".repeat(42);
    let note = lengths(|k| format!("R0 = L{k}; R1 = R1 OR R0;"));
    let overwrite = [products(900), address(0x2000), data(0x40)].concat();
    let own = lengths(|k| format!("L{k} = {};", 100 + k));
    let fill = [products(500), address(0x1000), own, data(0x30)].concat();
    let clear = lengths(|k| format!("L{k} = 0;"));
    include_str!("registers.s")
        .replace("$table", &table)
        .replace("$note", &note)
        .replace("$overwrite", &overwrite)
        .replace("$fill", &fill)
        .replace("$clear", &clear)
}

/// The start-up code and the interrupt routes of the engine, its small hardware functions and
/// the probe, with the test's own start.
fn hardware_image() -> Dsp {
    let start = hardware("hw_crt0.s")
        .replace("JUMP _start;", "JUMP _unit_start;")
        .replace(".global _start;", "")
        .replace(".type _start, @function;", "")
        .replace("\n_start:", "\n_unit_start:");
    let texts = [
        ("hw_crt0.s".to_string(), start),
        ("hw_spi_dma_isr.s".to_string(), hardware("hw_spi_dma_isr.s")),
        ("hw_asm.s".to_string(), hardware("hw_asm.s")),
        ("probe.s".to_string(), probe()),
    ];
    Dsp::new(&run::link(&texts).unwrap()).unwrap()
}

// TRLC-LINKS: REQ-FW-001
#[test]
fn a_hardware_function_gives_the_registers_of_its_caller_back() {
    let mut d = hardware_image();
    for function in HARDWARE {
        assert_eq!(regs::changed(&mut d, function, &[]), [""; 0], "{function}");
    }
}

/// Everything a program can hold: the registers of both halves, addresses, products and modes.
fn held(c: &Core) -> String {
    let data = c.pe.each_ref().map(|p| p.r);
    let products = c.pe.each_ref().map(|p| p.mr);
    let flags = c.pe.each_ref().map(|p| p.astat);
    let dag = (c.dag.i, c.dag.m, c.dag.l, c.dag.b);
    let modes = (c.mode1, c.px, c.ustat[1..].to_vec());
    let depths = (c.pcstkp, c.lsp, c.ssp);
    format!("{data:x?} {products:x?} {flags:x?} {dag:x?} {modes:x?} {depths:?}")
}

/// The interrupts of the host link (its own route) and of the converters (the dispatcher).
const ROUTES: [(u32, bool); 2] = [(12, false), (14, true)];
/// MODE1 at the start of a handler: circular buffers and rounding to 32 bits on; both halves,
/// broadcast, saturation, truncation, bit reversal and the second registers off.
const MODES: (u32, u32) = (0x01E1_A4FF, 0x0101_0000);

// TRLC-LINKS: REQ-FW-001, REQ-FW-123, REQ-FW-366
#[test]
fn an_interrupt_gives_everything_back() {
    let mut d = hardware_image();
    let (seen, count) = (d.sym("_seen"), d.sym("_spi_dma_rx_done"));
    let mut run = |bits: u32| {
        d.s.core.imask |= bits;
        // as the start-up code sets them: what PUSH STS clears, and the vectors in our memory
        d.s.core.mmask = 0x00E0_A4FF;
        d.s.core.sysctl |= 1 << 2;
        d.write_u32(seen, &[0; 4]);
        d.call("_probe", &[bits]).unwrap();
        let narrow = d.s.core.pe[0].r.iter().filter(|r| **r & 0xFF == 0).count();
        assert_eq!(
            narrow, 0,
            "a register holds no more than 32 bits: nothing would be shown"
        );
        let state = (held(&d.s.core), d.read_u32(seen + 3, 1));
        d.call("_tidy", &[]).unwrap();
        let note = d.read_u32(seen, 3);
        (state, note, d.read_u32(count, 1)[0])
    };
    let (undisturbed, ..) = run(0);
    for (number, handler) in ROUTES {
        let (state, note, received) = run(1 << number);
        assert_eq!(state, undisturbed, "interrupt {number}");
        assert_eq!(received, 1, "the host link's route counts its own only");
        if handler {
            assert_eq!(note[0], number, "the handler did not run");
            assert_eq!(note[1] & MODES.0, MODES.1, "modes of the handler");
            assert_eq!(note[2], 0, "a buffer length is left for the handler");
        }
    }
}
