// ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
//! Simulator tests of the DSP engine: every block and the graph runtime built for the SHARC,
//! run in the simulated ADSP-21469, compared with the same sources built for the build host
//! and with property checks (levels, pitch, frequency response).

pub mod eng;
pub mod host;
pub mod one;
pub use dsp_proto as proto;
pub mod regs;
pub mod run;
pub mod sig;
pub mod snd;

/// `DSP_TESTS_QUICK=1`: the per-push subset (CI); long runs (60 s tempo locks, range sweeps in
/// the simulator) shrink. The full suite runs without it (nightly).
// TRLC-LINKS: REQ-FW-001, REQ-FW-003, REQ-FW-070
pub fn quick() -> bool {
    std::env::var("DSP_TESTS_QUICK").is_ok_and(|v| v != "0")
}
