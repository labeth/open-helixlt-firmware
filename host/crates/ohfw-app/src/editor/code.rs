// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Writing payloads (`docs/editor-protocol-impl.md` §1).
use alloc::vec::Vec;

#[derive(Debug, Default)]
pub struct Wr(pub Vec<u8>);

impl Wr {
    // TRLC-LINKS: REQ-FW-012
    pub fn raw(&mut self, b: &[u8]) -> &mut Self {
        self.0.extend_from_slice(b);
        self
    }
    // TRLC-LINKS: REQ-FW-012
    pub fn u8(&mut self, v: u8) -> &mut Self {
        self.raw(&[v])
    }
    // TRLC-LINKS: REQ-FW-012
    pub fn u16(&mut self, v: u16) -> &mut Self {
        self.raw(&v.to_le_bytes())
    }
    // TRLC-LINKS: REQ-FW-012
    pub fn u32(&mut self, v: u32) -> &mut Self {
        self.raw(&v.to_le_bytes())
    }
    // TRLC-LINKS: REQ-FW-012
    pub fn f32(&mut self, v: f32) -> &mut Self {
        self.raw(&v.to_le_bytes())
    }
    // TRLC-LINKS: REQ-FW-012
    pub fn str(&mut self, v: &str) -> &mut Self {
        self.u16(v.len() as u16).raw(v.as_bytes())
    }
    // TRLC-LINKS: REQ-FW-012
    pub fn bytes(&mut self, v: &[u8]) -> &mut Self {
        self.u32(v.len() as u32).raw(v)
    }
    /// The number of items, then each of them.
    // TRLC-LINKS: REQ-FW-012
    pub fn list<T>(&mut self, items: impl Iterator<Item = T>, f: impl Fn(&mut Wr, T)) -> &mut Self {
        let mut all = Wr::default();
        let n = items.map(|i| f(&mut all, i)).count();
        self.u16(n as u16).raw(&all.0)
    }
}
