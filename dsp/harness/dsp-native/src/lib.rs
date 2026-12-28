// ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
//! The DSP engine built for the PC (`build.rs`: the engine's portable C with `DSP_HOST`, the
//! hardware's memory sizes) as two engine instances joined like the unit's two DSPs: DSP 1
//! takes the converter inputs, its link-out buffers become DSP 2's link-in buffers in the same
//! block, DSP 2 drives the converter outputs (docs/dsp-io.md: input slot k is buffer in<k>,
//! output slot k is buffer out<k>). Messages are the host link's (docs/dsp-protocol.md), one
//! message at a time without the link's framing.
//!
//! For real-time front ends (UX tests), not for evidence: no cycle timing, no link latency,
//! no DMA; the reference stays the engine image on the simulated DSPs.
//!
//! The engine keeps its state in C globals, so each instance is its own copy of the shared
//! library, loaded with `dlopen` (`RTLD_LOCAL`) from a private file name.

use std::collections::VecDeque;
use std::ffi::{c_char, c_int, c_void, CStr, CString};

/// Samples per block (include/dsp.h DSP_BLOCK).
pub const BLOCK: usize = 32;
/// Buffer ids (include/dsp.h).
pub const BUF_HW_IN: u32 = 2;
pub const BUF_HW_OUT: u32 = 18;
pub const BUF_LINK_IN: u32 = 50;
pub const BUF_LINK_OUT: u32 = 66;
pub const LINK_CH: u32 = 16;

#[link(name = "dl")]
extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
}
const RTLD_NOW: c_int = 2;

type FnInit = unsafe extern "C" fn();
type FnMsg = unsafe extern "C" fn(*const u32, u32) -> u32;
type FnTake = unsafe extern "C" fn(*mut u32, u32) -> u32;
type FnBuf = unsafe extern "C" fn(u32) -> *mut f32;
type FnBlock = unsafe extern "C" fn();

/// One engine instance (one DSP).
#[derive(Debug)]
// ENGMODEL-LINKS: IF-FW-BLOCK-API
pub struct Engine {
    msg: FnMsg,
    take: FnTake,
    buf: FnBuf,
    block: FnBlock,
    /// Messages the engine asked to retry, in order.
    pending: VecDeque<Vec<u32>>,
}

// SAFETY: an instance's C state is only reached through `&mut Engine`; the library copy is
// private to it (nothing else calls into it).
unsafe impl Send for Engine {}

// TRLC-LINKS: REQ-FW-001, REQ-FW-051
fn dl_error() -> String {
    // SAFETY: dlerror returns null or a NUL-terminated string valid until the next dl call.
    unsafe {
        let e = dlerror();
        if e.is_null() {
            "unknown dlopen error".into()
        } else {
            CStr::from_ptr(e).to_string_lossy().into_owned()
        }
    }
}

impl Engine {
    /// Load a private copy of the engine library (`tag` makes its file name unique).
    // TRLC-LINKS: REQ-FW-001, REQ-FW-051
    pub fn load(tag: &str) -> Result<Self, String> {
        let lib = env!("DSP_NATIVE_LIB");
        let copy = std::env::temp_dir().join(format!("dsp-native-{}-{tag}.so", std::process::id()));
        std::fs::copy(lib, &copy).map_err(|e| format!("{lib}: {e}"))?;
        let path = CString::new(copy.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
        // SAFETY: a valid C string; the library's initialisers are plain C (no constructors
        // with side effects outside the library).
        let h = unsafe { dlopen(path.as_ptr(), RTLD_NOW) };
        let _ = std::fs::remove_file(&copy);
        if h.is_null() {
            return Err(dl_error());
        }
        let sym = |name: &str| -> Result<*mut c_void, String> {
            let n = CString::new(name).unwrap();
            // SAFETY: h is a live handle from dlopen, n a valid C string.
            let p = unsafe { dlsym(h, n.as_ptr()) };
            if p.is_null() {
                Err(format!("{name}: {}", dl_error()))
            } else {
                Ok(p)
            }
        };
        // SAFETY: the symbols are the C functions of c/ux_shim.c with exactly these signatures.
        let e = unsafe {
            let init: FnInit = std::mem::transmute::<*mut c_void, FnInit>(sym("ux_init")?);
            let e = Engine {
                msg: std::mem::transmute::<*mut c_void, FnMsg>(sym("ux_msg")?),
                take: std::mem::transmute::<*mut c_void, FnTake>(sym("ux_take")?),
                buf: std::mem::transmute::<*mut c_void, FnBuf>(sym("ux_buf")?),
                block: std::mem::transmute::<*mut c_void, FnBlock>(sym("ux_block")?),
                pending: VecDeque::new(),
            };
            init();
            e
        };
        Ok(e)
    }

    /// Queue one host message (op word, target, operands); delivered at once unless earlier
    /// ones still wait.
    // TRLC-LINKS: REQ-FW-010
    // ENGMODEL-LINKS: IF-FW-DSP-LINK, DO-FW-LINK-MESSAGE
    pub fn send(&mut self, m: Vec<u32>) {
        self.pending.push_back(m);
        self.deliver();
    }

    // TRLC-LINKS: REQ-FW-010
    fn deliver(&mut self) {
        while let Some(m) = self.pending.front() {
            // SAFETY: m is a live slice of m.len() words.
            let ok = unsafe { (self.msg)(m.as_ptr(), m.len() as u32) };
            if ok == 0 {
                break; // the engine is busy (a graph fade): again after the next block
            }
            self.pending.pop_front();
        }
    }

    /// Every queued report: (id, payload).
    // TRLC-LINKS: REQ-FW-010
    pub fn take(&mut self) -> Vec<(u32, Vec<u32>)> {
        let mut out = Vec::new();
        let mut b = vec![0u32; 4096];
        loop {
            // SAFETY: b has b.len() writable words.
            let n = unsafe { (self.take)(b.as_mut_ptr(), b.len() as u32) } as usize;
            if n < 2 {
                break;
            }
            let len = (b[1] as usize).min(n - 2);
            out.push((b[0], b[2..2 + len].to_vec()));
        }
        out
    }

    /// One block buffer.
    // TRLC-LINKS: REQ-FW-004
    // ENGMODEL-LINKS: DO-FW-AUDIO-BLOCK
    pub fn buf(&mut self, id: u32) -> &mut [f32; BLOCK] {
        // SAFETY: ux_buf returns g_buf[id], DSP_BLOCK floats that live as long as the library,
        // or null for a bad id (checked); &mut self keeps the access exclusive.
        unsafe {
            let p = (self.buf)(id);
            assert!(!p.is_null(), "buffer {id}");
            &mut *p.cast::<[f32; BLOCK]>()
        }
    }

    /// One audio block, then retry waiting messages.
    // TRLC-LINKS: REQ-FW-004
    pub fn block(&mut self) {
        // SAFETY: plain C entry point without arguments.
        unsafe { (self.block)() };
        self.deliver();
    }
}

/// The two DSPs.
#[derive(Debug)]
pub struct Pair {
    pub dsp: [Engine; 2],
}

/// Output of one block: main L/R and phones L/R (converter output slots 6-9).
#[derive(Debug)]
// ENGMODEL-LINKS: DO-FW-AUDIO-BLOCK
pub struct BlockOut {
    pub main: [[f32; BLOCK]; 2],
    pub phones: [[f32; BLOCK]; 2],
}

impl Pair {
    // TRLC-LINKS: REQ-FW-001, REQ-FW-051
    pub fn new() -> Result<Self, String> {
        Ok(Pair {
            dsp: [Engine::load("dsp1")?, Engine::load("dsp2")?],
        })
    }

    /// One block: `guitar` into converter inputs 6 and 7 (guitar low/high) of DSP 1.
    // TRLC-LINKS: REQ-FW-001, REQ-FW-056
    pub fn block(&mut self, guitar: &[f32; BLOCK]) -> BlockOut {
        let [d1, d2] = &mut self.dsp;
        *d1.buf(BUF_HW_IN + 6) = *guitar;
        *d1.buf(BUF_HW_IN + 7) = *guitar;
        d1.block();
        for c in 0..LINK_CH {
            let x = *d1.buf(BUF_LINK_OUT + c);
            *d2.buf(BUF_LINK_IN + c) = x;
        }
        d2.block();
        BlockOut {
            main: [*d2.buf(BUF_HW_OUT + 6), *d2.buf(BUF_HW_OUT + 7)],
            phones: [*d2.buf(BUF_HW_OUT + 8), *d2.buf(BUF_HW_OUT + 9)],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(op: u32, target: u32, operands: &[u32]) -> Vec<u32> {
        let mut m = vec![op << 24 | operands.len() as u32, target];
        m.extend_from_slice(operands);
        m
    }

    #[test]
    // TRLC-LINKS: REQ-FW-051, REQ-FW-010
    fn two_instances_answer_hello_with_their_own_number() {
        let mut p = Pair::new().unwrap();
        // OP_HELLO (0x01): tag word, then the DSP number
        for (k, d) in p.dsp.iter_mut().enumerate() {
            d.send(msg(0x01, 0xFFFF_FFFF, &[0, k as u32 + 1]));
        }
        for (k, d) in p.dsp.iter_mut().enumerate() {
            let r = d.take();
            let hello = r.iter().find(|(id, _)| *id == 0x01).expect("HELLO report");
            // word 1: the DSP number this instance took (instances do not share state)
            assert_eq!(hello.1[1], k as u32 + 1);
            assert_eq!(hello.1[2], BLOCK as u32);
        }
        // blocks run without a graph (silence)
        let out = p.block(&[0.25; BLOCK]);
        assert!(out.main[0].iter().all(|x| x.is_finite()));
    }
}
