// ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
//! The test shim built for the build host (build.rs): the reference side of every test.

extern "C" {
    pub fn shim_math(op: u32, x: u32) -> u32;
    pub fn shim_init();
    pub fn shim_msg(m: *const u32, n: u32) -> u32;
    pub fn shim_settle();
    pub fn proto_rx(m: *const u32, n: u32) -> i32;
    pub fn proto_check_step() -> i32;
    pub fn shim_nam(id: u32) -> u32;
    pub fn shim_take(dst: *mut u32, max: u32) -> u32;
    pub fn mod_sum(sum: u32, w: *const u32, n: u32) -> u32;
    pub fn shim_queue_init();
    pub fn shim_queue_poke(at: u32, v: u32) -> u32;
    pub fn engine_report(id: u32, payload: *const u32, n: u32) -> i32;
    pub fn proto_take(dst: *mut u32, max: u32) -> u32;
    pub fn shim_report_length(v: u32) -> u32;
    pub fn shim_report_count(v: u32) -> u32;
    pub fn shim_dropped() -> u32;
    pub fn shim_queue_put(op: u32, n: u32, mark: u32) -> u32;
    pub fn shim_queue_next(first: u32) -> u32;
    pub fn shim_link(ring: *const u32, words: u32, dropped: *mut u32) -> u32;
    pub fn shim_run(
        nblk: u32,
        ids: u32,
        in0: *const f32,
        in1: *const f32,
        out0: *mut f32,
        out1: *mut f32,
    );
    pub fn shim_runv(
        nblk: u32,
        n_in: u32,
        n_out: u32,
        ids: *const u32,
        ins: *const *const f32,
        outs: *const *mut f32,
    ) -> u32;
    pub fn shim_class(i: u32, dst: *mut u32) -> u32;
}

// TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003
pub fn math(op: u32, x: f32) -> f32 {
    f32::from_bits(unsafe { shim_math(op, x.to_bits()) })
}
