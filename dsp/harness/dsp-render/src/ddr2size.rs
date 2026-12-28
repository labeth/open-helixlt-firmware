// ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
//! A DDR2 part of a given size: data addresses past its end alias back into it (the address
//! bits it does not decode are ignored), so the engine's boot-time size probe can be tested
//! (`--ddr2-mib N`). The storage is the simulator's `Ddr2X16`; 32-bit data words are aliased
//! (the engine's data and its probe); code fetches pass through (the engine's code is near
//! the start of DDR2, inside any part it can run on).
use board::dsp::Ddr2;
use sharc::mem::{ExtMem, Width};

const BASE: u32 = 0x0020_0000; // first DDR2 data word (bank 0)

#[derive(Clone)]
pub struct SizedDdr2 {
    inner: Ddr2,
    words: u32, // 32-bit words in the part (a power of two)
}

impl SizedDdr2 {
    // TRLC-LINKS: REQ-FW-057
    pub fn new(mib: u32) -> Self {
        SizedDdr2 {
            inner: Ddr2::default(),
            words: mib << 18,
        }
    }
    // TRLC-LINKS: REQ-FW-057
    fn alias(&self, addr: u32, w: Width) -> u32 {
        match w {
            Width::W32 if addr >= BASE => BASE + ((addr - BASE) & (self.words - 1)),
            _ => addr,
        }
    }
}

impl ExtMem for SizedDdr2 {
    // TRLC-LINKS: REQ-FW-057
    fn read(&mut self, addr: u32, w: Width) -> Option<u64> {
        let a = self.alias(addr, w);
        self.inner.read(a, w)
    }
    // TRLC-LINKS: REQ-FW-057
    fn write(&mut self, addr: u32, w: Width, v: u64) -> bool {
        let a = self.alias(addr, w);
        self.inner.write(a, w, v)
    }
    // TRLC-LINKS: REQ-FW-057
    fn fetch(&mut self, addr: u32, visa: bool) -> Option<u64> {
        self.inner.fetch(addr, visa)
    }
    // TRLC-LINKS: REQ-FW-057
    fn box_clone(&self) -> Box<dyn ExtMem> {
        Box::new(self.clone())
    }
    // TRLC-LINKS: REQ-FW-057
    fn code_gen(&self) -> Option<u64> {
        self.inner.code_gen()
    }
    // TRLC-LINKS: REQ-FW-057
    fn mark_code(&mut self, addr: u32, visa: bool, size: u32) {
        self.inner.mark_code(addr, visa, size)
    }
}
