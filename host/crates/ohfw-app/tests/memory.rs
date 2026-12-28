// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The memory that the files of the library take, however they are made. This program counts every
//! allocation, so it has one test only. A pointer takes twice the memory that it takes on the unit.
use ohfw_app::app::nav::Page;
use ohfw_app::bench::Unit;
use ohfw_app::controls::Control;
use ohfw_app::files::Kind;
use ohfw_app::fixture::{self, MemFiles};
use ohfw_app::library::MAX_ITEMS;
use ohfw_app::preset::{Preset, MAX_BLOCKS};
use ohfw_screen::samples;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

static NOW: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicUsize = AtomicUsize::new(0);

struct Counted;

// SAFETY: every call goes to the system's allocator with what it was given.
unsafe impl GlobalAlloc for Counted {
    // TRLC-LINKS: REQ-FW-411
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let now = NOW.fetch_add(l.size(), Relaxed) + l.size();
        MOST.fetch_max(now, Relaxed);
        // SAFETY: the caller keeps the rules of `alloc`.
        unsafe { System.alloc(l) }
    }
    // TRLC-LINKS: REQ-FW-411
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        NOW.fetch_sub(l.size(), Relaxed);
        // SAFETY: `p` came from `alloc` above, which had it from the system.
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static COUNTED: Counted = Counted;

/// The most that `work` had allocated beside what was there before it.
// TRLC-LINKS: REQ-FW-411
fn most<T>(work: impl FnOnce() -> T) -> (T, usize) {
    let before = NOW.load(Relaxed);
    MOST.store(before, Relaxed);
    let done = work();
    (done, MOST.load(Relaxed) - before)
}

/// The most that the unit keeps for the files of the library.
const LIMIT: usize = 3 * 512 * 1024;

/// A sound whose texts are as long as the format lets them be: a title of 15 KB, a user interface
/// and ready-made settings that take many times their size in memory.
// TRLC-LINKS: REQ-FW-411
fn swollen(n: usize) -> Vec<u8> {
    let mut m = fixture::module(&samples::DRIVE);
    let label = m.labels()[0].0.clone();
    m.provenance.title = format!("{n:04}{}", "x".repeat(15_000));
    m.meta
        .set("module", &format!("org.a{n}.{}", "y".repeat(15_000)));
    let (licence, meta) = (m.provenance.encode(), m.meta.encode());
    let choices = vec![r#"["a",0]"#; 128].join(",");
    let item = |choices: &str| {
        format!(r#"{{"p":0,"label":"{label}","widget":"menu","choices":[{choices}]}}"#)
    };
    let mut items = vec![item(&choices); 14];
    items.extend(vec![item(""); 10]);
    let ui = format!(
        r#"{{"v":1,"class":"drive","name":"n","pages":[{{"items":[{}]}}],"x":[{}0]}}"#,
        items.join(","),
        "0,".repeat(3_000)
    );
    // (the tools make no such file: its parts are put into a good one)
    let good = fixture::file(&fixture::module(&samples::DRIVE));
    let texts = [(b"LICN", licence), (b"META", meta), (b"UIJS", ui.into())];
    let change =
        |file: Vec<u8>, (tag, new): (&[u8; 4], Vec<u8>)| fixture::changed(&file, tag, |c| *c = new);
    texts.into_iter().fold(good, change)
}

/// The drive with 256 such files, each in as many pieces as a file of 1 MB can have.
// TRLC-LINKS: REQ-FW-411
fn hostile_drive() -> MemFiles {
    let mut files = MemFiles::default();
    for n in 0..MAX_ITEMS {
        let data = swollen(n);
        assert!(
            data.len() > 50_000,
            "the file cannot be made: {}",
            data.len()
        );
        files.add(Kind::Module, &data);
    }
    let (first, _) = files.files.first().cloned().unwrap();
    assert_eq!(first.kind, Kind::Module);
    for (n, (f, _)) in files.files.iter_mut().enumerate() {
        f.runs = (0..2048).map(|k| ((n * 4096 + 2 * k) as u32, 1)).collect();
    }
    files
}

#[test]
// TRLC-LINKS: REQ-FW-411
fn no_collection_of_files_takes_more_than_its_share() {
    let files = hostile_drive();
    let before = NOW.load(Relaxed);
    let (mut u, scan) = most(|| Unit::with(files));
    assert!(scan < LIMIT, "the library is read: {scan} bytes");
    let items = u.app.library.items().len();
    assert!(items > 10, "{items} items");
    let refused = u.app.library.refused();
    assert!(refused.iter().all(|r| r.1.text().contains("No room")));
    // a preset with as many different sounds as it takes
    let mut p = Preset::empty("Full");
    let ids: Vec<_> = u.app.library.modules().map(|(i, _)| i.id).collect();
    let places = (0u8..).zip(MAX_BLOCKS);
    let places = places.flat_map(|(part, n)| (0..n as u8).map(move |i| (part, i)));
    for (at, id) in places.zip(ids) {
        let mut b = ohfw_app::preset::Block::default();
        b.module.id = id;
        b.on = true;
        assert!(p.insert(at, b));
    }
    let index = NOW.load(Relaxed) - before;
    let ((), load) = most(|| {
        u.app.use_preset(p);
        u.wait(1_000);
    });
    assert!(
        index + load < LIMIT,
        "a preset loads: {index} and {load} bytes"
    );
    assert!(u.message().contains("too many controls"), "{}", u.message());
    drop(u);
    ready_made_settings();
}

/// As many ready-made settings as a sound can have are listed. A file with more of them, or with more than
/// 24 KiB of text, comes from no tool: the unit says so or does not take it.
// TRLC-LINKS: REQ-FW-411, REQ-FW-272
fn ready_made_settings() {
    let one = r#"{"name":"a"}"#;
    let list = |n: usize| {
        let id = samples::DRIVE.module;
        let all = vec![one; n].join(",");
        format!(r#"{{"v":1,"module":"{id}","presets":[{all}]}}"#)
    };
    let (_, listed, _) = settings_of(list(128));
    assert_eq!(listed, 128);
    for n in [129, 1_800] {
        let (used, listed, why) = settings_of(list(n));
        assert!(used < LIMIT / 2, "{used} bytes");
        assert_eq!(listed, 0);
        assert_eq!(why, "The sound has too many ready-made settings");
    }
    let mut files = MemFiles::default();
    files.add(Kind::Module, &with_settings(list(15_000)));
    let u = Unit::with(files);
    assert_eq!(u.app.library.modules().count(), 0);
    assert_eq!(u.app.library.refused().len(), 1);
}

/// The drive with this text as its ready-made settings.
// TRLC-LINKS: REQ-FW-411, REQ-FW-272
fn with_settings(presets: String) -> Vec<u8> {
    let good = fixture::file(&fixture::module(&samples::DRIVE));
    fixture::changed(&good, b"PRES", |c| *c = presets.into())
}

/// Read the ready-made settings of `m`: the most memory for it, and how many are listed.
// TRLC-LINKS: REQ-FW-411, REQ-FW-272
fn settings_of(presets: String) -> (usize, usize, String) {
    let mut files = MemFiles::default();
    files.add(Kind::Module, &with_settings(presets));
    let mut u = Unit::with(files);
    u.add(0, &samples::DRIVE);
    let ((), used) = most(|| {
        u.press(Control::Action);
        u.choose("Ready-made settings");
        u.wait(20);
    });
    assert_eq!(u.app.nav.page, Page::SoundPresets);
    (used, u.app.rows().len(), u.message())
}
