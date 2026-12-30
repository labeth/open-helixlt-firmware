// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! For tests and the PC tools: a library in memory and the files of made-up items. They hold
//! no real sound; the engine is never given them.
use crate::files::{File, FileError, Files, Folder, Kind, Listing, Place, Search};
use alloc::vec::Vec;
use ohfw_screen::samples::Sample;
use ohfw_screen::ui::{F_INT, F_MODEL};
use ohfw_store::fat::Volume;
use ohfw_store::{BlockDev, Error, SECTOR};
use soundpack::container::{Container, ContainerBuilder};
use soundpack::dspx::{Base, Image, Reloc};
use soundpack::licence::Provenance;
use soundpack::meta::Meta;
use soundpack::model::{Activation, Arch, LayerArray, ModelInfo, WaveNet};
use soundpack::module::{Module, Param, Signature, Size};

/// The licence record of a made-up item.
// TRLC-LINKS: REQ-FW-252
fn licence(title: &str) -> Provenance {
    Provenance {
        spdx: "GPL-3.0-or-later".into(),
        title: title.into(),
        author: "Test".into(),
        redistributable: true,
        ..Provenance::default()
    }
}

/// A DSP image that passes the format's checks: one instruction, its class and the table of the parameters.
// TRLC-LINKS: REQ-FW-252
fn image((n_in, n_out): (u32, u32), params: &[Param]) -> Image {
    let n_params = params.len() as u32;
    let mut data = alloc::vec![0u32; 12];
    data[1..6].copy_from_slice(&[n_in, n_out, n_params, 12, 64]);
    data.extend(params.iter().flat_map(|p| {
        [
            p.min.to_bits(),
            p.max.to_bits(),
            p.default.to_bits(),
            p.flags,
        ]
    }));
    let reloc = |base, offset| Reloc {
        ty: 1,
        base,
        in_code: false,
        offset,
    };
    Image {
        code: alloc::vec![0; 100],
        data,
        bss: 8,
        relocs: alloc::vec![
            reloc(Base::Data, 4),
            reloc(Base::Code, 6),
            reloc(Base::Code, 7),
            reloc(Base::Code, 8),
        ],
        state_int: 64,
        n_in,
        n_out,
        n_params,
        ..Image::default()
    }
}

/// The sound module of a sample description, with a preset "Loud" that sets every
/// control to the top.
// TRLC-LINKS: REQ-FW-252
pub fn module(s: &Sample) -> Module {
    let ctls: Vec<_> = s.params().collect();
    let words = |c: &[u8]| u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
    let parm = s.parm();
    let params = parm.chunks_exact(20).map(|p| {
        let f = |i: usize| f32::from_bits(words(&p[4 * i..]));
        Param {
            min: f(0),
            max: f(1),
            default: f(2),
            step: f(3),
            flags: words(&p[16..]),
        }
    });
    let params: Vec<Param> = params.collect();
    let mut meta = Meta::new();
    meta.set("name", s.name);
    meta.set("module", s.module);
    meta.set("version", "1.0.0");
    let top = ctls
        .iter()
        .map(|c| alloc::format!(r#""{}":{}"#, c.label, c.range[1]));
    let top: Vec<_> = top.collect();
    let presets = (!top.is_empty()).then(|| {
        alloc::format!(
            r#"{{"v":1,"module":"{}","presets":[{{"name":"Loud","params":{{{}}}}}]}}"#,
            s.module,
            top.join(",")
        )
    });
    Module {
        class: s.class,
        emits: if s.class == 14 { 1 } else { 0 },
        cycles: s.cycles,
        cycles_bound: 0,
        experimental: false,
        unfinished: false,
        size: Size::Normal,
        ir_samples: 0,
        block_size: 32,
        image: image(s.io, &params),
        second: None,
        params,
        ui: s.uijs(),
        presets,
        source: None,
        meta,
        provenance: licence(s.name),
        signature: None,
    }
}

/// The file of a module.
// TRLC-LINKS: REQ-FW-252
pub fn file(m: &Module) -> Vec<u8> {
    m.to_bytes().unwrap_or_default()
}

/// `file` with chunk `tag` changed and every checksum right.
// TRLC-LINKS: REQ-FW-252
pub fn changed(file: &[u8], tag: &[u8; 4], change: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let Ok(c) = Container::parse(file) else {
        return Vec::new();
    };
    let mut new = c.chunk(tag).unwrap_or_default().to_vec();
    change(&mut new);
    let mut out = ContainerBuilder::new(c.kind);
    for c in &c.chunks {
        let data = if c.tag == *tag { &new } else { c.data };
        out.push(c.tag, data.to_vec());
    }
    out.build()
}

/// The file of a whole-unit module called `title`: `m` for DSP 1 and a second image, stereo in
/// and out, for DSP 2.
// TRLC-LINKS: REQ-FW-271
pub fn whole_unit(m: Module, title: &str) -> Vec<u8> {
    whole_unit_of(m, title, (2, 2))
}

/// The same with these inputs and outputs of the part on DSP 2.
// TRLC-LINKS: REQ-FW-271
pub fn whole_unit_of(mut m: Module, title: &str, io: (u32, u32)) -> Vec<u8> {
    m.provenance.title = title.into();
    let second = image(io, &m.params);
    let one = changed(&file(&m), b"MXHD", |h| {
        (h[8], h[48]) = (io.1 as u8, 2 << 1);
    });
    let mut out = ContainerBuilder::new(soundpack::Kind::Module);
    let chunks = Container::parse(&one).map(|c| c.chunks);
    for c in chunks.into_iter().flatten() {
        out.push(c.tag, c.data.to_vec());
        if c.tag == *b"DSPX" {
            out.push(c.tag, second.encode().unwrap_or_default());
        }
    }
    out.build()
}

/// `m` signed with the key of `seed`.
// TRLC-LINKS: REQ-FW-253
pub fn signed(mut m: Module, seed: u8) -> Module {
    let pair = ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new([seed; 32]));
    let digest = m.digest().unwrap_or_default();
    m.signature = Some(Signature {
        key: *pair.pk,
        signature: *pair.sk.sign(digest, None),
    });
    m
}

/// The file of an impulse response with a decaying ramp of `n` samples.
// TRLC-LINKS: REQ-FW-261
pub fn ir(title: &str, n: usize) -> Vec<u8> {
    let ir = soundpack::ir::Ir {
        header: Default::default(),
        channels: alloc::vec![(0..n).map(|i| 1.0 - i as f32 / n as f32).collect()],
        meta: Meta::new(),
        provenance: licence(title),
    };
    ir.to_bytes().unwrap_or_default()
}

/// An array of layers: inputs, outputs of its head, channels.
// TRLC-LINKS: REQ-FW-261
fn layers((ins, head, channels): (u32, u32, u32), dilations: &[u32]) -> LayerArray {
    LayerArray {
        input_size: ins,
        condition_size: 1,
        head_size: head,
        channels,
        kernel_size: 3,
        dilations: dilations.to_vec(),
        activation: Activation::Tanh,
        gated: false,
        head_bias: head == 1,
    }
}

/// The shape of a neural model with arrays of `first` and `second` channels.
// TRLC-LINKS: REQ-FW-261
pub fn wave_net(first: u32, second: u32) -> Arch {
    let short = [1, 2, 4, 8, 16, 32, 64];
    let long = [128, 256, 512, 1, 2, 4, 8, 16, 32, 64, 128, 256, 512];
    Arch::WaveNet(WaveNet {
        arrays: alloc::vec![
            layers((1, second, first), &short),
            layers((first, 1, second), &long),
        ],
        head_scale: 0.02,
    })
}

/// The smaller shape of the two that the tests use.
// TRLC-LINKS: REQ-FW-261
pub fn nano() -> Arch {
    wave_net(4, 2)
}

/// The larger one.
// TRLC-LINKS: REQ-FW-261
pub fn feather() -> Arch {
    wave_net(8, 4)
}

/// The file of a neural model of the small shape.
// TRLC-LINKS: REQ-FW-261
pub fn model(title: &str) -> Vec<u8> {
    model_of(title, nano())
}

/// The file of a neural model.
// TRLC-LINKS: REQ-FW-261
pub fn model_of(title: &str, arch: Arch) -> Vec<u8> {
    let info = ModelInfo {
        header: Default::default(),
        meta: Meta::new(),
        provenance: licence(title),
    };
    let weights = arch.expected_tensors();
    let weights = weights
        .iter()
        .map(|s| alloc::vec![0.5; s.elems()])
        .collect();
    let model = soundpack::model::Model::from_f32(info, arch, weights);
    let file = model.and_then(|m| m.to_bytes());
    file.unwrap_or_default()
}

/// The module of `s`, whose first control takes an item, with a model there.
// TRLC-LINKS: REQ-FW-288
pub fn capture(s: &Sample, cycles: u32) -> Module {
    let mut m = module(s);
    m.cycles = cycles;
    m.params[0].flags = F_MODEL | F_INT;
    m.image = image(s.io, &m.params);
    m
}

/// A library in memory with every sample module and two impulse responses.
// TRLC-LINKS: REQ-FW-250
pub fn library() -> MemFiles {
    let mut m = MemFiles::default();
    for s in ohfw_screen::samples::ALL {
        m.add(Kind::Module, &file(&module(s)));
    }
    m.add(Kind::Ir, &ir("Bright 2x12", 512));
    m.add(Kind::Ir, &ir("Warm 1x15", 2048));
    m
}

/// Take all free clusters of a volume, but those for which `leave` holds, as files of the user do.
// TRLC-LINKS: REQ-FW-250
pub fn fill_drive<D: BlockDev>(dev: &mut D, leave: impl Fn(u32) -> bool) -> Result<(), Error> {
    let g = Volume::mount(dev)?.g;
    for s in 0..g.fat_sectors {
        let mut b = [0u8; SECTOR];
        dev.read(g.reserved + s, &mut b)?;
        let clusters = (s * (SECTOR / 4) as u32..).zip(b.chunks_exact_mut(4));
        let free = clusters.filter(|(c, e)| *e == [0; 4] && !leave(*c));
        free.for_each(|(_, e)| e.copy_from_slice(&0x0FFF_FFFFu32.to_le_bytes()));
        for fat in 0..g.fats {
            dev.write(g.reserved + fat * g.fat_sectors + s, &b)?;
        }
    }
    Ok(())
}

/// Files in memory.
#[derive(Debug)]
pub struct MemFiles {
    pub files: Vec<(File, Vec<u8>)>,
    reserved: Vec<(File, Vec<u8>)>,
    next: u32,
    pub away: bool,
    /// Free bytes.
    pub free: u32,
    /// Accesses that read.
    pub reads: u32,
    /// Steps that the next search for space takes before its last one.
    pub search_steps: u32,
    /// The most bytes written at once.
    pub largest: usize,
    /// Writes that work before one fails.
    pub fail_after: Option<u32>,
}

impl Default for MemFiles {
    // TRLC-LINKS: REQ-FW-250
    fn default() -> Self {
        MemFiles {
            files: Vec::new(),
            reserved: Vec::new(),
            next: 0,
            away: false,
            free: 64 << 20,
            reads: 0,
            search_steps: 0,
            largest: 0,
            fail_after: None,
        }
    }
}

impl MemFiles {
    /// Put a file into its folder.
    // TRLC-LINKS: REQ-FW-250
    pub fn add(&mut self, kind: Kind, data: &[u8]) -> File {
        let f = self.new_file(kind, data.len() as u32);
        self.files.push((f.clone(), data.to_vec()));
        f
    }
    // TRLC-LINKS: REQ-FW-250
    fn new_file(&mut self, kind: Kind, size: u32) -> File {
        self.next += 1;
        File {
            kind,
            name: alloc::format!("ITEM{:04}.{}", self.next, kind.extension()),
            size,
            runs: alloc::vec![(self.next * 4096, size.div_ceil(512))],
            rest: 0,
            at: (self.next, 0),
            before: [0; 2],
        }
    }
    // TRLC-LINKS: REQ-FW-250
    fn there(&self) -> Result<(), FileError> {
        if self.away {
            Err(FileError::Away)
        } else {
            Ok(())
        }
    }
}

/// Calls of [`Files::commit`] and [`Files::delete`] before the one that ends it.
const PARTS: usize = 2;
/// Files that a step lists.
const FILES_A_STEP: usize = 16;

impl Files for MemFiles {
    // TRLC-LINKS: REQ-FW-250
    fn list(&mut self, l: &mut Listing) -> Result<Option<Vec<File>>, FileError> {
        self.there()?;
        let of = self.files.iter().filter(|(f, _)| f.kind == l.kind);
        let some = of.skip(l.files).take(FILES_A_STEP);
        let some = some.map(|(f, _)| File {
            runs: Vec::new(),
            ..f.clone()
        });
        let some: Vec<_> = some.collect();
        l.files += some.len();
        Ok((!some.is_empty()).then_some(some))
    }
    // TRLC-LINKS: REQ-FW-250
    fn locate(&mut self, f: &mut File, _: u32) -> Result<bool, FileError> {
        if f.runs.is_empty() {
            let mut all = self.files.iter().chain(&self.reserved);
            let (g, _) = all.find(|(g, _)| g.at == f.at).ok_or(FileError::Io)?;
            f.runs.clone_from(&g.runs);
        }
        Ok(true)
    }
    // TRLC-LINKS: REQ-FW-250
    fn read(&mut self, f: &File, at: u32, buf: &mut [u8]) -> Result<(), FileError> {
        self.reads += 1;
        self.there()?;
        let mut all = self.files.iter().chain(&self.reserved);
        let (_, d) = all.find(|(g, _)| g.runs == f.runs).ok_or(FileError::Io)?;
        let at = at as usize;
        let d = d.get(at..at + buf.len()).ok_or(FileError::Io)?;
        buf.copy_from_slice(d);
        Ok(())
    }
    // TRLC-LINKS: REQ-FW-251, REQ-FW-352
    fn search(&mut self, s: &mut Search) -> Result<bool, FileError> {
        self.there()?;
        if self.search_steps > 0 {
            self.search_steps -= 1;
            return Ok(false);
        }
        s.found = self.free;
        if let Some(n) = s.bytes.filter(|n| *n <= self.free) {
            let f = self.new_file(Kind::Module, n);
            s.runs = f.runs.clone();
            self.reserved = alloc::vec![(f, alloc::vec![0; n as usize])];
        }
        Ok(true)
    }
    // TRLC-LINKS: REQ-FW-251
    fn write(&mut self, f: &File, at: u32, data: &[u8]) -> Result<(), FileError> {
        self.there()?;
        self.largest = self.largest.max(data.len());
        let left = self.fail_after.take();
        if left == Some(0) {
            return Err(FileError::Io);
        }
        self.fail_after = left.map(|n| n - 1);
        let mut all = self.reserved.iter_mut();
        let (_, d) = all.find(|(g, _)| g.runs == f.runs).ok_or(FileError::Io)?;
        let at = at as usize;
        let d = d.get_mut(at..at + data.len()).ok_or(FileError::Io)?;
        d.copy_from_slice(data);
        Ok(())
    }
    // TRLC-LINKS: REQ-FW-251
    fn commit(
        &mut self,
        f: &File,
        (_, part): (&Folder, usize),
    ) -> Result<Option<Place>, FileError> {
        self.there()?;
        if part < PARTS {
            return Ok(None);
        }
        let i = self.reserved.iter().position(|(g, _)| g.runs == f.runs);
        let (g, d) = self.reserved.remove(i.ok_or(FileError::Io)?);
        self.files.push((
            File {
                at: g.at,
                ..f.clone()
            },
            d,
        ));
        Ok(Some(g.at))
    }
    // TRLC-LINKS: REQ-FW-254
    fn delete(&mut self, f: &File, part: usize) -> Result<bool, FileError> {
        self.there()?;
        self.files.retain(|(g, _)| g.runs != f.runs);
        Ok(part == PARTS)
    }
}
