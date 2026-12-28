use dsp_tests::{host, run};

fn db_to_gain(x: f64) -> f64 {
    10f64.powf(x / 20.0)
}

/// The exact function of each shim operation (4 and up: decibels to a gain).
fn exact(op: u32, x: f64) -> f64 {
    const F: [fn(f64) -> f64; 4] = [f64::exp2, f64::log2, f64::sin, f64::sqrt];
    F.get(op as usize).map_or_else(|| db_to_gain(x), |f| f(x))
}

/// One operation at one argument: the simulated result against the exact one and the host's.
fn check_math(d: &mut sound_bench::sim::Dsp, op: u32, x: f32) {
    let (_, r) = d.call_ret("_shim_math", &[op, run::f(x)]).unwrap();
    let sim = f32::from_bits(r);
    let h = host::math(op, x);
    let e = exact(op, x as f64);
    let tol = 2e-5 * e.abs().max(1e-3);
    assert!(
        ((sim as f64) - e).abs() <= tol,
        "op {op} x {x}: sim {sim} exact {e}"
    );
    assert!(
        ((sim - h).abs() as f64) <= tol,
        "op {op} x {x}: sim {sim} host {h}"
    );
}

// TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003
#[test]
fn math_library_matches_host_and_exact() {
    let mut d = run::dsp();
    let cases: &[(u32, &[f32])] = &[
        (0, &[-20.0, -3.3, -0.5, 0.0, 0.25, 1.0, 7.7, 15.0]),
        (1, &[1e-4, 0.1, 0.7, 1.0, 1.5, 2.0, 1000.0]),
        (2, &[-10.0, -3.0, -1.0, 0.0, 0.5, 1.5, 3.1, 6.0, 100.0]),
        (3, &[1e-6, 0.01, 0.5, 2.0, 100.0, 1e5]),
        (4, &[-96.0, -20.0, -6.0, 0.0, 6.0, 24.0]),
    ];
    for (op, xs) in cases {
        for &x in xs.iter() {
            check_math(&mut d, *op, x);
        }
    }
}
