// ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
//! What belongs to the caller of a function (open-sharc-toolchain docs/abi.md, "Registers" and
//! "Machine state assumed by compiled code"), and whether an assembly function gives it back.

use sharc::core::Core;
use sound_bench::sim::Dsp;

/// Data registers of the caller; 32 of their 40 bits outlive a call.
const DATA: [usize; 10] = [3, 5, 6, 7, 9, 10, 11, 13, 14, 15];
/// Index registers of the caller, the frame and the stack pointer among them.
const INDEX: [usize; 13] = [0, 1, 2, 3, 5, 6, 7, 8, 9, 10, 11, 14, 15];
/// Modify registers of the caller and the constant ones.
const MODIFY: [usize; 14] = [0, 1, 2, 3, 5, 6, 7, 8, 9, 10, 11, 13, 14, 15];

/// The registers of the caller, the buffer lengths, the modes and the depths of the stacks.
// TRLC-LINKS: REQ-FW-001
fn of_the_caller(c: &Core) -> Vec<(String, u32)> {
    let mut v: Vec<_> = DATA
        .map(|k| (format!("R{k}"), (c.pe[0].r[k] >> 8) as u32))
        .to_vec();
    v.extend(INDEX.map(|k| (format!("I{k}"), c.dag.i[k])));
    v.extend(MODIFY.map(|k| (format!("M{k}"), c.dag.m[k])));
    v.extend((0..16).map(|k| (format!("L{k}"), c.dag.l[k])));
    v.push(("MODE1".into(), c.mode1));
    v.push(("PC stack".into(), c.pcstkp));
    v.push(("loop stack".into(), c.lsp as u32));
    v.push(("status stack".into(), c.ssp as u32));
    v
}

/// A value of its own for every register of the caller, then the call.
// TRLC-LINKS: REQ-FW-001
fn after(d: &mut Dsp, func: &str, args: &[u32]) -> Vec<(String, u32)> {
    let c = &mut d.s.core;
    for k in DATA {
        c.pe[0].r[k] = (0x3A5A_0000 + k as u64) << 8;
    }
    for k in 0..16 {
        c.dag.i[k] = 0x5_1000 + k as u32;
        c.dag.m[k] = 0x6_1000 + k as u32;
    }
    d.call(func, args).unwrap_or_else(|e| panic!("{func}: {e}"));
    of_the_caller(&d.s.core)
}

/// The names of what `func` does not give back to its caller: compared with a call of a
/// function that does nothing, with the same arguments.
// TRLC-LINKS: REQ-FW-001
pub fn changed(d: &mut Dsp, func: &str, args: &[u32]) -> Vec<String> {
    let want = after(d, "__t_empty", args);
    let got = after(d, func, args);
    let differ = want.into_iter().zip(got).filter(|(w, g)| w != g);
    differ.map(|((name, _), _)| name).collect()
}
