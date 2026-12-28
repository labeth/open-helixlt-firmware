// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Verification of a library file in small pieces: the container's checksums, the item id, the
//! module header, the user interface, the licence and the signature. A file is never held in
//! memory as a whole; only its small chunks are.
use crate::files::{File, Files, Kind, Run};
use crate::format::{maker_mark, name_mark, Held, Key};
use crate::preset::{ItemId, MAX_BLOCKS};
use alloc::string::String;
use alloc::vec::Vec;
use ohfw_screen::theme::class_name;
use ohfw_screen::ui::{ModuleUi, Param};
use soundpack::container::{DIR_ENTRY_LEN, HEADER_LEN};
use soundpack::crc32::Crc32;
use soundpack::dspx::{self, MAX_WORDS};
use soundpack::licence::Provenance;
use soundpack::limits;
use soundpack::meta::Meta;
use soundpack::model::Arch;
use soundpack::module::{MAX_PRESETS, MAX_SOURCE, MAX_UI};
use soundpack::sha256::Sha256;

/// Bytes read and hashed in one step.
pub const PIECE: usize = 2048;
const MAX_CHUNKS: usize = 32;
/// Largest META, LICN, and shape and tensor table of a model kept.
const MAX_TEXT: usize = 16 * 1024;
/// Characters kept of a title and of a module's name: the file may say 16 KB of them.
const TITLE_MAX: usize = 48;
pub const MODULE_NAME_MAX: usize = 128;

/// Chunks kept while a file is read, and the most bytes each may have.
const KEPT: [([u8; 4], usize); 11] = [
    (*b"MXHD", 64),
    (*b"DSPX", 64),
    (*b"PARM", 40 * 20),
    (*b"UIJS", MAX_UI),
    (*b"META", MAX_TEXT),
    (*b"LICN", MAX_TEXT),
    (*b"SIGN", 96),
    (*b"IRHD", 64),
    (*b"MDHD", 128),
    (*b"ARCH", MAX_TEXT),
    (*b"TENS", MAX_TEXT),
];
/// Words of an entry of a model's tensor table, and the place of its data type.
const TENSOR: usize = 10;
const TENSOR_TYPE: usize = 3;

/// Where a chunk lies in its file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub at: u32,
    pub len: u32,
}

/// The signature state of a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signer {
    None,
    Key(Key),
}

impl Signer {
    // TRLC-LINKS: REQ-FW-253, REQ-FW-413
    pub fn key(self) -> Option<Key> {
        match self {
            Signer::None => None,
            Signer::Key(k) => Some(k),
        }
    }
    /// The maker by the first figures of the key.
    // TRLC-LINKS: REQ-FW-253
    pub fn text(self) -> String {
        self.key().map_or("Not signed".into(), |k| key_text(&k))
    }
}

// TRLC-LINKS: REQ-FW-253, REQ-FW-418
pub fn key_text(k: &Key) -> String {
    let hex: String = k[..8].iter().map(|b| alloc::format!("{b:02x}")).collect();
    alloc::format!("Key {hex}")
}

/// How much of the unit a module takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Size {
    #[default]
    Normal,
    /// A DSP for itself.
    Large,
    /// Both DSPs: one image for each.
    Unit,
}

/// A DSP image: where it is, its instructions, its data and zeroed words, its channels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Image {
    pub span: Span,
    pub code: u32,
    pub data: u32,
    pub ins: usize,
    pub outs: usize,
}

/// What the unit knows of a sound module without opening its file.
#[derive(Clone, Debug, PartialEq)]
pub struct Module {
    /// The module's dotted name.
    pub name: String,
    pub version: [u16; 3],
    pub class: u8,
    pub n_in: u8,
    pub n_out: u8,
    pub n_params: u8,
    pub events: u32,
    pub emits: u32,
    /// The builder's claim: cycles of one block; 0 when an experimental module was not measured.
    pub cycles: u32,
    /// Internal memory of each node of it.
    pub state_int: u32,
    pub state_ext: u32,
    /// Built without one of the checks.
    pub experimental: bool,
    /// Passed every check, but does not reach its goals yet.
    pub unfinished: bool,
    pub source: bool,
    pub signer: Signer,
    pub params: Span,
    pub ui: Span,
    /// The second image is that of a whole-unit module for DSP 2.
    pub images: [Image; 2],
    pub size: Size,
    pub presets: Span,
    /// The samples of an impulse response that it plays, at most.
    pub ir_samples: u32,
}

impl Module {
    /// The image for DSP `dsp` (0, 1).
    // TRLC-LINKS: REQ-FW-271
    pub fn image_for(&self, dsp: usize) -> Image {
        self.images[(self.size == Size::Unit) as usize * dsp % 2]
    }
}

/// An impulse response's samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ir {
    pub samples: u32,
    pub channels: u32,
    pub q15: bool,
    pub data: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    Module(Module),
    Ir(Ir),
    Model,
}

/// A verified library item.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: ItemId,
    pub file: File,
    pub title: String,
    pub redistributable: bool,
    pub body: Body,
    pub cost: Cost,
    /// Marks of the title and of the module's name, by which a sound that was held back is known again.
    pub marks: [u32; 2],
}

/// What a sound takes more for playing an item; nothing for a module, which has its own figures.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cost {
    /// Of one block.
    pub cycles: u32,
    /// Of the internal memory for modules.
    pub words: u32,
}

/// The cost of a neural model, when the engine can play its shape.
// TRLC-LINKS: REQ-FW-288, REQ-FW-289
fn model_cost(arch: &Arch) -> Option<Cost> {
    Some(Cost {
        cycles: limits::model_cycles(arch)?,
        words: limits::model_words(arch)?,
    })
}

/// The cost of an impulse response: its length makes no difference.
const RESPONSE_COST: Cost = Cost {
    cycles: limits::IR_CYCLES,
    words: 0,
};

impl Module {
    /// What the player should know of its state.
    // TRLC-LINKS: REQ-FW-307
    pub fn marks(&self) -> &'static str {
        match (self.experimental, self.unfinished) {
            (false, false) => "",
            (true, false) => "experimental",
            (false, true) => "unfinished",
            (true, true) => "experimental, unfinished",
        }
    }
    /// Its class, and its marks when it has some.
    // TRLC-LINKS: REQ-FW-307, REQ-FW-267
    pub fn class_text(&self) -> String {
        let class = class_name(self.class as u32);
        match self.marks() {
            "" => class.into(),
            marks => alloc::format!("{class}, {marks}"),
        }
    }
}

impl Body {
    /// The mark of a module's name; an impulse response and a model have none.
    // TRLC-LINKS: REQ-FW-413
    fn name(&self) -> u32 {
        match self {
            Body::Module(m) => name_mark(&m.name),
            _ => 0,
        }
    }
}

impl Item {
    /// The memory that the item takes in the index.
    // TRLC-LINKS: REQ-FW-411
    pub fn weight(&self) -> usize {
        let name = self.module().map_or(0, |m| m.name.capacity());
        let runs = self.file.runs.capacity() * size_of::<Run>();
        size_of::<Item>() + self.title.capacity() + self.file.name.capacity() + name + runs
    }
    // TRLC-LINKS: REQ-FW-250
    pub fn module(&self) -> Option<&Module> {
        match &self.body {
            Body::Module(m) => Some(m),
            _ => None,
        }
    }
    /// What the unit remembers of a sound that it holds back.
    // TRLC-LINKS: REQ-FW-413
    pub fn as_held(&self) -> Held {
        let maker = self.module().and_then(|m| m.signer.key());
        Held {
            id: self.id,
            names: self.marks,
            maker: maker.map_or([0; 8], |k| maker_mark(&k)),
        }
    }
    /// What to know of an item in the sound `m`: the length of an impulse response.
    // TRLC-LINKS: REQ-FW-292
    pub fn note(&self, m: &Module) -> String {
        match &self.body {
            Body::Ir(ir) => ir.length(m.ir_samples),
            _ => String::new(),
        }
    }
}

impl Ir {
    /// Its length, and how much of it plays in a sound that takes at most `most` samples.
    // TRLC-LINKS: REQ-FW-292
    pub fn length(&self, most: u32) -> String {
        let ms = |samples: u32| (samples + 24) / 48;
        let all = ms(self.samples);
        if self.samples > most {
            alloc::format!("{} of {all} ms used", ms(most))
        } else {
            alloc::format!("{all} ms")
        }
    }
}

/// Why a file is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The file is damaged or is not what it says.
    Damaged(&'static str),
    Licence,
    /// A model that the engine has no code for.
    Shape,
    /// The drive could not be read.
    Drive,
    /// There are more files than the library holds.
    Full,
    /// The files before it take all the memory that the index may have.
    Room,
}

impl Refused {
    /// The reason as the screen and the editor show it.
    // TRLC-LINKS: REQ-FW-280
    pub fn text(&self) -> String {
        match self {
            Refused::Damaged(what) => alloc::format!("Damaged file: {what}"),
            Refused::Licence => "Its licence is not stated or not allowed".into(),
            Refused::Shape => "The unit cannot play a model of this kind".into(),
            Refused::Drive => "The drive could not be read".into(),
            Refused::Full => "The library is full: 256 files are the most".into(),
            Refused::Room => "No room in the library: remove something".into(),
        }
    }
}

type Res<T> = Result<T, Refused>;

// TRLC-LINKS: REQ-FW-252
fn check(ok: bool, what: &'static str) -> Res<()> {
    if ok {
        Ok(())
    } else {
        Err(Refused::Damaged(what))
    }
}

#[derive(Debug)]
struct Chunk {
    tag: [u8; 4],
    span: Span,
    crc: u32,
    /// The content of a chunk of [`KEPT`], the start of the DSP image.
    kept: Option<Vec<u8>>,
}

/// A file being verified.
#[derive(Debug)]
pub struct Check {
    file: File,
    at: u32,
    sha: Sha256,
    /// Digest that a module's signature is over, for a file that has one.
    signed: Option<Sha256>,
    chunks: Vec<Chunk>,
    crc: Crc32,
}

/// Which image of a sound says a figure, when it has one for each DSP.
#[derive(Clone, Copy, Debug)]
enum Of {
    First,
    Last,
    Largest,
    /// The bits of both.
    Any,
}

/// The words of the module's header that its images say too, and where: inputs, outputs, controls, events,
/// internal and external memory of a node, instructions.
const FIGURES: [(usize, (usize, Of)); 7] = [
    (1, (12, Of::First)),
    (2, (13, Of::Last)),
    (3, (14, Of::Largest)),
    (5, (15, Of::Any)),
    (6, (10, Of::Largest)),
    (7, (11, Of::Largest)),
    (10, (4, Of::Largest)),
];
const OTHER_FIGURES: &str = "other figures than its image";

/// The most that these words of an image may say: instructions, data, zeroed data, internal and external
/// memory of a node, inputs, outputs.
const MOST: [(usize, u32); 7] = [
    (4, dspx::MAX_CODE),
    (5, dspx::MAX_DATA),
    (6, dspx::MAX_DATA),
    (10, dspx::MAX_STATE_INT),
    (11, dspx::MAX_STATE_EXT),
    (12, dspx::MAX_IO),
    (13, dspx::MAX_IO),
];

/// A full preset with a sound twice in every place and the largest figures: no sum goes round.
const _: () = {
    let runs = 2 * (MAX_BLOCKS[0] + MAX_BLOCKS[1] + MAX_BLOCKS[2]) as u64;
    let largest = [
        (limits::BLOCK + limits::SOUND) as u64,
        dspx::MAX_CODE as u64,
        (2 * dspx::MAX_DATA + dspx::MAX_STATE_INT) as u64,
    ];
    let mut i = 0;
    while i < largest.len() {
        // (half of the range is left for the engine and the items)
        assert!(runs * largest[i] < 1 << 31);
        i += 1;
    }
};

// TRLC-LINKS: REQ-FW-253
fn signature_digest() -> Sha256 {
    let mut h = Sha256::new();
    h.update(b"OHSX-SIGN-1");
    h
}

/// The signed digest goes over each chunk's tag, size and content.
// TRLC-LINKS: REQ-FW-253
fn sign(h: &mut Sha256, (c, first): (&Chunk, bool), part: &[u8]) {
    if c.tag == *b"SIGN" {
        return;
    }
    if first {
        h.update(&c.tag);
        h.update(&c.span.len.to_le_bytes());
    }
    h.update(part);
}

// TRLC-LINKS: REQ-FW-252
fn word(b: &[u8], i: usize) -> u32 {
    let b = b.get(4 * i..4 * i + 4);
    b.map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

impl Check {
    // TRLC-LINKS: REQ-FW-252
    pub fn new(file: File) -> Self {
        Check {
            file,
            at: 0,
            sha: Sha256::new(),
            signed: None,
            chunks: Vec::new(),
            crc: Crc32::new(),
        }
    }

    // TRLC-LINKS: REQ-FW-252
    pub fn into_file(self) -> File {
        self.file
    }

    /// Read and check the next piece; after the last one, a step makes the item.
    // TRLC-LINKS: REQ-FW-252
    pub fn step(&mut self, files: &mut impl Files) -> Res<Option<Item>> {
        if self.at > 0 && self.at == self.file.size {
            return self.finish().map(Some);
        }
        let n = (self.file.size - self.at).min(PIECE as u32);
        let is_located = files.locate(&mut self.file, self.at + n);
        if !is_located.map_err(|_| Refused::Drive)? {
            return Ok(None);
        }
        let mut buf = [0u8; PIECE];
        let b = &mut buf[..n as usize];
        files
            .read(&self.file, self.at, b)
            .map_err(|_| Refused::Drive)?;
        if self.at == 0 {
            self.chunks = directory(b, &self.file)?;
            self.signed = self.chunk(b"SIGN").map(|_| signature_digest());
        }
        self.sha.update(b);
        let at = self.at;
        for i in 0..self.chunks.len() {
            self.feed(i, at, b)?;
        }
        self.at += n;
        Ok(None)
    }

    /// The part of chunk `i` that is in the piece `b` from byte `at` of the file; for one that
    /// ended with the piece before, nothing.
    // TRLC-LINKS: REQ-FW-252
    fn feed(&mut self, i: usize, at: u32, b: &[u8]) -> Res<()> {
        let c = &mut self.chunks[i];
        let (start, end) = (c.span.at, c.span.at + c.span.len);
        let limit = at + b.len() as u32;
        // (an empty chunk is still signed)
        let (from, to) = (start.max(at), end.min(limit));
        if start >= limit || to < from {
            return Ok(());
        }
        let part = &b[(from - at) as usize..(to - at) as usize];
        if from == start {
            self.crc = Crc32::new();
        }
        self.crc.update(part);
        if let Some(h) = &mut self.signed {
            sign(h, (c, from == start), part);
        }
        if let Some(k) = &mut c.kept {
            let room = k.capacity() - k.len();
            k.extend_from_slice(&part[..part.len().min(room)]);
        }
        check(to < end || self.crc.finish() == c.crc, "checksum")
    }

    // TRLC-LINKS: REQ-FW-252
    fn finish(&mut self) -> Res<Item> {
        let sha = core::mem::take(&mut self.sha).finish();
        let mut id = [0; 16];
        id.copy_from_slice(&sha[..16]);
        let read = |t: &[u8; 4], what| self.kept(t).ok_or(Refused::Damaged(what));
        let meta = Meta::decode(read(b"META", "no META")?);
        let meta = meta.map_err(|_| Refused::Damaged("META"))?;
        let licence = Provenance::decode(read(b"LICN", "no licence")?);
        let licence = licence.map_err(|_| Refused::Damaged("licence"))?;
        licence.check().map_err(|_| Refused::Licence)?;
        let (body, cost) = match self.file.kind {
            Kind::Module => (Body::Module(self.module(&meta)?), Cost::default()),
            Kind::Ir => (Body::Ir(self.ir()?), RESPONSE_COST),
            Kind::Model => {
                let cost = model_cost(&self.model()?);
                (Body::Model, cost.ok_or(Refused::Shape)?)
            }
        };
        let title = [licence.title.as_str(), meta.get("name").unwrap_or("")];
        let title = title.into_iter().find(|t| !t.is_empty());
        self.file.runs.shrink_to_fit();
        let title = cut(title.unwrap_or(&self.file.name), TITLE_MAX);
        let marks = [name_mark(&title), body.name()];
        Ok(Item {
            id,
            title,
            marks,
            redistributable: licence.redistributable,
            body,
            cost,
            file: self.file.clone(),
        })
    }

    // TRLC-LINKS: REQ-FW-252
    fn chunk(&self, tag: &[u8; 4]) -> Option<&Chunk> {
        self.chunks.iter().find(|c| c.tag == *tag)
    }
    // TRLC-LINKS: REQ-FW-252
    fn kept(&self, tag: &[u8; 4]) -> Option<&[u8]> {
        self.chunk(tag)?.kept.as_deref()
    }
    // TRLC-LINKS: REQ-FW-252
    fn span(&self, tag: &[u8; 4]) -> Span {
        self.chunk(tag).map_or(Span::default(), |c| c.span)
    }

    // TRLC-LINKS: REQ-FW-252, REQ-FW-419
    fn module(&mut self, meta: &Meta) -> Res<Module> {
        let signer = self.signer()?;
        let h = self.kept(b"MXHD").unwrap_or_default();
        check(h.len() == 64, "module header")?;
        let h: Vec<u32> = (0..16).map(|i| word(h, i)).collect();
        check(h[0] == 1, "module of another version of the format")?;
        check((1..=14).contains(&h[4]) && h[3] <= 40, "module header")?;
        let parm = self.kept(b"PARM").unwrap_or_default();
        check(parm.len() == h[3] as usize * 20, "parameter table")?;
        let table = Param::table(parm).ok_or(Refused::Damaged("parameter table"))?;
        let ui = ModuleUi::parse(self.kept(b"UIJS").unwrap_or_default(), &table);
        check(ui.is_ok(), "user interface")?;
        let flags = h[12];
        check(flags < 16, "module header")?;
        let experimental = flags & 1 != 0;
        let (size, images) = self.images(flags >> 1 & 3)?;
        check(self.figures() == FIGURES.map(|(w, _)| h[w]), OTHER_FIGURES)?;
        let cycles = h[8].max(h[9]);
        check(cycles <= limits::BLOCK, "more cycles than a block has")?;
        check(cycles > 0 || experimental, "module not measured")?;
        let version = soundpack::module::version(meta.get("version").unwrap_or(""));
        Ok(Module {
            name: cut(meta.get("module").unwrap_or(""), MODULE_NAME_MAX),
            version: version.ok_or(Refused::Damaged("version"))?,
            class: h[4] as u8,
            n_in: h[1] as u8,
            n_out: h[2] as u8,
            n_params: h[3] as u8,
            events: h[5],
            emits: h[11],
            cycles,
            state_int: h[6],
            state_ext: h[7],
            experimental,
            unfinished: flags & 8 != 0,
            source: self.chunk(b"SRCF").is_some(),
            signer,
            params: self.span(b"PARM"),
            ui: self.span(b"UIJS"),
            images,
            size,
            presets: self.span(b"PRES"),
            ir_samples: if h[13] == 0 { u32::MAX } else { h[13] },
        })
    }

    /// The module's size and its images: two for a whole-unit module, else one.
    // TRLC-LINKS: REQ-FW-252, REQ-FW-271, REQ-FW-419
    fn images(&self, size: u32) -> Res<(Size, [Image; 2])> {
        let sizes = [Size::Normal, Size::Large, Size::Unit];
        let size = sizes.get(size as usize).copied();
        let size = size.ok_or(Refused::Damaged("module header"))?;
        let mut out = [Image::default(); 2];
        let all = self.chunks.iter().filter(|c| c.tag == *b"DSPX");
        let count = all.clone().count();
        check(count == 1 + (size == Size::Unit) as usize, "DSP images")?;
        for (i, c) in out.iter_mut().zip(all) {
            let h = c.kept.as_deref().unwrap_or_default();
            check(c.span.len > 64, "no DSP image")?;
            let fits = |(word_at, most): &(usize, u32)| word(h, *word_at) <= *most;
            check(MOST.iter().all(fits), "DSP image too large")?;
            check(
                word(h, 5) + word(h, 6) <= dspx::MAX_DATA,
                "DSP image too large",
            )?;
            *i = Image {
                span: c.span,
                code: word(h, 4),
                data: word(h, 5) + word(h, 6),
                ins: word(h, 12) as usize,
                outs: word(h, 13) as usize,
            };
        }
        Ok((size, out))
    }

    /// What the images say of the figures of the header.
    // TRLC-LINKS: REQ-FW-419
    fn figures(&self) -> [u32; FIGURES.len()] {
        let images = self.chunks.iter().filter(|c| c.tag == *b"DSPX");
        let images: Vec<&[u8]> = images.filter_map(|c| c.kept.as_deref()).collect();
        FIGURES.map(|(_, (at, of))| {
            let mut all = images.iter().map(|h| word(h, at));
            match of {
                Of::First => all.next(),
                Of::Last => all.next_back(),
                Of::Largest => all.max(),
                Of::Any => all.reduce(|a, b| a | b),
            }
            .unwrap_or(0)
        })
    }

    /// Who signed the file, when the signature is right.
    // TRLC-LINKS: REQ-FW-253
    fn signer(&mut self) -> Res<Signer> {
        let digest = self.signed.take().map(Sha256::finish);
        let (Some(digest), Some(s)) = (digest, self.kept(b"SIGN")) else {
            return Ok(Signer::None);
        };
        let last = self.chunks.last().is_some_and(|c| c.tag == *b"SIGN");
        check(last && s.len() == 96, "signature")?;
        let (key, sig) = s.split_at(32);
        let bad = |_| Refused::Damaged("wrong signature");
        let pk = ed25519_compact::PublicKey::from_slice(key).map_err(bad)?;
        let sig = ed25519_compact::Signature::from_slice(sig).map_err(bad)?;
        pk.verify(digest, &sig).map_err(bad)?;
        Ok(Signer::Key(*pk))
    }

    // TRLC-LINKS: REQ-FW-252, REQ-FW-261
    fn ir(&self) -> Res<Ir> {
        let h = self.kept(b"IRHD").unwrap_or_default();
        let (rate, samples, channels, format) = (word(h, 0), word(h, 1), word(h, 2), word(h, 3));
        check(rate == 48_000, "sample rate is not 48 kHz")?;
        check(samples > 0 && (1..=2).contains(&channels), "IR size")?;
        check(format <= 1, "sample type")?;
        let data = self.span(b"SAMP");
        let q15 = format == 1;
        // Q15: a scale per channel, then 2 bytes a sample
        let need = if q15 {
            channels as u64 * (4 + 2 * samples as u64)
        } else {
            channels as u64 * 4 * samples as u64
        };
        check(data.len as u64 >= need, "IR samples")?;
        Ok(Ir {
            samples,
            channels,
            q15,
            data,
        })
    }

    // TRLC-LINKS: REQ-FW-252, REQ-FW-261
    fn model(&self) -> Res<Arch> {
        let (h, a) = (self.kept(b"MDHD"), self.kept(b"ARCH"));
        let (h, a) = (h.unwrap_or_default(), a.unwrap_or_default());
        let arch = Arch::decode(word(h, 0), a);
        let arch = arch.map_err(|_| Refused::Damaged("model architecture"))?;
        check(
            word(h, 2) == 48_000f32.to_bits(),
            "sample rate is not 48 kHz",
        )?;
        check(self.span(b"DATA").len > 0, "no model weights")?;
        self.float_weights()?;
        Ok(arch)
    }

    /// The engine takes weights as 32-bit floats only.
    // TRLC-LINKS: REQ-FW-289
    fn float_weights(&self) -> Res<()> {
        let table = self.kept(b"TENS").unwrap_or_default();
        let n = word(table, 0) as usize;
        let size = n.checked_mul(4 * TENSOR);
        let whole = size.is_some_and(|s| s > 0 && s == table.len() - 4);
        check(whole, "tensor table")?;
        let is_float = |i: usize| word(table, 1 + i * TENSOR + TENSOR_TYPE) == 0;
        (0..n).all(is_float).then_some(()).ok_or(Refused::Shape)
    }
}

/// The first `most` characters of `s` that can be shown.
// TRLC-LINKS: REQ-FW-411
fn cut(s: &str, most: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(most).collect()
}

/// The version that a preset names, zero when it names none that a sound can have.
// TRLC-LINKS: REQ-FW-255
pub fn version(s: &str) -> [u16; 3] {
    soundpack::module::version(s).unwrap_or_default()
}

/// The container's directory, from the first piece of the file.
// TRLC-LINKS: REQ-FW-252
fn directory(b: &[u8], file: &File) -> Res<Vec<Chunk>> {
    check(b.len() >= HEADER_LEN, "too short")?;
    let magic: &[u8; 4] = [b"OHSX", b"OHSI", b"OHSM"][file.kind as usize];
    check(b[..4] == *magic, "not such a file")?;
    check(b[4..6] == [1, 0], "a newer version of the format")?;
    let (n, total) = (word(b, 2) as usize, word(b, 3));
    let end = HEADER_LEN + n.min(MAX_CHUNKS) * DIR_ENTRY_LEN;
    let sizes = n <= MAX_CHUNKS && total == file.size && end <= b.len();
    check(sizes, "file size")?;
    let mut crc = Crc32::new();
    crc.update(&b[..28]);
    crc.update(&b[HEADER_LEN..end]);
    check(crc.finish() == word(b, 7), "header checksum")?;
    let mut out: Vec<Chunk> = Vec::with_capacity(n);
    let mut free = end as u32;
    for e in b[HEADER_LEN..end].chunks_exact(DIR_ENTRY_LEN) {
        let c = entry(e)?;
        let placed = c.span.at >= free && c.span.len <= total - c.span.at.min(total);
        check(placed, "chunk placement")?;
        let again = c.tag != *b"DSPX" && out.iter().any(|o| o.tag == c.tag);
        check(!again, "repeated chunk")?;
        free = c.span.at + c.span.len;
        out.push(c);
    }
    Ok(out)
}

/// One directory entry within its chunk's limits.
// TRLC-LINKS: REQ-FW-252
fn entry(e: &[u8]) -> Res<Chunk> {
    let tag = [e[0], e[1], e[2], e[3]];
    let span = Span {
        at: word(e, 1),
        len: word(e, 2),
    };
    let kept = KEPT.iter().find(|(t, _)| *t == tag);
    let max = match &tag {
        b"DSPX" => MAX_WORDS * 4,
        b"PRES" => MAX_PRESETS,
        b"SRCF" => MAX_SOURCE,
        _ => kept.map_or(usize::MAX, |k| k.1),
    };
    check(span.len as usize <= max, "chunk too large")?;
    Ok(Chunk {
        tag,
        span,
        crc: word(e, 3),
        kept: kept.map(|k| Vec::with_capacity(k.1.min(span.len as usize))),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{self, MemFiles};
    use ohfw_screen::samples;

    // TRLC-LINKS: REQ-FW-252
    fn verify(kind: Kind, data: &[u8]) -> Res<Item> {
        let mut files = MemFiles::default();
        let mut c = Check::new(files.add(kind, data));
        loop {
            if let Some(i) = c.step(&mut files)? {
                return Ok(i);
            }
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-252, REQ-FW-250
    fn every_sample_module_is_accepted() {
        for s in samples::ALL {
            let f = fixture::file(&fixture::module(s));
            let i = verify(Kind::Module, &f).unwrap();
            assert_eq!(i.id, soundpack::Module::id(&f));
            let m = i.module().unwrap();
            assert_eq!((i.title.as_str(), m.name.as_str()), (s.name, s.module));
            let ui = &f[m.ui.at as usize..(m.ui.at + m.ui.len) as usize];
            assert_eq!(ui, s.uijs().as_bytes());
            assert_eq!((m.version, m.cycles), ([1, 0, 0], s.cycles));
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-411
    fn a_user_interface_that_is_too_long_is_refused() {
        let good = fixture::file(&fixture::module(&samples::DRIVE));
        let with = |n: usize| {
            let fill = |ui: &mut Vec<u8>| ui.resize(n, b' ');
            verify(Kind::Module, &fixture::changed(&good, b"UIJS", fill)).map(|_| ())
        };
        assert_eq!(with(MAX_UI), Ok(()));
        let long = Err(Refused::Damaged("chunk too large"));
        assert_eq!(with(MAX_UI + 1), long);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-252
    fn no_more_of_a_file_is_kept_than_is_needed() {
        let mut files = MemFiles::default();
        let f = fixture::file(&fixture::module(&samples::DRIVE));
        let mut c = Check::new(files.add(Kind::Module, &f));
        while c.at < c.file.size {
            c.step(&mut files).unwrap();
        }
        for c in c.chunks.iter().filter(|c| c.kept.is_some()) {
            let most = KEPT.iter().find(|k| k.0 == c.tag).unwrap().1;
            let kept = c.kept.as_ref().unwrap();
            assert_eq!(kept.len(), most.min(c.span.len as usize));
            assert_eq!(kept.capacity(), kept.len(), "{:?}", c.tag);
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-252
    fn memory_use_is_read_from_the_image() {
        let f = fixture::file(&fixture::module(&samples::DRIVE));
        let i = verify(Kind::Module, &f).unwrap();
        let m = i.module().unwrap();
        let n = samples::DRIVE.params().count() as u32;
        assert_eq!(
            (m.images[0].code, m.images[0].data, m.state_int),
            (100, 12 + 4 * n + 8, 64)
        );
    }

    #[test]
    // TRLC-LINKS: REQ-FW-252
    fn a_damaged_file_is_refused() {
        let f = fixture::file(&fixture::module(&samples::DRIVE));
        let good = verify(Kind::Module, &f).unwrap();
        for i in (0..f.len()).step_by(11) {
            let mut x = f.clone();
            x[i] ^= 0x10;
            // a byte between chunks is in no checksum: the file is another item then
            let same = verify(Kind::Module, &x).is_ok_and(|n| n.id == good.id);
            assert!(!same, "byte {i}");
        }
        for n in [0, 16, 40, 200, f.len() - 1] {
            let r = verify(Kind::Module, &f[..n]);
            assert!(matches!(r, Err(Refused::Damaged(_))), "{n} bytes: {r:?}");
        }
    }

    /// The unit reads a file in pieces, the tools read it whole: both refuse the same faults.
    #[test]
    // TRLC-LINKS: REQ-FW-252
    fn both_readers_refuse_the_same_modules() {
        type Fault = fn(&mut Vec<u8>);
        let faults: [(&[u8; 4], Fault); 10] = [
            (b"MXHD", |h| h.truncate(40)),
            (b"MXHD", |h| h[32..36].fill(0)),
            (b"MXHD", |h| h[16] = 15),
            (b"MXHD", |h| h[48] = 16),
            (b"PARM", |p| p.copy_within(0..4, 4)),
            (b"PARM", |p| p.truncate(19)),
            (b"PARM", |p| {
                p[..4].copy_from_slice(&(-3e38f32).to_le_bytes());
                p[4..8].copy_from_slice(&3e38f32.to_le_bytes());
            }),
            (b"META", |m| {
                let mut new = Meta::decode(m).unwrap();
                new.set("version", "1.65536.0");
                *m = new.encode();
            }),
            (b"PRES", |p| *p = alloc::vec![b' '; MAX_PRESETS + 1]),
            (b"UIJS", |u| {
                let bad = String::from_utf8_lossy(u).replace("\"p\":0", "\"p\":0.5");
                *u = bad.into();
            }),
        ];
        let good = fixture::file(&fixture::module(&samples::DRIVE));
        for (i, (tag, fault)) in faults.into_iter().enumerate() {
            let f = fixture::changed(&good, tag, fault);
            assert!(soundpack::Module::from_bytes(&f).is_err(), "tools: {i}");
            assert!(verify(Kind::Module, &f).is_err(), "unit: {i}");
        }
    }

    /// A module with these flags and this cycle figure in its header, read as the unit does.
    // TRLC-LINKS: REQ-FW-252
    fn marked(flags: u8, cycles: u32) -> Res<Module> {
        let good = fixture::file(&fixture::module(&samples::DRIVE));
        let f = fixture::changed(&good, b"MXHD", |h| {
            h[32..36].copy_from_slice(&cycles.to_le_bytes());
            h[48] = flags;
        });
        Ok(verify(Kind::Module, &f)?.module().unwrap().clone())
    }

    #[test]
    // TRLC-LINKS: REQ-FW-307, REQ-FW-252
    fn a_module_says_what_state_it_is_in() {
        let marks = |flags| marked(flags, 100).map(|m| (m.experimental, m.unfinished, m.marks()));
        let all = [
            (0, (false, false, "")),
            (1, (true, false, "experimental")),
            (8, (false, true, "unfinished")),
            (9, (true, true, "experimental, unfinished")),
        ];
        for (flags, want) in all {
            assert_eq!(marks(flags), Ok(want));
        }
        assert!(marks(16).is_err(), "a flag without a meaning");
    }

    #[test]
    // TRLC-LINKS: REQ-FW-307, REQ-FW-252
    fn an_unfinished_module_is_measured_like_any_other() {
        assert!(marked(8, 0).is_err());
        assert!(marked(9, 0).is_ok());
    }

    #[test]
    // TRLC-LINKS: REQ-FW-252, REQ-FW-265
    fn a_module_counts_with_the_larger_of_measurement_and_bound() {
        let good = fixture::file(&fixture::module(&samples::DRIVE));
        for (measured, want) in [(500, 700), (900, 900), (0, 700)] {
            let f = fixture::changed(&good, b"MXHD", |h| {
                h[32..36].copy_from_slice(&u32::to_le_bytes(measured));
                h[36..40].copy_from_slice(&700u32.to_le_bytes());
            });
            let item = verify(Kind::Module, &f).unwrap();
            assert_eq!(item.module().unwrap().cycles, want);
        }
    }

    /// The file of a sound with word `i` of a chunk set to `x`, as the unit reads it.
    // TRLC-LINKS: REQ-FW-419
    fn figure((tag, i): (&[u8; 4], usize), x: u32) -> Res<Item> {
        let good = fixture::file(&fixture::module(&samples::DRIVE));
        let set = |h: &mut Vec<u8>| h[4 * i..4 * i + 4].copy_from_slice(&x.to_le_bytes());
        verify(Kind::Module, &fixture::changed(&good, tag, set))
    }

    #[test]
    // TRLC-LINKS: REQ-FW-419
    fn every_figure_of_the_header_is_that_of_the_image() {
        let good = fixture::file(&fixture::module(&samples::DRIVE));
        let mut header = Vec::new();
        fixture::changed(&good, b"MXHD", |h| header = h.clone());
        for (w, _) in FIGURES {
            let right = word(&header, w);
            assert!(figure((b"MXHD", w), right).is_ok(), "word {w}");
            for x in [right.wrapping_sub(1), right + 1, u32::MAX] {
                let r = figure((b"MXHD", w), x).map(|_| ());
                assert!(matches!(r, Err(Refused::Damaged(_))), "word {w}: {x} {r:?}");
            }
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-419
    fn no_image_is_larger_than_a_dsp_takes() {
        for (at, most) in MOST {
            for x in [most + 1, u32::MAX] {
                let r = figure((b"DSPX", at), x).map(|_| ());
                assert_eq!(
                    r,
                    Err(Refused::Damaged("DSP image too large")),
                    "word {at}: {x}"
                );
            }
        }
        // data and zeroed data are one memory
        let r = figure((b"DSPX", 6), dspx::MAX_DATA).map(|_| ());
        assert_eq!(r, Err(Refused::Damaged("DSP image too large")));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-419, REQ-FW-265
    fn a_sound_counts_with_the_larger_figure_and_no_more_than_a_block() {
        let cycles = |at, x| figure((b"MXHD", at), x).map(|i| i.module().unwrap().cycles);
        let own = cycles(9, 0).unwrap();
        assert_eq!(
            cycles(9, own + 1),
            Ok(own + 1),
            "a bound above the measurement"
        );
        assert_eq!(cycles(9, own - 1), Ok(own));
        assert_eq!(cycles(9, limits::BLOCK), Ok(limits::BLOCK));
        let over = Err(Refused::Damaged("more cycles than a block has"));
        for at in [8, 9] {
            assert_eq!(cycles(at, limits::BLOCK + 1), over);
            assert_eq!(cycles(at, u32::MAX), over);
        }
    }

    /// An impulse response whose second directory entry has word `i` changed by `d`, with a
    /// right checksum of the header.
    // TRLC-LINKS: REQ-FW-252
    fn misplaced(i: usize, d: i32) -> Res<usize> {
        let mut f = fixture::ir("Bright", 512);
        let end = HEADER_LEN + word(&f, 2) as usize * DIR_ENTRY_LEN;
        let at = HEADER_LEN + DIR_ENTRY_LEN + 4 * i;
        let new = word(&f[at..], 0).wrapping_add_signed(d);
        f[at..at + 4].copy_from_slice(&new.to_le_bytes());
        let mut crc = Crc32::new();
        crc.update(&f[..28]);
        crc.update(&f[HEADER_LEN..end]);
        f[28..32].copy_from_slice(&crc.finish().to_le_bytes());
        let file = File {
            kind: Kind::Ir,
            name: String::new(),
            size: f.len() as u32,
            runs: Vec::new(),
            rest: 0,
            at: (0, 0),
            before: [0; 2],
        };
        directory(&f, &file).map(|c| c.len())
    }

    #[test]
    // TRLC-LINKS: REQ-FW-252
    fn chunks_lie_one_after_the_other_within_the_file() {
        let (at, len, wrong) = (1, 2, Err(Refused::Damaged("chunk placement")));
        assert!(misplaced(at, 0).is_ok());
        assert_eq!(misplaced(at, -4), wrong, "into the chunk before");
        assert_eq!(misplaced(at, 1 << 20), wrong, "behind the file");
        assert_eq!(misplaced(len, 1 << 16), wrong, "over the end");
    }

    #[test]
    // TRLC-LINKS: REQ-FW-252
    fn a_file_has_32_chunks_at_most() {
        let good = fixture::file(&fixture::module(&samples::DRIVE));
        let good = soundpack::Container::parse(&good).unwrap();
        let with = |n: u8| {
            let mut out = soundpack::ContainerBuilder::new(good.kind);
            for c in &good.chunks {
                out.push(c.tag, c.data.to_vec());
            }
            for i in good.chunks.len() as u8..n {
                out.push([b'x', b'x', b'x', b'@' + i], alloc::vec![0; 4]);
            }
            verify(Kind::Module, &out.build()).is_ok()
        };
        assert_eq!([32, 33].map(with), [true, false]);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-252, REQ-FW-275
    fn only_an_experimental_module_may_have_no_figure() {
        let m = marked(1, 0).unwrap();
        assert_eq!((m.experimental, m.cycles), (true, 0));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-252
    fn a_changed_content_fails_its_checksum() {
        let f = fixture::file(&fixture::module(&samples::DRIVE));
        let m = verify(Kind::Module, &f).unwrap();
        for s in [m.module().unwrap().ui, m.module().unwrap().images[0].span] {
            let mut x = f.clone();
            x[(s.at + s.len) as usize - 1] ^= 1;
            let r = verify(Kind::Module, &x);
            assert_eq!(r, Err(Refused::Damaged("checksum")));
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-253
    fn only_a_right_signature_names_the_signer() {
        let m = fixture::signed(fixture::module(&samples::DRIVE), 5);
        let key = m.signature.clone().unwrap().key;
        let signer = |m: &soundpack::Module| {
            let item = verify(Kind::Module, &fixture::file(m))?;
            Ok(item.module().unwrap().signer)
        };
        assert_eq!(signer(&m), Ok(Signer::Key(key)));
        let mut forged = m.clone();
        forged.cycles += 1;
        assert_eq!(signer(&forged), Err(Refused::Damaged("wrong signature")));
        forged.signature = None;
        assert_eq!(signer(&forged), Ok(Signer::None));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-253
    fn an_empty_chunk_is_signed_too() {
        let mut m = fixture::module(&samples::DRIVE);
        m.source = Some(Vec::new());
        let f = fixture::file(&fixture::signed(m, 5));
        let i = verify(Kind::Module, &f).unwrap();
        assert!(matches!(i.module().unwrap().signer, Signer::Key(_)));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-252, REQ-FW-261
    fn impulse_responses_are_checked() {
        let f = fixture::ir("Bright", 512);
        let i = verify(Kind::Ir, &f).unwrap();
        let Body::Ir(ir) = i.body else {
            panic!("not an IR")
        };
        assert_eq!((ir.samples, ir.channels, ir.data.len), (512, 1, 2048));
        let wrong_folder = verify(Kind::Module, &f);
        assert_eq!(wrong_folder, Err(Refused::Damaged("not such a file")));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-252, REQ-FW-261
    fn an_impulse_response_the_unit_cannot_play_is_refused() {
        let word = |i: usize, v: u32| {
            move |h: &mut Vec<u8>| {
                h[4 * i..4 * i + 4].copy_from_slice(&v.to_le_bytes());
            }
        };
        let good = fixture::ir("Bright", 512);
        let faults: [(&str, Vec<u8>); 6] = [
            (
                "sample rate is not 48 kHz",
                fixture::changed(&good, b"IRHD", word(0, 44_100)),
            ),
            ("IR size", fixture::changed(&good, b"IRHD", word(1, 0))),
            ("IR size", fixture::changed(&good, b"IRHD", word(2, 3))),
            ("sample type", fixture::changed(&good, b"IRHD", word(3, 2))),
            ("IR samples", fixture::changed(&good, b"IRHD", word(1, 513))),
            (
                "IR samples",
                fixture::changed(&good, b"SAMP", |s| s.truncate(2044)),
            ),
        ];
        for (why, f) in faults {
            assert_eq!(verify(Kind::Ir, &f), Err(Refused::Damaged(why)));
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-252, REQ-FW-261
    fn neural_models_are_checked() {
        let good = fixture::model("Clean");
        let i = verify(Kind::Model, &good).unwrap();
        assert_eq!((i.title.as_str(), &i.body), ("Clean", &Body::Model));
        let rate = fixture::changed(&good, b"MDHD", |h| h[8..12].fill(0));
        let arch = fixture::changed(&good, b"ARCH", Vec::clear);
        let data = fixture::changed(&good, b"DATA", Vec::clear);
        let table = fixture::changed(&good, b"TENS", |t| t.truncate(44));
        for (why, f) in [
            ("sample rate is not 48 kHz", rate),
            ("model architecture", arch),
            ("no model weights", data),
            ("tensor table", table),
        ] {
            assert_eq!(verify(Kind::Model, &f), Err(Refused::Damaged(why)));
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-289
    fn a_model_the_engine_has_no_code_for_is_refused() {
        let other = fixture::model_of("Other", fixture::wave_net(4, 3));
        assert_eq!(verify(Kind::Model, &other), Err(Refused::Shape));
        // the last tensor's weights are 16-bit numbers
        let good = fixture::model("Clean");
        let short = fixture::changed(&good, b"TENS", |t| {
            let last = t.len() - 4 * (TENSOR - TENSOR_TYPE);
            t[last] = 1;
        });
        assert_eq!(verify(Kind::Model, &short), Err(Refused::Shape));
        assert!(Refused::Shape.text().contains("cannot play a model"));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-288
    fn an_item_has_the_cost_of_its_shape() {
        let cost = |kind, f: &[u8]| verify(kind, f).map(|i| (Some(i.cost.cycles), i.cost.words));
        let ir = |n: usize| cost(Kind::Ir, &fixture::ir("Room", n));
        for samples in [300, 9000] {
            assert_eq!(ir(samples), Ok((Some(limits::IR_CYCLES), 0)), "{samples}");
        }
        for (arch, name) in [(fixture::nano(), "Nano"), (fixture::feather(), "Feather")] {
            let want = (
                limits::model_cycles(&arch),
                limits::model_words(&arch).unwrap(),
            );
            assert!(want.0.is_some() && want.1 > 0, "{name}");
            let f = fixture::model_of(name, arch);
            assert_eq!(cost(Kind::Model, &f), Ok(want), "{name}");
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-292
    fn the_length_of_a_response_says_what_is_played() {
        let sound = |most: u32| {
            let mut m = fixture::module(&samples::IRCAB);
            m.ir_samples = most;
            let i = verify(Kind::Module, &fixture::file(&m)).unwrap();
            i.module().unwrap().clone()
        };
        let (any, short) = (sound(0), sound(1920));
        let note = |n: usize, m| verify(Kind::Ir, &fixture::ir("Hall", n)).map(|i| i.note(m));
        for (samples, m, text) in [
            (480, &short, "10 ms"),
            (1920, &short, "40 ms"),
            (9600, &short, "40 of 200 ms used"),
            (9600, &any, "200 ms"),
        ] {
            assert_eq!(note(samples, m).as_deref(), Ok(text));
        }
        let model = verify(Kind::Model, &fixture::model("Clean")).unwrap();
        assert_eq!(model.note(&any), "");
    }

    #[test]
    // TRLC-LINKS: REQ-FW-255
    fn versions_are_read() {
        assert_eq!(version("2.10.3-beta"), [2, 10, 3]);
        assert_eq!((version(""), version("1.65536.0")), ([0; 3], [0; 3]));
    }
}
