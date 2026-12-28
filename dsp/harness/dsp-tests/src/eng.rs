// ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
//! The engine behind one interface, built two ways: in the simulated SHARC ([`Sim`]) and on the
//! build host ([`Host`]). Tests drive both with the same messages and audio and compare.

use crate::host;
use crate::one::{Held, One, Turn};
use crate::proto;
use crate::{regs, run};
use sound_bench::sim::{Bank, Dsp, NO_RETURN};
use std::sync::OnceLock;

pub const BLOCK: usize = 32;
/// Blocks per simulator call: the engine's image leaves little internal memory for the buffers.
const CHUNK: usize = 16;

pub trait Engine {
    fn init(&mut self);
    /// Delivers one host message; false if the engine asked for a retry.
    fn msg(&mut self, m: &[u32]) -> bool;
    /// Every queued DSP -> host message.
    fn take(&mut self) -> Vec<Vec<u32>>;
    /// Runs whole blocks; `ids` = [in0, in1, out0, out1] buffer ids (0 = unused).
    fn run(&mut self, ids: [u32; 4], in0: &[f32], in1: &[f32]) -> (Vec<f32>, Vec<f32>);
    /// Runs `nblk` blocks on any number of channels (up to [`RUNV_MAX`] a side): each input
    /// `(buffer id, at least nblk blocks of samples)` is fed before every block, each output
    /// buffer id recorded after it; returns the outputs in `outs` order. The two DSPs' link
    /// carries up to 16 channels.
    fn run_v(&mut self, nblk: usize, ins: &[(u32, &[f32])], outs: &[u32]) -> Vec<Vec<f32>>;
    /// Core cycles spent by the last `run` or `run_v` (0 on the host).
    fn cycles(&self) -> u64;
    /// Sends operation `head` = [op, target] with operands `a` and asks for an acknowledgement: its
    /// status. The other reports in the queue are dropped.
    // TRLC-LINKS: REQ-FW-010
    fn ask(&mut self, head: [u32; 2], a: &[u32]) -> u32 {
        const TAG: u32 = 0x0ACE;
        self.take();
        self.send(&[proto::msg_tag([head[0], head[1], proto::TAG_ACK | TAG], a)]);
        let reports = self.take();
        let ack = reports.iter().find(|m| m[..3] == [proto::MSG_ACK, 3, TAG]);
        ack.unwrap_or_else(|| panic!("no answer to {:#x}: {reports:?}", head[0]))[4]
    }
    /// Delivers messages, running blocks while the engine asks for a retry (graph fades).
    // TRLC-LINKS: REQ-FW-010
    fn send(&mut self, msgs: &[Vec<u32>]) {
        for m in msgs {
            let mut tries = 0;
            while !self.msg(m) {
                self.run([0; 4], &[0.0; BLOCK], &[0.0; BLOCK]);
                tries += 1;
                assert!(tries < 100, "engine stays busy");
            }
        }
    }
}

/// Most channels a side of [`Engine::run_v`] carries (`SHIM_CH_MAX` in c/shim.c: `LINK_CH`).
pub const RUNV_MAX: usize = 16;
/// Blocks per simulator call of `run_v` (2 x RUNV_MAX buffers of this many blocks).
const VCHUNK: usize = 4;

/// Checks the arguments of `run_v`: channel counts, and `nblk` blocks in every input.
// TRLC-LINKS: REQ-FW-004
fn runv_check(nblk: usize, ins: &[(u32, &[f32])], outs: &[u32]) {
    assert!(
        ins.len() <= RUNV_MAX && outs.len() <= RUNV_MAX,
        "run_v: {} inputs, {} outputs (at most {RUNV_MAX} each)",
        ins.len(),
        outs.len()
    );
    for (id, x) in ins {
        assert!(
            x.len() >= nblk * BLOCK,
            "run_v: input {id} shorter than {nblk} blocks"
        );
    }
}

// TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003
fn pack(ids: [u32; 4]) -> u32 {
    ids[0] | ids[1] << 8 | ids[2] << 16 | ids[3] << 24
}

/// A buffer in the internal block with the most room left.
// TRLC-LINKS: REQ-FW-004
fn alloc(d: &mut Dsp, words: usize) -> u32 {
    let blocks = [Bank::B1, Bank::B2, Bank::B3];
    let roomiest = blocks.into_iter().max_by_key(|&b| d.free(b));
    d.alloc(roomiest.unwrap_or(Bank::B2), words)
}

pub struct Sim {
    d: Held<'static, Dsp>,
    bufs: [u32; 4],
    msgbuf: u32,
    argbuf: u32,
    last: u64,
}

impl Sim {
    /// The address of a global of the image and its first `n` words.
    // TRLC-LINKS: REQ-FW-001, REQ-FW-004
    pub fn global(&mut self, sym: &str, n: usize) -> (u32, Vec<u32>) {
        let a = self.d.sym(sym);
        (a, self.d.read_u32(a, n))
    }

    /// The `n` words at an address of the image.
    // TRLC-LINKS: REQ-FW-055
    pub fn words(&mut self, at: u32, n: usize) -> Vec<u32> {
        self.d.read_u32(at, n)
    }

    /// Writes a word at an address of the image, as a wild pointer of a sound can.
    // TRLC-LINKS: REQ-FW-055
    pub fn poke(&mut self, at: u32, w: u32) {
        self.d.write_u32(at, &[w]);
    }

    /// Writes `w` into the buffer of messages, which is free between two of them; its address.
    // TRLC-LINKS: REQ-FW-055
    pub fn lend(&mut self, w: &[u32]) -> u32 {
        self.d.write_u32(self.msgbuf, w);
        self.msgbuf
    }

    /// The first word of a global of the image.
    // TRLC-LINKS: REQ-FW-001, REQ-FW-004
    pub fn peek(&mut self, sym: &str) -> u32 {
        self.global(sym, 1).1[0]
    }

    /// The result of a function of the image and its cycles.
    // TRLC-LINKS: REQ-FW-001
    pub fn call(&mut self, func: &str, args: &[u32]) -> (u32, u64) {
        let (c, r) = self.d.call_ret(func, args).unwrap();
        (r, c)
    }

    /// What a function of the image leaves changed that belongs to its caller ([`regs::changed`]).
    // TRLC-LINKS: REQ-FW-001
    pub fn changed(&mut self, func: &str, args: &[u32]) -> Vec<String> {
        regs::changed(&mut self.d, func, args)
    }

    /// `words` in the memory of messages, and a buffer for the input and the output of a kernel.
    // TRLC-LINKS: REQ-FW-207
    pub fn room_for_a_kernel(&mut self, words: &[u32]) -> (u32, u32, u32) {
        self.d.write_u32(self.msgbuf, words);
        (self.msgbuf, self.bufs[0], self.bufs[2])
    }

    /// Whether the DSP stops in a message ([`Ok`]) or in a function of the image without arguments.
    // TRLC-LINKS: REQ-FW-320
    pub fn stops(&mut self, what: Result<&[u32], &str>) -> bool {
        let (function, args) = match what {
            Ok(m) => {
                self.d.write_u32(self.msgbuf, m);
                ("_shim_msg", vec![self.msgbuf, m.len() as u32])
            }
            Err(function) => (function, vec![]),
        };
        let limit = std::mem::replace(&mut self.d.limit, 3_000_000);
        let done = self.d.call_ret(function, &args);
        self.d.limit = limit;
        done.is_err_and(|e| e.contains(NO_RETURN))
    }

    /// Delivers one message without the idle passes after it; its cycles.
    // TRLC-LINKS: REQ-FW-001, REQ-FW-004
    pub fn msg_cycles(&mut self, m: &[u32]) -> u64 {
        self.d.write_u32(self.msgbuf, m);
        self.call("_shim_msg", &[self.msgbuf, m.len() as u32]).1
    }

    // TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003, REQ-FW-004
    #[track_caller]
    pub fn new() -> Sim {
        static ADDR: OnceLock<([u32; 4], u32, u32)> = OnceLock::new();
        let mut d = run::dsp();
        let &(bufs, msgbuf, argbuf) = ADDR.get_or_init(|| {
            let mut buffer = || alloc(&mut d, CHUNK * BLOCK);
            let bufs = [buffer(), buffer(), buffer(), buffer()];
            (bufs, alloc(&mut d, 512), alloc(&mut d, 8))
        });
        let mut s = Sim {
            d,
            bufs,
            msgbuf,
            argbuf,
            last: 0,
        };
        s.init();
        s
    }
}

impl Default for Sim {
    // TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003, REQ-FW-004
    fn default() -> Self {
        Self::new()
    }
}

impl Engine for Sim {
    // TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003, REQ-FW-004
    fn init(&mut self) {
        self.d.call("_shim_init", &[]).unwrap();
    }
    // TRLC-LINKS: REQ-FW-010
    fn msg(&mut self, m: &[u32]) -> bool {
        self.d.write_u32(self.msgbuf, m);
        let (_, r) = self
            .d
            .call_ret("_shim_msg", &[self.msgbuf, m.len() as u32])
            .unwrap();
        self.d.call("_shim_settle", &[]).unwrap();
        r != 0
    }
    // TRLC-LINKS: REQ-FW-010
    fn take(&mut self) -> Vec<Vec<u32>> {
        let mut v = Vec::new();
        loop {
            let (_, n) = self.d.call_ret("_shim_take", &[self.msgbuf, 512]).unwrap();
            if n == 0 {
                return v;
            }
            v.push(self.d.read_u32(self.msgbuf, n as usize));
        }
    }
    // TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003
    fn run(&mut self, ids: [u32; 4], in0: &[f32], in1: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let nblk = in0.len() / BLOCK;
        let mut o0 = Vec::with_capacity(nblk * BLOCK);
        let mut o1 = Vec::with_capacity(nblk * BLOCK);
        self.last = 0;
        let mut b = 0;
        while b < nblk {
            let k = CHUNK.min(nblk - b);
            let r = b * BLOCK..(b + k) * BLOCK;
            self.d.write_f32(self.bufs[0], &in0[r.clone()]);
            if in1.len() >= r.end {
                self.d.write_f32(self.bufs[1], &in1[r.clone()]);
            }
            let args = [
                k as u32,
                pack(ids),
                self.bufs[0],
                self.bufs[1],
                self.bufs[2],
                self.bufs[3],
            ];
            self.d.write_u32(self.argbuf, &args);
            let c = self.d.call("_shim_runp", &[self.argbuf]).unwrap();
            self.last += c;
            o0.extend(self.d.read_f32(self.bufs[2], k * BLOCK));
            o1.extend(self.d.read_f32(self.bufs[3], k * BLOCK));
            b += k;
        }
        (o0, o1)
    }
    // TRLC-LINKS: REQ-FW-004
    fn run_v(&mut self, nblk: usize, ins: &[(u32, &[f32])], outs: &[u32]) -> Vec<Vec<f32>> {
        // RUNV_MAX input and output buffers and the argument block
        static VADDR: OnceLock<(Vec<u32>, Vec<u32>, u32)> = OnceLock::new();
        let (vin, vout, varg) = VADDR.get_or_init(|| {
            let d = &mut self.d;
            let mut buffers = || (0..RUNV_MAX).map(|_| alloc(d, VCHUNK * BLOCK)).collect();
            (buffers(), buffers(), alloc(d, 3 + 4 * RUNV_MAX))
        });
        runv_check(nblk, ins, outs);
        let mut res = vec![Vec::with_capacity(nblk * BLOCK); outs.len()];
        let mut args = vec![0, ins.len() as u32, outs.len() as u32];
        args.extend(ins.iter().map(|(id, _)| *id));
        args.extend_from_slice(outs);
        args.extend_from_slice(&vin[..ins.len()]);
        args.extend_from_slice(&vout[..outs.len()]);
        self.last = 0;
        let mut b = 0;
        while b < nblk {
            let k = VCHUNK.min(nblk - b);
            let r = b * BLOCK..(b + k) * BLOCK;
            for ((_, x), &a) in ins.iter().zip(vin.iter()) {
                self.d.write_f32(a, &x[r.clone()]);
            }
            args[0] = k as u32;
            self.d.write_u32(*varg, &args);
            let (c, ok) = self.d.call_ret("_shim_runvp", &[*varg]).unwrap();
            assert_eq!(ok, 1, "shim_runv refused ids {:?}", &args[3..]);
            self.last += c;
            for (o, &a) in res.iter_mut().zip(vout.iter()) {
                o.extend(self.d.read_f32(a, k * BLOCK));
            }
            b += k;
        }
        res
    }
    // TRLC-LINKS: REQ-FW-004
    fn cycles(&self) -> u64 {
        self.last
    }
}

/// The host build has static engine state too: one user at a time.
pub struct Host {
    _g: Held<'static, ()>,
}

impl Host {
    // TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003, REQ-FW-004
    #[track_caller]
    pub fn new() -> Host {
        static M: One<()> = One::new(Turn::Host, ());
        let mut h = Host { _g: M.take() };
        h.init();
        h
    }
}

impl Default for Host {
    // TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003, REQ-FW-004
    fn default() -> Self {
        Self::new()
    }
}

impl Engine for Host {
    // TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003, REQ-FW-004
    fn init(&mut self) {
        unsafe { host::shim_init() }
    }
    // TRLC-LINKS: REQ-FW-010
    fn msg(&mut self, m: &[u32]) -> bool {
        unsafe {
            let r = host::shim_msg(m.as_ptr(), m.len() as u32) != 0;
            host::shim_settle();
            r
        }
    }
    // TRLC-LINKS: REQ-FW-010
    fn take(&mut self) -> Vec<Vec<u32>> {
        let mut v = Vec::new();
        let mut buf = vec![0u32; 512];
        loop {
            let n = unsafe { host::shim_take(buf.as_mut_ptr(), 512) };
            if n == 0 {
                return v;
            }
            v.push(buf[..n as usize].to_vec());
        }
    }
    // TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003
    fn run(&mut self, ids: [u32; 4], in0: &[f32], in1: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let nblk = in0.len() / BLOCK;
        let mut o0 = vec![0f32; nblk * BLOCK];
        let mut o1 = vec![0f32; nblk * BLOCK];
        let z = vec![0f32; nblk * BLOCK];
        let i1 = if in1.len() >= nblk * BLOCK { in1 } else { &z };
        unsafe {
            host::shim_run(
                nblk as u32,
                pack(ids),
                in0.as_ptr(),
                i1.as_ptr(),
                o0.as_mut_ptr(),
                o1.as_mut_ptr(),
            )
        };
        (o0, o1)
    }
    // TRLC-LINKS: REQ-FW-004
    fn run_v(&mut self, nblk: usize, ins: &[(u32, &[f32])], outs: &[u32]) -> Vec<Vec<f32>> {
        runv_check(nblk, ins, outs);
        let mut res = vec![vec![0f32; nblk * BLOCK]; outs.len()];
        let mut ids: Vec<u32> = ins.iter().map(|(id, _)| *id).collect();
        ids.extend_from_slice(outs);
        let ip: Vec<*const f32> = ins.iter().map(|(_, x)| x.as_ptr()).collect();
        let op: Vec<*mut f32> = res.iter_mut().map(|o| o.as_mut_ptr()).collect();
        // SAFETY: every pointer covers nblk * BLOCK samples (runv_check), the id and pointer
        // arrays hold n_in + n_out and n_in / n_out entries, and `res` outlives the call.
        let ok = unsafe {
            host::shim_runv(
                nblk as u32,
                ins.len() as u32,
                outs.len() as u32,
                ids.as_ptr(),
                ip.as_ptr(),
                op.as_ptr(),
            )
        };
        assert_eq!(ok, 1, "shim_runv refused ids {ids:?}");
        res
    }
    // TRLC-LINKS: REQ-FW-004
    fn cycles(&self) -> u64 {
        0
    }
}
