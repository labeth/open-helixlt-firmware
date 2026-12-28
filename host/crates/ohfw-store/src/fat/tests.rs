// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4

use super::*;
use crate::{BlockDev, Error, RamDev};
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

mod marks;
mod names;

// TRLC-LINKS: REQ-FW-083
fn volume() -> RamDev {
    let mut dev = RamDev::new(Geometry::DRIVE.total, 0);
    format(&mut dev, &Geometry::DRIVE, 0x1234_5678).unwrap();
    dev
}

/// All of a folder, and the folder read to its end.
// TRLC-LINKS: REQ-FW-085
fn read_folder<D: BlockDev>(
    v: &mut Volume<D>,
    mut f: Folder,
) -> Result<(Vec<Entry>, Folder), Error> {
    let mut all = Vec::new();
    while let Some(more) = v.read_on(&mut f)? {
        all.extend(more);
    }
    Ok((all, f))
}

// TRLC-LINKS: REQ-FW-085
fn list<D: BlockDev>(v: &mut Volume<D>, folder: &'static str) -> Vec<Entry> {
    read_folder(v, Folder::new(folder)).unwrap().0
}

/// Whether the volume has the folder.
// TRLC-LINKS: REQ-FW-083
pub fn has<D: BlockDev>(v: &mut Volume<D>, folder: &'static str) -> bool {
    read_folder(v, Folder::new(folder)).is_ok()
}

// TRLC-LINKS: REQ-FW-085
fn names(all: Vec<Entry>) -> Vec<String> {
    all.into_iter().map(|e| e.name).collect()
}

// TRLC-LINKS: REQ-FW-087
fn reserve<D: BlockDev>(v: &mut Volume<D>, bytes: u32) -> Option<Vec<Run>> {
    let mut s = Search::new(Some(bytes));
    while !v.search(&mut s).unwrap() {}
    s.space()
}

/// Where a file is.
// TRLC-LINKS: REQ-FW-250
fn runs<D: BlockDev>(v: &mut Volume<D>, e: &Entry) -> Vec<Run> {
    let mut runs = Vec::new();
    let clusters = (e.size as usize).div_ceil(v.g.cluster_bytes());
    v.follow((e.cluster, clusters), &mut runs).unwrap();
    runs
}

/// Do all parts of a change.
// TRLC-LINKS: REQ-FW-087, REQ-FW-254
fn whole<T>(part: impl FnMut(usize) -> Result<Option<T>, Error>) -> Result<(), Error> {
    let end = (0..).map(part).find_map(Result::transpose);
    end.unwrap().map(|_| ())
}

// TRLC-LINKS: REQ-FW-254
fn delete<D: BlockDev>(v: &mut Volume<D>, e: &Entry) {
    let runs = &runs(v, e);
    whole(|part| {
        Ok(v.delete(
            &Old {
                size: e.size,
                runs,
                name: &e.name,
                at: e.at,
                before: e.before,
            },
            part,
        )?
        .then_some(()))
    })
    .unwrap();
}

/// `n` bytes that tell where they are.
// TRLC-LINKS: REQ-FW-250
fn content(n: u32) -> Vec<u8> {
    (0..n).map(|i| (i / 7) as u8 ^ i as u8).collect()
}

/// Write and enter a file.
// TRLC-LINKS: REQ-FW-087
fn enter<D: BlockDev>(
    v: &mut Volume<D>,
    (folder, name): (&'static str, &str),
    data: &[u8],
) -> Result<(), Error> {
    let size = data.len() as u32;
    let runs = &reserve(v, size).ok_or(Error::Full)?;
    write_at(v.dev, (runs, 0), data)?;
    let folder = &read_folder(v, Folder::new(folder)).unwrap().1;
    let new = New {
        name,
        size,
        runs,
        folder,
    };
    whole(|part| v.commit(&new, part))
}

// TRLC-LINKS: REQ-FW-087
fn add<D: BlockDev>(v: &mut Volume<D>, at: (&'static str, &str), data: &[u8]) {
    enter(v, at, data).unwrap();
}

// TRLC-LINKS: REQ-FW-250
fn read<D: BlockDev>(v: &mut Volume<D>, folder: Folder, name: &str) -> Vec<u8> {
    let (all, _) = read_folder(v, folder).unwrap();
    let e = all.iter().find(|e| e.name == name).unwrap();
    let runs = runs(v, e);
    let mut b = vec![0; e.size as usize];
    read_at(v.dev, (&runs, 0), &mut b).unwrap();
    b
}

#[test]
// TRLC-LINKS: REQ-FW-083
fn the_geometry_is_the_one_of_the_drive_document() {
    let g = Geometry::DRIVE;
    assert!(g.is_fat32());
    assert_eq!((g.data_start(), g.clusters()), (4096, 129_536));
}

/// 547 sectors have 70 016 entries, the first two of which belong to no cluster. A volume of fewer than
/// 65 525 clusters is FAT16 for a computer.
#[test]
// TRLC-LINKS: REQ-FW-083, REQ-FW-085
fn a_fat_may_be_full_but_not_too_short() {
    let with = |clusters: u32| Geometry {
        total: SMALL.data_start() + clusters * SMALL.spc,
        ..SMALL
    };
    assert!(with(70_014).has_entries() && with(70_014).is_fat32());
    assert!(!with(70_015).has_entries() && !with(70_015).is_fat32());
    assert!(with(65_525).is_fat32() && !with(65_524).is_fat32());
}

#[test]
// TRLC-LINKS: REQ-FW-083
fn a_fresh_volume_has_the_folders_of_the_library() {
    let mut dev = volume();
    let serial = &dev.data[67..71];
    assert_eq!(
        serial,
        0x1234_5678u32.to_le_bytes(),
        "tells two volumes apart"
    );
    let mut v = Volume::mount(&mut dev).unwrap();
    let root = read_folder(&mut v, Folder::ROOT).unwrap().0;
    assert_eq!(names(root), ["SOUNDS", "IRS", "MODELS", "README.TXT"]);
    assert_eq!(read(&mut v, Folder::ROOT, "README.TXT"), README.as_bytes());
    for f in FOLDERS {
        assert!(has(&mut v, f) && list(&mut v, f).is_empty());
    }
    assert!(!has(&mut v, "PACKS"));
}

#[test]
// TRLC-LINKS: REQ-FW-083, REQ-FW-085
fn what_is_no_volume_is_not_mounted() {
    let refused = |dev: &mut RamDev| Volume::mount(dev).err() == Some(Error::NotFormatted);
    assert!(refused(&mut RamDev::new(64, 0)));
    let mut dev = volume();
    // (the last two: a FAT with one sector too few for the clusters, and with a quarter of them)
    for (at, bad) in [
        (13, 0),
        (16, 0),
        (35, 1),
        (82, b'X'),
        (39, 0xFF),
        (36, 0xF4),
        (37, 0),
    ] {
        let good = core::mem::replace(&mut dev.data[at], bad);
        assert!(refused(&mut dev), "byte {at}");
        dev.data[at] = good;
    }
    assert!(!refused(&mut dev));
}

#[test]
// TRLC-LINKS: REQ-FW-087, REQ-FW-251
fn a_file_shows_only_when_it_is_entered() {
    let mut dev = volume();
    let mut v = Volume::mount(&mut dev).unwrap();
    let f = "SOUNDS";
    let runs = reserve(&mut v, 5000).unwrap();
    write_at(v.dev, (&runs, 0), &content(5000)).unwrap();
    assert!(list(&mut v, f).is_empty());
    assert_eq!(reserve(&mut v, 5000).unwrap(), runs, "still free");
    add(&mut v, (f, "TEST.OHX"), &content(5000));
    assert_eq!(names(list(&mut v, f)), ["TEST.OHX"]);
    assert_eq!(read(&mut v, Folder::new(f), "TEST.OHX"), content(5000));
}

#[test]
// TRLC-LINKS: REQ-FW-250
fn a_file_is_read_in_pieces_of_any_size() {
    let mut dev = volume();
    let mut v = Volume::mount(&mut dev).unwrap();
    let f = "IRS";
    add(&mut v, (f, "A.OHI"), &content(9000));
    let e = list(&mut v, f).remove(0);
    let runs = runs(&mut v, &e);
    for (at, n) in [(0, 1), (511, 2), (512, 1024), (700, 5000), (8999, 1)] {
        let mut b = vec![0; n];
        read_at(v.dev, (&runs, at as u32), &mut b).unwrap();
        assert_eq!(b, content(9000)[at..at + n], "{at} {n}");
    }
    let end = read_at(v.dev, (&runs, 12 * 1024), &mut [0]);
    assert_eq!(end, Err(Error::Range));
}

#[test]
// TRLC-LINKS: REQ-FW-250, REQ-FW-254
fn a_file_may_lie_in_pieces() {
    let mut dev = volume();
    let mut v = Volume::mount(&mut dev).unwrap();
    let f = "SOUNDS";
    for name in ["A.OHX", "B.OHX", "C.OHX", "D.OHX"] {
        add(&mut v, (f, name), &content(2048));
    }
    for i in [2, 0] {
        let e = list(&mut v, f).remove(i);
        delete(&mut v, &e);
    }
    add(&mut v, (f, "LONG.OHX"), &content(9000));
    let all = list(&mut v, f);
    assert_eq!(runs(&mut v, &all[0]).len(), 3);
    assert_eq!(read(&mut v, Folder::new(f), "LONG.OHX"), content(9000));
    assert_eq!(read(&mut v, Folder::new(f), "B.OHX"), content(2048));
}

#[test]
// TRLC-LINKS: REQ-FW-250, REQ-FW-254
fn a_folder_holds_a_full_library() {
    let mut dev = volume();
    let mut v = Volume::mount(&mut dev).unwrap();
    let f = "SOUNDS";
    for i in 0..256 {
        add(&mut v, (f, &alloc::format!("S{i}.OHX")), &[i as u8]);
    }
    let all = list(&mut v, f);
    assert_eq!((all.len(), all[255].name.as_str()), (256, "S255.OHX"));
    assert_eq!(read(&mut v, Folder::new(f), "S200.OHX"), [200]);
    delete(&mut v, &all[200]);
    add(&mut v, (f, "NEW.OHX"), b"new");
    assert_eq!(list(&mut v, f)[200].name, "NEW.OHX");
}

#[test]
// TRLC-LINKS: REQ-FW-087
fn a_full_volume_takes_no_file() {
    let mut dev = volume();
    let mut v = Volume::mount(&mut dev).unwrap();
    let all = v.g.clusters() - 5;
    let bytes = all * v.g.cluster_bytes() as u32;
    assert!(reserve(&mut v, bytes).is_some());
    assert_eq!(reserve(&mut v, bytes + 1), None);
}

#[test]
// TRLC-LINKS: REQ-FW-083, REQ-FW-087
fn both_fats_stay_the_same_and_the_free_count_unknown() {
    let mut dev = volume();
    let mut v = Volume::mount(&mut dev).unwrap();
    let f = "MODELS";
    v.dev.data[SECTOR + 488..SECTOR + 492].fill(1);
    add(&mut v, (f, "A.OHM"), &content(300_000));
    let g = v.g;
    let fat = |n: u32| {
        let first = (g.reserved + n * g.fat_sectors) as usize * SECTOR;
        &dev.data[first..first + g.fat_sectors as usize * SECTOR]
    };
    assert!(fat(0) == fat(1));
    assert_eq!(dev.data[SECTOR + 488..SECTOR + 492], [0xFF; 4]);
}

#[test]
// TRLC-LINKS: REQ-FW-085
fn what_the_computer_hides_is_no_file() {
    let mut dev = volume();
    let mut v = Volume::mount(&mut dev).unwrap();
    let f = "SOUNDS";
    add(&mut v, (f, "A.OHX"), b"a");
    let (lba, at) = list(&mut v, f)[0].at;
    for attr in [HIDDEN | ARCHIVE, 0x0F, LABEL] {
        v.dev.data[lba as usize * SECTOR + at + 11] = attr;
        assert!(list(&mut v, f).is_empty(), "{attr:#x}");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-085
fn a_folder_that_ends_in_a_loop_is_still_read() {
    let mut dev = volume();
    let mut v = Volume::mount(&mut dev).unwrap();
    let f = "SOUNDS";
    add(&mut v, (f, "A.OHX"), b"a");
    let c = read_folder(&mut v, Folder::new(f)).unwrap().1.last;
    let (lba, at) = v.g.fat_entry(c);
    put32(&mut v.dev.data[lba as usize * SECTOR..], at, c);
    let mut v = Volume::mount(&mut dev).unwrap();
    assert_eq!(list(&mut v, f).len(), 64);
}

/// A small volume, quick to copy.
const SMALL: Geometry = Geometry {
    total: 140_000,
    spc: 2,
    reserved: 32,
    fats: 2,
    fat_sectors: 547,
};

#[test]
// TRLC-LINKS: REQ-FW-087, REQ-FW-350
fn each_part_of_entering_a_file_writes_two_sectors_at_most() {
    let mut dev = RamDev::new(SMALL.total, 0);
    format(&mut dev, &SMALL, 1).unwrap();
    let mut v = Volume::mount(&mut dev).unwrap();
    let f = "SOUNDS";
    // the largest file: its chain fills more than one sector of the FAT
    let size = 1 << 20;
    let new = New {
        name: "A.OHX",
        size,
        runs: &reserve(&mut v, size).unwrap(),
        folder: &read_folder(&mut v, Folder::new(f)).unwrap().1,
    };
    let mut writes = Vec::new();
    let mut before = v.dev.writes;
    whole(|part| {
        let done = v.commit(&new, part)?;
        writes.push(v.dev.writes - before);
        before = v.dev.writes;
        assert_eq!(
            list(&mut v, f).len(),
            done.is_some() as usize,
            "part {part}"
        );
        Ok(done)
    })
    .unwrap();
    assert!(writes.iter().all(|n| *n <= 2), "{writes:?}");
    assert!(writes.len() > 3, "{writes:?}");
}

// TRLC-LINKS: REQ-FW-087
fn set_fat<D: BlockDev>(v: &mut Volume<D>, c: u32, to: u32) {
    let (lba, at) = v.g.fat_entry(c);
    let mut b = [0; SECTOR];
    v.dev.read(lba, &mut b).unwrap();
    put32(&mut b, at, to);
    v.dev.write(lba, &b).unwrap();
    v.fat.0 = u32::MAX;
}

// TRLC-LINKS: REQ-FW-087
fn free_clusters<D: BlockDev>(v: &mut Volume<D>) -> Vec<u32> {
    let all = 2..v.g.clusters() + 2;
    all.filter(|c| v.next(*c) == Ok(0)).collect()
}

/// Take all free clusters but `left`, for a file that no folder has.
// TRLC-LINKS: REQ-FW-087
fn fill<D: BlockDev>(v: &mut Volume<D>, left: usize) {
    for c in &free_clusters(v)[left..] {
        set_fat(v, *c, END);
    }
}

#[test]
// TRLC-LINKS: REQ-FW-087
fn a_full_folder_grows_by_the_last_cluster() {
    let mut dev = RamDev::new(SMALL.total, 0);
    format(&mut dev, &SMALL, 1).unwrap();
    let mut v = Volume::mount(&mut dev).unwrap();
    let f = "SOUNDS";
    let full = SMALL.cluster_bytes() / 32;
    for i in list(&mut v, f).len().. {
        if read_folder(&mut v, Folder::new(f))
            .unwrap()
            .1
            .free
            .is_none()
        {
            break;
        }
        add(&mut v, (f, &alloc::format!("S{i}.OHX")), b"");
    }
    assert!(list(&mut v, f).len() >= full - 2);
    // room for the file alone: nothing is entered, and what is free stays free
    fill(&mut v, 1);
    let size = SMALL.cluster_bytes() as u32;
    let free = reserve(&mut v, size);
    let more = content(size);
    assert_eq!(enter(&mut v, (f, "MORE.OHX"), &more), Err(Error::Full));
    assert_eq!(reserve(&mut v, size), free);
    // and for the folder
    let e = list(&mut v, f).remove(0);
    delete(&mut v, &e);
    add(&mut v, (f, "IN.OHX"), b"");
    let (lba, at) = v.g.fat_entry(SMALL.clusters() + 1);
    put32(&mut v.dev.data[lba as usize * SECTOR..], at, 0);
    let mut v = Volume::mount(&mut dev).unwrap();
    // (the new cluster of the folder has old data in it)
    let last = SMALL.cluster_lba(SMALL.clusters() + 1) as usize * SECTOR;
    v.dev.data[last..last + size as usize].fill(b'A');
    let before = list(&mut v, f).len();
    add(&mut v, (f, "MORE.OHX"), &more);
    assert_eq!(list(&mut v, f).len(), before + 1);
    assert!(read(&mut v, Folder::new(f), "MORE.OHX") == more);
    assert_eq!(reserve(&mut v, 1), None);
}

#[test]
// TRLC-LINKS: REQ-FW-087, REQ-FW-251
fn a_power_cut_leaves_the_whole_file_or_none() {
    let mut base = RamDev::new(SMALL.total, 0);
    format(&mut base, &SMALL, 1).unwrap();
    base.writes = 0;
    for cut in 1..20 {
        let mut dev = base.clone();
        dev.tear_at = Some(cut);
        let mut v = Volume::mount(&mut dev).unwrap();
        let f = "SOUNDS";
        let (name, data) = ("A.OHX", content(200_000));
        let done = enter(&mut v, (f, name), &data);
        v.dev.tear_at = None;
        let mut v = Volume::mount(&mut dev).unwrap();
        let there = names(list(&mut v, f));
        assert!(done.is_err() || there == [name], "cut at write {cut}");
        if !there.is_empty() {
            assert!(
                read(&mut v, Folder::new(f), name) == data,
                "cut at write {cut}"
            );
        }
        if done.is_ok() {
            return;
        }
    }
    panic!("the file was never written");
}

/// A device that fails as long as it is told to, with other data in the buffer.
#[derive(Debug)]
struct Failing(RamDev, bool);

impl BlockDev for Failing {
    // TRLC-LINKS: REQ-FW-085
    fn sectors(&self) -> u32 {
        self.0.sectors()
    }
    // TRLC-LINKS: REQ-FW-085
    fn read(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), Error> {
        self.0.read(lba, buf)?;
        if self.1 {
            buf.fill(0xFF);
            return Err(Error::Io);
        }
        Ok(())
    }
    // TRLC-LINKS: REQ-FW-085
    fn write(&mut self, lba: u32, buf: &[u8]) -> Result<(), Error> {
        self.0.write(lba, buf)
    }
}

#[test]
// TRLC-LINKS: REQ-FW-085
fn a_failed_read_of_the_fat_leaves_nothing_behind() {
    let mut dev = Failing(volume(), false);
    let mut v = Volume::mount(&mut dev).unwrap();
    let first = v.next(2).unwrap();
    // another sector of the FAT fails to come, then the first one is wanted again
    v.dev.1 = true;
    assert_eq!(v.next(2 + 128), Err(Error::Io));
    v.dev.1 = false;
    assert_eq!(v.next(2), Ok(first));
}

/// Make SOUNDS `clusters` long, without a free place; the FAT entry of the last one is `end`.
// TRLC-LINKS: REQ-FW-087
fn long_folder(v: &mut Volume<RamDev>, clusters: usize, end: u32) {
    let first = read_folder(v, Folder::ROOT).unwrap().0[0].cluster;
    let more = free_clusters(v);
    let all = || {
        [first]
            .into_iter()
            .chain(more.iter().copied())
            .take(clusters)
    };
    let full = vec![b'A'; v.g.cluster_bytes()];
    for (c, next) in all().zip(all().skip(1).chain([end])) {
        v.dev.write(v.g.cluster_lba(c), &full).unwrap();
        set_fat(v, c, next);
    }
}

/// Enter a file into SOUNDS of a small volume that `change` damaged; the volume must stay as it was.
// TRLC-LINKS: REQ-FW-087
fn refused(change: impl Fn(&mut Volume<RamDev>)) -> Error {
    let mut dev = RamDev::new(SMALL.total, 0);
    format(&mut dev, &SMALL, 1).unwrap();
    let mut v = Volume::mount(&mut dev).unwrap();
    change(&mut v);
    let new = New {
        name: "A.OHX",
        size: 1,
        runs: &reserve(&mut v, 1).unwrap(),
        folder: &read_folder(&mut v, Folder::new("SOUNDS")).unwrap().1,
    };
    let before = v.dev.data.clone();
    let error = whole(|part| v.commit(&new, part)).unwrap_err();
    assert!(v.dev.data == before, "written before the error {error:?}");
    error
}

#[test]
// TRLC-LINKS: REQ-FW-087
fn a_folder_without_a_cluster_of_the_volume_does_not_grow() {
    for cluster in [0u16, 1, 0xFFFF] {
        let error = refused(|v| {
            let (lba, at) = read_folder(v, Folder::ROOT).unwrap().0[0].at;
            // 0x0FFF_FFFF looks like the end of a chain
            let high = if cluster == 0xFFFF { 0x0FFF } else { 0 };
            put16(&mut v.dev.data[lba as usize * SECTOR..], at + 20, high);
            put16(&mut v.dev.data[lba as usize * SECTOR..], at + 26, cluster);
        });
        assert_eq!(error, Error::NotFormatted, "{cluster:#x}");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-087
fn a_folder_whose_chain_does_not_end_does_not_grow() {
    for end in [0, 1, 0x0FFF_FFF7] {
        let error = refused(|v| long_folder(v, 2, end));
        assert_eq!(error, Error::NotFormatted, "{end:#x}");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-087
fn a_folder_grows_only_as_far_as_it_is_read() {
    assert_eq!(refused(|v| long_folder(v, 64, END)), Error::Full);
    assert_eq!(refused(|v| long_folder(v, 65, END)), Error::Full);
    let mut dev = RamDev::new(SMALL.total, 0);
    format(&mut dev, &SMALL, 1).unwrap();
    let mut v = Volume::mount(&mut dev).unwrap();
    long_folder(&mut v, 63, 0x0FFF_FFF8);
    add(&mut v, ("SOUNDS", "A.OHX"), b"a");
    assert_eq!(read(&mut v, Folder::new("SOUNDS"), "A.OHX"), b"a");
}

#[test]
// TRLC-LINKS: REQ-FW-087
fn the_first_two_entries_of_the_fat_are_no_free_clusters() {
    let mut dev = volume();
    let mut v = Volume::mount(&mut dev).unwrap();
    let free = reserve(&mut v, 5000);
    set_fat(&mut v, 0, 0);
    set_fat(&mut v, 1, 0);
    assert_eq!(reserve(&mut v, 5000), free);
}
