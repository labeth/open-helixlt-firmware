// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! A library item as a DSP gets it, read from the drive piece by piece.
use super::wire::res;
use crate::files::{File, Files};
use crate::module::{Body, Ir, Item, Span};
use crate::preset::ItemId;
use alloc::vec::Vec;

/// Data words of one RES_DATA message.
pub const CHUNK: u32 = 240;

#[derive(Clone, Debug, PartialEq)]
pub struct Want {
    pub item: ItemId,
    /// Resource kind.
    pub kind: u32,
    pub words: u32,
    file: File,
    at: u32,
    /// Where the scale of 16-bit samples is.
    q15: Option<u32>,
}

impl Want {
    // TRLC-LINKS: REQ-FW-410
    pub fn is_module(&self) -> bool {
        self.kind == res::MODULE
    }
    /// What DSP `dsp` (0, 1) gets of an item: a sound module's image, an impulse response's
    /// samples, a whole model.
    // TRLC-LINKS: REQ-FW-260, REQ-FW-261, REQ-FW-271
    pub fn new(i: &Item, dsp: usize) -> Want {
        let whole = Span {
            at: 0,
            len: i.file.size,
        };
        let (kind, span) = match &i.body {
            Body::Ir(ir) => return Want::ir(i, ir),
            Body::Module(m) => (res::MODULE, m.image_for(dsp).span),
            Body::Model => (res::MODEL, whole),
        };
        Want {
            item: i.id,
            kind,
            words: span.len.div_ceil(4),
            file: i.file.clone(),
            at: span.at,
            q15: None,
        }
    }
    /// The first channel's samples.
    // TRLC-LINKS: REQ-FW-261
    fn ir(i: &Item, ir: &Ir) -> Want {
        let scales = 4 * ir.channels * ir.q15 as u32;
        Want {
            item: i.id,
            kind: res::IR,
            words: ir.samples,
            file: i.file.clone(),
            at: ir.data.at + scales,
            q15: ir.q15.then_some(ir.data.at),
        }
    }
}

/// Bytes that one access to the drive takes into memory: about as quick as a single sector, and
/// several messages of data.
const WINDOW: u32 = 4096;
const SECTOR: u32 = 512;

/// An item on its way to a DSP, and the part of its file that is in memory.
#[derive(Clone, Debug)]
pub struct Source {
    pub want: Want,
    /// The factor of 16-bit samples.
    scale: f32,
    /// Where in the file the window begins.
    start: u32,
    window: Vec<u8>,
}

impl Source {
    // TRLC-LINKS: REQ-FW-260
    pub fn new(want: Want) -> Self {
        Source {
            want,
            scale: 0.0,
            start: 0,
            window: Vec::new(),
        }
    }

    /// Words `from..` of the item, at most [`CHUNK`]; the first ones come first. Data that
    /// cannot be read becomes zeros, which the DSP's checks refuse.
    // TRLC-LINKS: REQ-FW-260, REQ-FW-261
    pub fn read(&mut self, from: u32, files: &mut impl Files) -> Vec<u32> {
        let n = (self.want.words - from).min(CHUNK);
        let Some(scale_at) = self.want.q15 else {
            let word = |c: &[u8]| u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
            let b = self.bytes((self.want.at + 4 * from, 4 * n), files);
            return b.chunks_exact(4).map(word).collect();
        };
        if from == 0 {
            let b = self.bytes((scale_at, 4), files);
            self.scale = f32::from_le_bytes([b[0], b[1], b[2], b[3]]) / 32767.0;
        }
        let scale = self.scale;
        let sample = |c: &[u8]| (i16::from_le_bytes([c[0], c[1]]) as f32 * scale).to_bits();
        let b = self.bytes((self.want.at + 2 * from, 2 * n), files);
        b.chunks_exact(2).map(sample).collect()
    }

    /// `len` bytes of the file from byte `at`; zeros behind its end, or when it cannot be read.
    // TRLC-LINKS: REQ-FW-260, REQ-FW-298
    fn bytes(&mut self, (at, len): (u32, u32), files: &mut impl Files) -> Vec<u8> {
        let end = self.start + self.window.len() as u32;
        if at < self.start || at + len > end {
            self.fill(at, files);
        }
        let skip = (at - self.start) as usize;
        let there = self.window.iter().skip(skip).copied();
        there
            .chain(core::iter::repeat(0))
            .take(len as usize)
            .collect()
    }

    /// Move the window to the sector of byte `at`.
    // TRLC-LINKS: REQ-FW-298
    fn fill(&mut self, at: u32, files: &mut impl Files) {
        self.start = at - at % SECTOR;
        let there = self.want.file.size.saturating_sub(self.start);
        self.window.resize(there.min(WINDOW) as usize, 0);
        let read = files.read(&self.want.file, self.start, &mut self.window);
        if read.is_err() {
            self.window.clear();
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::files::Kind;
    use crate::fixture::{self, MemFiles};
    use crate::library::tests::scanned;
    use soundpack::ir::{Ir as IrFile, SampleType};

    /// `n` made-up items of `words` words in one file.
    // TRLC-LINKS: REQ-FW-260
    pub fn wants(files: &mut MemFiles, n: u8, words: u32) -> Vec<Want> {
        let file = files.add(Kind::Model, &alloc::vec![7; 4 * words as usize]);
        let want = |i: u8| Want {
            item: [i; 16],
            kind: res::MODEL,
            words,
            file: file.clone(),
            at: 0,
            q15: None,
        };
        (0..n).map(want).collect()
    }

    // TRLC-LINKS: REQ-FW-261
    fn samples(file: &[u8]) -> Vec<f32> {
        let mut files = MemFiles::default();
        files.add(Kind::Ir, file);
        let l = scanned(&mut files);
        let mut s = Source::new(Want::new(&l.items()[0], 0));
        let all = (0..s.want.words).step_by(CHUNK as usize);
        let all = all.flat_map(|at| s.read(at, &mut files));
        all.map(f32::from_bits).collect()
    }

    #[test]
    // TRLC-LINKS: REQ-FW-261
    fn impulse_responses_of_both_sample_types_are_read() {
        let file = fixture::ir("Bright", 512);
        let s = samples(&file);
        assert_eq!((s.len(), s[0], s[256]), (512, 1.0, 0.5));
        let mut ir = IrFile::from_bytes(&file).unwrap();
        ir.header.sample_type = SampleType::Q15;
        ir.channels
            .push(ir.channels[0].iter().map(|x| -x).collect());
        let q = samples(&ir.to_bytes().unwrap());
        assert!(s.iter().zip(&q).all(|(a, b)| (a - b).abs() < 1e-4));
        assert_eq!(q.len(), 512);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-293
    fn a_long_impulse_response_is_sent_whole() {
        let s = samples(&fixture::ir("Room", 100_000));
        assert_eq!((s.len(), s[50_000]), (100_000, 0.5));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-298
    fn one_access_to_the_drive_gets_several_pieces() {
        let mut files = MemFiles::default();
        let mut s = Source::new(wants(&mut files, 1, 10 * CHUNK).remove(0));
        for k in 0..10 {
            assert_eq!(s.read(k * CHUNK, &mut files), [0x0707_0707; CHUNK as usize]);
        }
        // 9600 bytes, and the windows begin at the sector of the piece that is missing
        assert_eq!(files.reads, 3);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-260, REQ-FW-298
    fn a_piece_that_cannot_be_read_is_zero_and_read_again_the_next_time() {
        let mut files = MemFiles::default();
        let mut s = Source::new(wants(&mut files, 1, 10 * CHUNK).remove(0));
        files.away = true;
        assert_eq!(s.read(0, &mut files), [0; CHUNK as usize]);
        files.away = false;
        assert_eq!(s.read(0, &mut files), [0x0707_0707; CHUNK as usize]);
    }
}
