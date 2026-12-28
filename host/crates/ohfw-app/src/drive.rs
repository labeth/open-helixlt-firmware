// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The library's folders on the USB-drive volume.
use crate::files::{File, FileError, Files, Folder, Kind, Listing, Place, Search};
use alloc::vec::Vec;
use ohfw_store::fat::{bytes_of, read_at, write_at, Entry, New, Old, Volume};
use ohfw_store::{BlockDev, Error};

/// The volume `dev`, while the computer does not have it.
#[derive(Debug)]
pub struct Drive<D> {
    pub dev: D,
    /// The computer has the volume, or there is none: every access is refused.
    pub is_away: bool,
}

// TRLC-LINKS: REQ-FW-084, REQ-FW-250
fn failed(e: Error) -> FileError {
    match e {
        Error::Full => FileError::Full,
        _ => FileError::Io,
    }
}

impl<D: BlockDev> Drive<D> {
    // TRLC-LINKS: REQ-FW-250
    pub fn new(dev: D) -> Self {
        Drive {
            dev,
            is_away: false,
        }
    }

    // TRLC-LINKS: REQ-FW-084
    fn device(&mut self) -> Result<&mut D, FileError> {
        (!self.is_away)
            .then_some(&mut self.dev)
            .ok_or(FileError::Away)
    }
    // TRLC-LINKS: REQ-FW-250
    fn volume(&mut self) -> Result<Volume<'_, D>, FileError> {
        Volume::mount(self.device()?).map_err(failed)
    }
}

/// A file of the folder; where it lies is not known yet.
// TRLC-LINKS: REQ-FW-250
fn file((kind, e): (Kind, Entry)) -> File {
    File {
        kind,
        runs: Vec::new(),
        rest: e.cluster,
        at: e.at,
        before: e.before,
        size: e.size,
        name: e.name,
    }
}

/// Clusters that hold `bytes`.
// TRLC-LINKS: REQ-FW-250
fn clusters<D: BlockDev>(v: &Volume<D>, bytes: u32) -> usize {
    (bytes as usize).div_ceil(v.g.cluster_bytes())
}

impl<D: BlockDev> Files for Drive<D> {
    // TRLC-LINKS: REQ-FW-085, REQ-FW-250, REQ-FW-351
    // ENGMODEL-LINKS: FLOW-FW-DRIVE, DO-FW-LIBRARY-ITEM
    fn list(&mut self, l: &mut Listing) -> Result<Option<Vec<File>>, FileError> {
        let some = self.volume()?.read_on(&mut l.folder).map_err(failed)?;
        let files = some.map(|all| {
            let all = all.into_iter().filter(|e| !e.is_folder);
            all.map(|e| file((l.kind, e))).collect::<Vec<_>>()
        });
        l.files += files.as_ref().map_or(0, Vec::len);
        Ok(files)
    }
    // TRLC-LINKS: REQ-FW-085, REQ-FW-250, REQ-FW-351
    fn locate(&mut self, f: &mut File, end: u32) -> Result<bool, FileError> {
        let known = bytes_of(&f.runs);
        if known >= end as u64 {
            return Ok(true);
        }
        let mut v = self.volume()?;
        let left = clusters(&v, f.size - known as u32);
        let next = v.follow((f.rest, left), &mut f.runs);
        f.rest = next.map_err(failed)?;
        Ok(false)
    }
    // TRLC-LINKS: REQ-FW-084, REQ-FW-250
    fn read(&mut self, f: &File, at: u32, buf: &mut [u8]) -> Result<(), FileError> {
        read_at(self.device()?, (&f.runs, at), buf).map_err(failed)
    }
    // TRLC-LINKS: REQ-FW-087, REQ-FW-350
    // ENGMODEL-LINKS: FLOW-FW-UPLOAD
    fn search(&mut self, s: &mut Search) -> Result<bool, FileError> {
        self.volume()?.search(s).map_err(failed)
    }
    // TRLC-LINKS: REQ-FW-084, REQ-FW-087
    fn write(&mut self, f: &File, at: u32, data: &[u8]) -> Result<(), FileError> {
        let end = at as u64 + data.len() as u64;
        if !at.is_multiple_of(512) || end > f.size as u64 {
            return Err(FileError::Io);
        }
        write_at(self.device()?, (&f.runs, at), data).map_err(failed)
    }
    // TRLC-LINKS: REQ-FW-087, REQ-FW-350
    // ENGMODEL-LINKS: FLOW-FW-UPLOAD
    fn commit(
        &mut self,
        f: &File,
        (folder, part): (&Folder, usize),
    ) -> Result<Option<Place>, FileError> {
        let new = New {
            name: &f.name,
            size: f.size,
            runs: &f.runs,
            folder,
        };
        self.volume()?.commit(&new, part).map_err(failed)
    }
    // TRLC-LINKS: REQ-FW-254, REQ-FW-351
    fn delete(&mut self, f: &File, part: usize) -> Result<bool, FileError> {
        let old = Old {
            size: f.size,
            runs: &f.runs,
            name: &f.name,
            at: f.at,
            before: f.before,
        };
        self.volume()?.delete(&old, part).map_err(failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::{Quest, CLUSTER, MAX_FILE};
    use crate::fixture;
    use crate::library::tests::scanned;
    use crate::library::Library;
    use crate::upload::{Begin, Upload};
    use ohfw_screen::samples;
    use ohfw_store::fat::{format, Geometry};
    use ohfw_store::RamDev;

    // TRLC-LINKS: REQ-FW-083
    fn fresh() -> Drive<RamDev> {
        let mut dev = RamDev::new(Geometry::DRIVE.total, 0);
        format(&mut dev, &Geometry::DRIVE, 1).unwrap();
        Drive::new(dev)
    }

    /// All files of a folder, and the folder read to its end.
    // TRLC-LINKS: REQ-FW-250
    fn list(d: &mut Drive<RamDev>, kind: Kind) -> Result<(Vec<File>, Listing), FileError> {
        let (mut all, mut l) = (Vec::new(), Listing::new(kind));
        while let Some(some) = d.list(&mut l)? {
            all.extend(some);
        }
        Ok((all, l))
    }

    // TRLC-LINKS: REQ-FW-250
    fn entry(name: &str, size: u32) -> Entry {
        Entry {
            name: name.into(),
            is_folder: false,
            cluster: 0,
            size,
            at: (0, 0),
            before: [0; 2],
        }
    }

    // TRLC-LINKS: REQ-FW-250
    fn reserve(d: &mut Drive<RamDev>, size: u32) -> Result<File, FileError> {
        let mut s = Search::new(Some(size));
        while !d.search(&mut s)? {}
        let runs = s.space().ok_or(FileError::Full)?;
        Ok(File {
            runs,
            ..file((Kind::Module, entry("A", size)))
        })
    }

    // TRLC-LINKS: REQ-FW-250
    fn put(d: &mut Drive<RamDev>, (kind, name): (Kind, &str), data: &[u8]) {
        let mut f = reserve(d, data.len() as u32).unwrap();
        d.write(&f, 0, data).unwrap();
        f.name = name.into();
        let to = list(d, kind).unwrap().1.folder;
        assert!((0..9).any(|part| d.commit(&f, (&to, part)).unwrap().is_some()));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-085, REQ-FW-250, REQ-FW-254, REQ-FW-280
    fn the_library_is_what_the_folders_hold() {
        let mut d = fresh();
        let good = fixture::file(&fixture::module(&samples::DRIVE));
        put(&mut d, (Kind::Module, "GOOD.OHX"), &good);
        put(&mut d, (Kind::Module, "BAD.OHX"), &good[..good.len() - 9]);
        put(&mut d, (Kind::Ir, "ROOM.OHI"), &fixture::ir("Room", 512));
        let mut l = scanned(&mut d);
        let titles: Vec<_> = l.items().iter().map(|i| i.title.as_str()).collect();
        assert_eq!(titles, [samples::DRIVE.name, "Room"]);
        assert_eq!(l.refused()[0].0, "BAD.OHX");
        let id = l.items()[0].id;
        l.delete(&id, &mut d).unwrap();
        let left = list(&mut d, Kind::Module).unwrap().0;
        assert_eq!((left.len(), left[0].name.as_str()), (1, "BAD.OHX"));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-084, REQ-FW-087
    fn nothing_outside_a_reserved_file_is_written() {
        let mut d = fresh();
        let f = reserve(&mut d, 1000).unwrap();
        let writes = d.dev.writes;
        for (at, n) in [
            (0, 1001),
            (512, 512),
            (1024, 1),
            (100, 5),
            (u32::MAX - 511, 1),
        ] {
            let r = d.write(&f, at, &[1; 1024][..n]);
            assert_eq!(r, Err(FileError::Io), "{n} bytes at {at}");
        }
        assert_eq!(d.dev.writes, writes);
        assert_eq!(d.write(&f, 512, &[1; 488]), Ok(()));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-084
    fn nothing_is_read_while_the_computer_has_the_drive() {
        let mut d = fresh();
        put(&mut d, (Kind::Ir, "A.OHI"), b"a");
        let f = list(&mut d, Kind::Ir).unwrap().0.remove(0);
        d.is_away = true;
        assert_eq!(list(&mut d, Kind::Ir).unwrap_err(), FileError::Away);
        assert_eq!(d.read(&f, 0, &mut [0]), Err(FileError::Away));
        assert_eq!(d.write(&f, 0, b"b"), Err(FileError::Away));
        let changes = [d.delete(&f, 0).map(|_| ()), reserve(&mut d, 1).map(|_| ())];
        assert_eq!(changes, [Err(FileError::Away); 2]);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-087, REQ-FW-254
    fn space_that_a_deletion_frees_is_found() {
        let mut d = fresh();
        let good = fixture::file(&fixture::module(&samples::DRIVE));
        put(&mut d, (Kind::Module, "GOOD.OHX"), &good);
        fixture::fill_drive(&mut d.dev, |_| false).unwrap();
        let mut l = scanned(&mut d);
        let begin = Begin {
            kind: Kind::Module,
            size: good.len() as u32,
            sha256: [0; 32],
            filename: "a.ohx".into(),
        };
        let mut u = Upload::new(1, begin).unwrap();
        assert_eq!(u.find_space(l.freed(), &mut d), Ok(false));
        // it lies where the search has been already
        let id = l.items()[0].id;
        l.delete(&id, &mut d).unwrap();
        let before = d.dev.moved;
        assert_eq!(u.find_space(l.freed(), &mut d), Ok(false));
        assert_eq!(d.dev.moved, before, "it waits for the end of the deletion");
        while l.freed().is_none() {
            l.scan(&mut d);
        }
        let found = (0..2000).map(|_| u.find_space(l.freed(), &mut d));
        assert_eq!(found.into_iter().find(|r| *r != Ok(false)), Some(Ok(true)));
    }

    /// What a count of the free bytes says, in clusters.
    // TRLC-LINKS: REQ-FW-352
    fn free(d: &mut Drive<RamDev>, l: &Library) -> u32 {
        let mut q = Quest::new(None);
        let s = (0..).find_map(|_| q.step(l.freed(), d).unwrap());
        s.unwrap().found / CLUSTER
    }

    #[test]
    // TRLC-LINKS: REQ-FW-352
    fn free_space_is_counted_wherever_it_lies() {
        // the three folders, the root and its text take a cluster each
        let empty = Geometry::DRIVE.clusters() - 5;
        let l = Library::default();
        let count = |leave: fn(u32) -> bool| {
            let mut d = fresh();
            fixture::fill_drive(&mut d.dev, leave).unwrap();
            free(&mut d, &l)
        };
        let gap = |c| (1000..1700).contains(&c);
        let last = |c| c == Geometry::DRIVE.clusters() + 1;
        let some = [count(|_| true), count(|_| false), count(gap), count(last)];
        assert_eq!(some, [empty, 0, 700, 1]);
        let every = (7..Geometry::DRIVE.clusters() + 2).step_by(1000).count();
        assert_eq!(count(|c| c % 1000 == 7), every as u32);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-352, REQ-FW-254
    fn a_deleted_file_leaves_what_it_took() {
        let mut d = fresh();
        let before = free(&mut d, &Library::default());
        let good = fixture::file(&fixture::module(&samples::DRIVE));
        put(&mut d, (Kind::Module, "GOOD.OHX"), &good);
        let mut l = scanned(&mut d);
        let size = (good.len() as u32).div_ceil(CLUSTER);
        assert_eq!(free(&mut d, &l), before - size);
        let id = l.items()[0].id;
        l.delete(&id, &mut d).unwrap();
        while l.freed().is_none() {
            l.scan(&mut d);
        }
        assert_eq!(free(&mut d, &l), before);
    }

    /// The most sectors that a step of `work` moves.
    // TRLC-LINKS: REQ-FW-351
    fn most(d: &mut Drive<RamDev>, mut work: impl FnMut(&mut Drive<RamDev>) -> bool) -> usize {
        let mut most = 0;
        loop {
            let before = d.dev.moved;
            let is_over = work(d);
            most = most.max(d.dev.moved - before);
            if is_over {
                return most;
            }
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-350, REQ-FW-351
    fn no_step_moves_many_sectors() {
        let mut d = fresh();
        for i in 0..200 {
            put(&mut d, (Kind::Module, &alloc::format!("S{i}.OHX")), &[1]);
        }
        // every 200th cluster is free: a file of 1 MB has pieces in each sector of the FAT
        fixture::fill_drive(&mut d.dev, |c| c % 200 == 0).unwrap();
        let size = MAX_FILE;
        let mut f = file((Kind::Module, entry("LARGE.OHX", size)));
        let mut s = Search::new(Some(size));
        let search = most(&mut d, |d| d.search(&mut s).unwrap());
        f.runs = s.space().unwrap();
        let mut l = Listing::new(Kind::Module);
        let folder = most(&mut d, |d| d.list(&mut l).unwrap().is_none());
        assert_eq!(l.files, 200);
        let mut part = 0;
        let commit = most(&mut d, |d| {
            part += 1;
            d.commit(&f, (&l.folder, part - 1)).unwrap().is_some()
        });
        let (mut all, _) = list(&mut d, Kind::Module).unwrap();
        let mut f = all.pop().unwrap();
        let locate = most(&mut d, |d| d.locate(&mut f, size).unwrap());
        assert_eq!((f.name.as_str(), f.runs.len()), ("LARGE.OHX", 512));
        let mut part = 0;
        let delete = most(&mut d, |d| {
            part += 1;
            d.delete(&f, part - 1).unwrap()
        });
        let all = [search, folder, commit, locate, delete];
        assert!(all.iter().all(|n| (2..=6).contains(n)), "{all:?}");
    }
}
