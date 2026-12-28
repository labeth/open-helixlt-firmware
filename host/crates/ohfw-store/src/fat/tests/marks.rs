// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! What only a computer reads: the free space, the copies, the flags and the folder entries. The unit never looks
//! at most of it, so these tests read the sectors themselves, before and after everything that changes a volume:
//! formatting it, entering a file and deleting one.
use super::*;
use alloc::format;

/// Sector of the free space, and of its copy beside the copy of the boot sector.
const INFO: u32 = 1;
const INFO_COPY: u32 = 7;
const UNKNOWN: u32 = u32::MAX;

/// `n` sectors from `lba` on.
// TRLC-LINKS: REQ-FW-083
fn sectors(dev: &RamDev, lba: u32, n: u32) -> &[u8] {
    let bytes = |n: u32| (n as usize).saturating_mul(SECTOR);
    dev.data.split_at(bytes(lba)).1.split_at(bytes(n)).0
}

/// The two FATs.
// TRLC-LINKS: REQ-FW-083
fn fats(dev: &RamDev) -> [&[u8]; 2] {
    let all = sectors(dev, SMALL.reserved, 2 * SMALL.fat_sectors);
    all.split_at(all.len() / 2).into()
}

/// The entries of the first FAT, by cluster.
// TRLC-LINKS: REQ-FW-083
fn entries(dev: &RamDev) -> Vec<u32> {
    let [first, _] = fats(dev);
    let all = first.chunks(4).map(|e| get32(e, 0) & END);
    all.take(SMALL.clusters().saturating_add(2) as usize)
        .collect()
}

// TRLC-LINKS: REQ-FW-083
fn clusters_with(dev: &RamDev, is_wanted: impl Fn(u32) -> bool) -> Vec<u32> {
    let all = (0..).zip(entries(dev)).skip(2);
    all.filter(|(_, e)| is_wanted(*e)).map(|(c, _)| c).collect()
}

/// The marks of the sector, the count of free clusters and the hint where to look for one.
// TRLC-LINKS: REQ-FW-083
fn info(dev: &RamDev, lba: u32) -> ([u32; 3], u32, u32) {
    let at = |o| get32(sectors(dev, lba, 1), o);
    ([0, 484, 508].map(at), at(488), at(492))
}

/// Leave the volume as a computer does that has counted, and was not told to eject it.
// TRLC-LINKS: REQ-FW-083
fn as_a_computer_leaves_it(dev: &mut RamDev) {
    let free = clusters_with(dev, |e| e == 0);
    let mut b = info_sector();
    put32(&mut b, 488, free.len() as u32);
    put32(&mut b, 492, free.first().copied().unwrap_or(UNKNOWN));
    dev.write(INFO, &b).unwrap();
    let mut b = [0; SECTOR];
    dev.read(SMALL.reserved, &mut b).unwrap();
    put32(&mut b, 4, 0x07FF_FFFF);
    for lba in [SMALL.reserved, SMALL.reserved + SMALL.fat_sectors] {
        dev.write(lba, &b).unwrap();
    }
}

enum Change {
    Enter(&'static str, String, u32),
    Delete(&'static str, String),
}
use Change::{Delete, Enter};

/// Every kind of file in every state of a folder: empty, of one cluster, over sectors of the FAT, in pieces, the
/// one for which the folder grows, and each of them deleted.
// TRLC-LINKS: REQ-FW-087, REQ-FW-254
fn changes() -> Vec<Change> {
    let enter = |folder, name: &str, size| Enter(folder, name.into(), size);
    let delete = |folder, name: &str| Delete(folder, name.into());
    let mut all = vec![
        enter("IRS", "ONE.OHI", 1),
        enter("MODELS", "LONG.OHM", 200_000),
        delete("IRS", "ONE.OHI"),
        enter("IRS", "PIECES.OHI", 3000),
    ];
    // a cluster of a folder has 32 places, two of them for the folder and its parent
    all.extend((0..31).map(|i| enter("SOUNDS", &format!("S{i}.OHX"), i % 2)));
    all.extend([
        delete("SOUNDS", "S30.OHX"),
        delete("SOUNDS", "S1.OHX"),
        delete("MODELS", "LONG.OHM"),
        delete("IRS", "PIECES.OHI"),
        enter("SOUNDS", "AGAIN.OHX", 1),
    ]);
    all
}

/// Do a change on a volume just mounted; `see` looks at the device after each part, and is told what was done and
/// whether it was the last part.
// TRLC-LINKS: REQ-FW-087, REQ-FW-254
fn change(dev: &mut RamDev, what: &Change, see: impl Fn(&RamDev, &str, bool)) {
    let v = &mut Volume::mount(dev).unwrap();
    match what {
        Enter(folder, name, size) => {
            let runs = &reserve(v, *size).unwrap();
            let folder = &read_folder(v, Folder::new(folder)).unwrap().1;
            let new = New {
                name,
                size: *size,
                runs,
                folder,
            };
            whole(|part| {
                let done = v.commit(&new, part)?;
                see(
                    v.dev,
                    &format!("{name} entered, part {part}"),
                    done.is_some(),
                );
                Ok(done.map(|_| ()))
            })
        }
        Delete(folder, name) => {
            let all = list(v, folder);
            let e = all.iter().find(|e| e.name == *name).unwrap();
            let runs = &runs(v, e);
            let old = Old {
                size: e.size,
                runs,
                name: &e.name,
                at: e.at,
                before: e.before,
            };
            whole(|part| {
                let done = v.delete(&old, part)?;
                see(v.dev, &format!("{name} deleted, part {part}"), done);
                Ok(done.then_some(()))
            })
        }
    }
    .unwrap();
}

/// All changes one after the other, each on a volume that a computer had before.
// TRLC-LINKS: REQ-FW-087, REQ-FW-254
fn after_each_part(see: impl Fn(&RamDev, &str, bool)) {
    let mut dev = RamDev::new(SMALL.total, 0);
    format(&mut dev, &SMALL, 1).unwrap();
    for what in changes() {
        as_a_computer_leaves_it(&mut dev);
        change(&mut dev, &what, &see);
    }
}

#[test]
// TRLC-LINKS: REQ-FW-083, REQ-FW-087, REQ-FW-254
fn the_free_space_is_right_or_unknown_whenever_the_power_goes() {
    after_each_part(|dev, when, _| {
        let free = clusters_with(dev, |e| e == 0);
        let (marks, count, hint) = info(dev, INFO);
        assert_eq!(marks, [0x4161_5252, 0x6141_7272, 0xAA55_0000], "{when}");
        let is_right = count == UNKNOWN || count == free.len() as u32;
        assert!(is_right, "{when}: {count}, not {}", free.len());
        assert!(hint == UNKNOWN || free.contains(&hint), "{when}: {hint}");
    });
}

#[test]
// TRLC-LINKS: REQ-FW-083, REQ-FW-087, REQ-FW-254
fn a_change_keeps_the_copies_and_what_the_computer_noted() {
    let mut fresh = RamDev::new(SMALL.total, 0);
    format(&mut fresh, &SMALL, 1).unwrap();
    assert!(sectors(&fresh, 0, 1) == sectors(&fresh, 6, 1));
    assert_eq!(info(&fresh, INFO_COPY), info(&fresh, INFO));
    after_each_part(|dev, when, _| {
        let [first, second] = fats(dev);
        // the kind of drive, and that it was not ejected
        let start = (get32(first, 0), get32(first, 4));
        assert_eq!(start, (0x0FFF_FFF8, 0x07FF_FFFF), "{when}");
        let is_kept = |lba, n| sectors(dev, lba, n) == sectors(&fresh, lba, n);
        let rest = is_kept(0, 1) && is_kept(2, SMALL.reserved - 2);
        assert!(first == second && rest, "{when}");
    });
}

/// The clusters of a chain.
// TRLC-LINKS: REQ-FW-085
fn chain(fat: &[u32], first: u32) -> Vec<u32> {
    let next = |c: &u32| fat.get(*c as usize).copied();
    let all = core::iter::successors(Some(first), next);
    all.take_while(|c| (2..END).contains(c))
        .take(fat.len())
        .collect()
}

/// The entries in use of a folder, without the ones for itself and its parent.
// TRLC-LINKS: REQ-FW-085
fn folder(dev: &RamDev, clusters: &[u32]) -> Vec<Vec<u8>> {
    let content = |c: &u32| sectors(dev, SMALL.cluster_lba(*c), SMALL.spc);
    let all = clusters.iter().flat_map(|c| content(c).chunks(32));
    let used = all.take_while(|e| !e.starts_with(&[0]));
    let own = |e: &&[u8]| !e.starts_with(&[0xE5]) && !e.starts_with(b".");
    used.filter(own).map(<[u8]>::to_vec).collect()
}

// TRLC-LINKS: REQ-FW-083, REQ-FW-087
fn is_date(d: u16) -> bool {
    (1..=12).contains(&(d >> 5 & 15)) && (1..=31).contains(&(d & 31))
}

/// The clusters of the file or folder with the entry `e`, and of all that is in it. Its size, its chain and its
/// dates must be what a computer expects.
// TRLC-LINKS: REQ-FW-083, REQ-FW-085, REQ-FW-087
fn checked((dev, fat): (&RamDev, &[u32]), e: &[u8]) -> Vec<u32> {
    let first = (get16(e, 20) as u32) << 16 | get16(e, 26) as u32;
    let mut clusters = chain(fat, first);
    let (name, rest) = e.split_at(11);
    let name = String::from_utf8_lossy(name);
    let dates = [16, 18, 24].map(|at| is_date(get16(e, at)));
    assert_eq!(dates, [true; 3], "{name}");
    let want = (get32(e, 28) as usize).div_ceil(SMALL.cluster_bytes());
    if rest.starts_with(&[FOLDER]) {
        assert_eq!(want, 0, "{name}: a folder has no size");
        let inside = folder(dev, &clusters);
        clusters.extend(inside.iter().flat_map(|e| checked((dev, fat), e)));
    } else {
        assert_eq!((clusters.len(), first == 0), (want, want == 0), "{name}");
    }
    clusters
}

#[test]
// TRLC-LINKS: REQ-FW-083, REQ-FW-087, REQ-FW-254
fn a_check_of_the_drive_finds_nothing_after_a_change() {
    after_each_part(|dev, when, is_last| {
        if !is_last {
            return;
        }
        let fat = entries(dev);
        let root = chain(&fat, 2);
        let files = folder(dev, &root);
        let mut used: Vec<u32> = files.iter().flat_map(|e| checked((dev, &fat), e)).collect();
        used.extend(root);
        used.sort_unstable();
        // no cluster is lost, and none belongs to two files
        assert!(used == clusters_with(dev, |e| e != 0), "{when}");
    });
}
