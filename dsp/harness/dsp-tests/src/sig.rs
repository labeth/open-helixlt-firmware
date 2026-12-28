// ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
//! Test signals and measurements.

pub const FS: f32 = 48_000.0;

// TRLC-LINKS: REQ-FW-001, REQ-FW-070
pub fn sine(hz: f32, amp: f32, n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| amp * (2.0 * std::f32::consts::PI * hz * i as f32 / FS).sin())
        .collect()
}

// TRLC-LINKS: REQ-FW-001
pub fn impulse(n: usize) -> Vec<f32> {
    let mut v = vec![0.0; n];
    v[0] = 1.0;
    v
}

/// xorshift noise in [-amp, amp).
// TRLC-LINKS: REQ-FW-001, REQ-FW-004
pub fn noise(amp: f32, n: usize, seed: u32) -> Vec<f32> {
    let mut s = seed.max(1);
    (0..n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            amp * (s as i32 as f32 / 2_147_483_648.0)
        })
        .collect()
}

// TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003
pub fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

/// The largest of `values`, 0 without any, and NaN as soon as one of them is: `f32::max` would drop it,
/// and a sound that is no number would count as silent, or as equal to the reference.
// TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003
pub fn most(values: impl IntoIterator<Item = f32>) -> f32 {
    let larger = |m: f32, v: f32| if m.is_nan() || v <= m { m } else { v };
    values.into_iter().fold(0.0, larger)
}

// TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003
pub fn peak(x: &[f32]) -> f32 {
    most(x.iter().map(|v| v.abs()))
}

// TRLC-LINKS: REQ-FW-001, REQ-FW-003
pub fn db(x: f32) -> f32 {
    20.0 * if x < 1e-12 { 1e-12 } else { x }.log10()
}

/// Amplitude of the `hz` component (single-bin DFT over the whole slice).
// TRLC-LINKS: REQ-FW-001, REQ-FW-002
pub fn tone(x: &[f32], hz: f32) -> f32 {
    let (mut re, mut im) = (0f64, 0f64);
    for (i, v) in x.iter().enumerate() {
        let a = 2.0 * std::f64::consts::PI * hz as f64 * i as f64 / FS as f64;
        re += *v as f64 * a.cos();
        im += *v as f64 * a.sin();
    }
    (2.0 * (re * re + im * im).sqrt() / x.len() as f64) as f32
}

/// Fundamental estimate from positive-going zero crossings (interpolated).
// TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003
pub fn pitch(x: &[f32]) -> f32 {
    let mut first = None;
    let mut last = 0.0;
    let mut count = 0;
    for i in 1..x.len() {
        if x[i - 1] < 0.0 && x[i] >= 0.0 {
            let t = (i - 1) as f32 + x[i - 1] / (x[i - 1] - x[i]);
            count += i32::from(first.is_some());
            first.get_or_insert(t);
            last = t;
        }
    }
    match first {
        Some(f0) if count > 0 => FS * count as f32 / (last - f0),
        _ => 0.0,
    }
}

/// Max |a - b| relative to the peak of b; not a number when one of them is not finite.
// TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003
pub fn rel_err(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    let error = most(a.iter().zip(b).map(|(x, y)| (x - y).abs()));
    match peak(b) {
        m if m.is_finite() => error / m.max(1e-9),
        _ => f32::NAN,
    }
}

// TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003
#[test]
fn what_is_no_number_is_neither_silent_nor_equal() {
    let good = [0.5, -1.0, 0.25];
    assert_eq!(
        [peak(&good), rel_err(&good, &good), peak(&[])],
        [1.0, 0.0, 0.0]
    );
    assert_eq!(rel_err(&[0.5, -1.0, 0.75], &good), 0.5);
    assert_eq!([db(1.0), db(0.0)], [0.0, -240.0]);
    for (at, v) in [
        (0, f32::NAN),
        (1, f32::NAN),
        (2, f32::NAN),
        (1, f32::INFINITY),
    ] {
        let mut bad = good;
        bad[at] = v;
        for level in [peak(&bad), db(peak(&bad)), db(rms(&bad))] {
            assert!(!level.is_finite(), "{at} {v}");
        }
        for (a, b) in [(&bad, &good), (&good, &bad), (&bad, &bad)] {
            assert!(!rel_err(a, b).is_finite(), "{at} {v}");
        }
    }
}

pub fn write_wav(path: &std::path::Path, ch: &[&[f32]]) {
    let n = ch[0].len();
    let nc = ch.len() as u16;
    let mut b = Vec::new();
    let data_len = (n * nc as usize * 3) as u32;
    b.extend(b"RIFF");
    b.extend((36 + data_len).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(nc.to_le_bytes());
    b.extend(48_000u32.to_le_bytes());
    b.extend((48_000 * 3 * nc as u32).to_le_bytes());
    b.extend((3 * nc).to_le_bytes());
    b.extend(24u16.to_le_bytes());
    b.extend(b"data");
    b.extend(data_len.to_le_bytes());
    for i in 0..n {
        for c in ch {
            let v = (c[i].clamp(-1.0, 1.0) * 8_388_607.0) as i32;
            b.extend(&v.to_le_bytes()[..3]);
        }
    }
    std::fs::write(path, b).unwrap();
}
