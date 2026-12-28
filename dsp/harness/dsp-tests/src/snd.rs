// ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
//! The sound modules of the tests: C sources in `modules/`, built by soundc like any other.

use crate::proto;
use crate::run::dsp_dir;
use soundc::faust::{Faust, FaustOutput, Job};
use soundc::source::Source;
use soundc::{build, Lang, Request};
use soundpack::dspx::Image;
use soundpack::Module;
use std::path::{Path, PathBuf};

/// These modules are C: nothing asks for Faust.
struct NoFaust;

impl Faust for NoFaust {
    // TRLC-LINKS: REQ-FW-200
    fn compile(&self, _: &Job<'_>) -> Result<FaustOutput, String> {
        Err("no Faust here".into())
    }
}

/// Break the rules on purpose, which soundc refuses unless a module is experimental: one its limit of the
/// stack, one those of the FIR accelerator, two that the list of its outputs and the words of an event are only to be read.
const BREAK_RULES: [&str; 4] = ["deep", "echoes", "relay", "spoils"];

/// `modules/NAME.c`, built.
// TRLC-LINKS: REQ-FW-200
pub fn module(name: &str) -> Module {
    let dir = dsp_dir().join("harness/dsp-tests/modules");
    let read = |file: &str| std::fs::read_to_string(dir.join(file)).ok();
    let text = read(&format!("{name}.c")).expect("the module's source");
    let source = Source::parse(&text).expect("the module's source");
    let mut request = Request::new(source.bundle(), Lang::C, name);
    request.ui = read(&format!("{name}.ui.json"));
    request.measure = false;
    request.experimental = BREAK_RULES.contains(&name);
    let built = build(&NoFaust, &request);
    built
        .module
        .unwrap_or_else(|| panic!("{:?}", built.diagnostics))
}

/// The sounds of the library that are written in C, by their files.
// TRLC-LINKS: REQ-FW-217
pub fn library() -> Vec<PathBuf> {
    // what is no sound: tests, parts of sounds, what the host's build of sounds needs
    const OTHERS: [&str; 3] = ["test", "lib", "host"];
    let files = |dir: &Path| -> Vec<PathBuf> {
        let all = std::fs::read_dir(dir).expect("a folder of the library");
        all.map(|f| f.expect("a file").path()).collect()
    };
    let kinds = files(&dsp_dir().join("../../open-helixlt-sounds/library"));
    let kinds = kinds
        .iter()
        .filter(|d| d.is_dir() && !OTHERS.iter().any(|o| d.ends_with(o)));
    let mut found: Vec<_> = kinds.flat_map(|d| files(d)).collect();
    found.retain(|f| f.extension().is_some_and(|e| e == "c"));
    found.sort();
    found
}

/// A C sound of the library, built without the measurement and the full check of its memory accesses, which take a
/// minute for each and do not change the image.
// TRLC-LINKS: REQ-FW-217
pub fn of_library(file: &Path) -> Module {
    let read = |f: PathBuf| std::fs::read_to_string(f).ok();
    let own = file.parent().expect("a folder");
    let dirs = [own.to_path_buf(), own.with_file_name("lib")];
    let mut source = Source::parse(&read(file.into()).expect("the source")).expect("the source");
    source.collect(&|name| dirs.iter().find_map(|d| read(d.join(name))));
    let name = file.file_stem().expect("a name").to_string_lossy();
    let mut request = Request::new(source.bundle(), Lang::C, name);
    request.ui = read(file.with_extension("ui.json"));
    (request.measure, request.experimental, request.check_steps) = (false, true, 1);
    let built = build(&NoFaust, &request);
    built
        .module
        .unwrap_or_else(|| panic!("{}: {:?}", file.display(), built.diagnostics))
}

/// The image of `modules/NAME.c`.
// TRLC-LINKS: REQ-FW-200
pub fn image(name: &str) -> Image {
    module(name).image
}

/// The words of an image, as the host sends them.
// TRLC-LINKS: REQ-FW-200
pub fn words(image: &Image) -> Vec<u32> {
    let bytes = image.encode().expect("a good image");
    let word = |c: &[u8]| u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
    bytes.chunks_exact(4).map(word).collect()
}

/// The messages that give the DSP `modules/NAME.c` as resource `id`.
// TRLC-LINKS: REQ-FW-200
pub fn load(id: u32, name: &str) -> Vec<Vec<u32>> {
    proto::resource(id, proto::RES_MODULE, &words(&image(name)))
}

/// Corrects the checksum of an image that a test has changed.
// TRLC-LINKS: REQ-FW-201
pub fn seal(words: &mut [u32]) {
    let head = soundpack::dspx::HEADER_WORDS;
    let body: Vec<u8> = words[head..].iter().flat_map(|w| w.to_le_bytes()).collect();
    words[3] = soundpack::crc32::crc32(&body);
}
