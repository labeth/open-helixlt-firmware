// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Files that a computer has put on the drive: with long names, and with the notes that only it reads.
#![allow(
    clippy::arithmetic_side_effects,
    reason = "the numbers are the test's own, and a sum that overflows fails it"
)]
use super::*;

/// Entries of a folder in a sector and in a cluster of the small volume.
const IN_SECTOR: usize = SECTOR / 32;
const IN_CLUSTER: usize = IN_SECTOR * SMALL.spc as usize;
const SOUNDS: &str = "SOUNDS";

/// A volume whose folder of sounds has three clusters, and these.
// TRLC-LINKS: REQ-FW-399
fn grown() -> (RamDev, Vec<u32>) {
    let mut dev = RamDev::new(SMALL.total, 0);
    format(&mut dev, &SMALL, 1).unwrap();
    let mut v = Volume::mount(&mut dev).unwrap();
    let mut folder = Folder::new(SOUNDS);
    folder = read_folder(&mut v, folder).unwrap().1;
    let chain = vec![folder.last, 5000, 7000];
    for link in [[folder.last, 5000], [5000, 7000], [7000, END]] {
        v.set_sector(&[link.into()]).unwrap();
    }
    (dev, chain)
}

/// The bytes of entry `n` of the folder in the clusters `chain`.
// TRLC-LINKS: REQ-FW-399
fn entry<'d>(dev: &'d mut RamDev, chain: &[u32], n: usize) -> &'d mut [u8] {
    let lba = SMALL.cluster_lba(chain[n / IN_CLUSTER]) as usize;
    dev.data[lba * SECTOR..][n % IN_CLUSTER * 32..][..32].as_mut()
}

/// The entries of a file with a long name in `parts`, as a computer writes them: the last part first.
// TRLC-LINKS: REQ-FW-399
fn named(name: &str, parts: usize) -> Vec<[u8; 32]> {
    let short = short_name(name);
    // the checksum as Microsoft's document gives it
    let sum = short.iter().fold(0u8, |sum, b| {
        let high = if sum & 1 == 1 { 0x80u8 } else { 0 };
        high.wrapping_add(sum >> 1).wrapping_add(*b)
    });
    let part = |n: usize| {
        let mut e = [b'n'; 32];
        let is_last = n == parts;
        (e[0], e[11], e[13]) = (n as u8 | if is_last { 0x40 } else { 0 }, 0x0F, sum);
        e
    };
    let own = folder_entry((short, ARCHIVE), (0, 0));
    (1..=parts).rev().map(part).chain([own]).collect()
}

/// Whether deleting a file with a name in `parts`, whose first part is entry `at`, takes these entries away and no
/// other. Between two files with long names.
// TRLC-LINKS: REQ-FW-399
fn is_taken_away((dev, chain): (&mut RamDev, &[u32]), at: usize, parts: usize) -> bool {
    let all = [
        named("BEFORE.OHX", 2),
        named("GONE.OHX", parts),
        named("AFTER.OHX", 1),
    ];
    let mut n = at - 3;
    for e in all.concat() {
        entry(dev, chain, n).copy_from_slice(&e);
        n += 1;
    }
    let before = [at - 3, at, at + parts + 1, at + parts + 3];
    let mut v = Volume::mount(dev).unwrap();
    let file = list(&mut v, SOUNDS)
        .into_iter()
        .find(|e| e.name == "GONE.OHX");
    delete(&mut v, &file.unwrap());
    let mut want = all.concat();
    want[3..=parts + 3].iter_mut().for_each(|e| e[0] = FREE);
    let mut is_so = (before[0]..before[3]).zip(&want);
    is_so.all(|(n, e)| entry(dev, chain, n) == e)
}

#[test]
// TRLC-LINKS: REQ-FW-254, REQ-FW-399
fn a_deleted_file_leaves_nothing_of_its_long_name() {
    let (dev, chain) = grown();
    for parts in [0, 1, 3, 15, 16, 17, 20] {
        let mut dev = dev.clone();
        for at in 5..=IN_CLUSTER + 5 {
            let is_so = is_taken_away((&mut dev, &chain), at, parts);
            assert!(is_so, "{parts} parts from entry {at} on");
        }
    }
}

#[test]
// TRLC-LINKS: REQ-FW-399
fn a_name_that_belongs_to_another_file_stays() {
    let (mut dev, chain) = grown();
    let mut entries = named("OTHER.OHX", 2);
    entries[2] = folder_entry((short_name("GONE.OHX"), ARCHIVE), (0, 0));
    for (n, e) in (5..).zip(&entries) {
        entry(&mut dev, &chain, n).copy_from_slice(e);
    }
    let mut v = Volume::mount(&mut dev).unwrap();
    let file = list(&mut v, SOUNDS).remove(0);
    delete(&mut v, &file);
    let left = [5, 6, 7].map(|n| entry(&mut dev, &chain, n)[0]);
    assert_eq!(left, [0x42, 1, FREE]);
}

#[test]
// TRLC-LINKS: REQ-FW-087, REQ-FW-254
fn the_four_bits_that_are_no_part_of_an_entry_stay() {
    let mut dev = RamDev::new(SMALL.total, 0);
    format(&mut dev, &SMALL, 1).unwrap();
    let at = |c: u32| {
        let (lba, at) = SMALL.fat_entry(c);
        lba as usize * SECTOR + at
    };
    let marked = [100, 101].map(|c| (at(c), c));
    for (at, _) in marked {
        dev.data[at + 3] = 0x30;
    }
    let mut v = Volume::mount(&mut dev).unwrap();
    v.set_sector(&[(100, 101), (101, END)]).unwrap();
    let raw = |dev: &RamDev| marked.map(|(at, _)| get32(&dev.data, at));
    assert_eq!(raw(v.dev), [0x3000_0065, 0x3FFF_FFFF]);
    v.set_sector(&[(100, 0), (101, 0)]).unwrap();
    assert_eq!(raw(v.dev), [0x3000_0000; 2]);
}

#[test]
// TRLC-LINKS: REQ-FW-087
fn the_free_count_is_where_the_boot_sector_says() {
    const COUNT: usize = 488;
    for (says, written) in [(1, Some(1)), (3, Some(3)), (0, None), (0xFFFF, None)] {
        let mut dev = RamDev::new(SMALL.total, 0);
        format(&mut dev, &SMALL, 1).unwrap();
        put16(&mut dev.data, 48, says);
        for lba in 1..4 {
            dev.data[lba * SECTOR + COUNT..][..4].fill(7);
        }
        let before = dev.data[..4 * SECTOR].to_vec();
        let mut v = Volume::mount(&mut dev).unwrap();
        add(&mut v, ("IRS", "A.OHI"), b"a");
        let is_changed = |lba: &usize| {
            let sector = |b: &[u8]| b[lba * SECTOR..][..SECTOR].to_vec();
            sector(&before) != sector(&dev.data)
        };
        let changed: Vec<usize> = (0..4).filter(is_changed).collect();
        assert_eq!(changed.first().copied(), written, "{says}");
        assert!(changed.len() < 2, "{says}: {changed:?}");
    }
}
