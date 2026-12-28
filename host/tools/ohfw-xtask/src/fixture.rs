// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! eMMC fixture for simulator scenarios: the factory image of our package (`helixlt-sim
//! mkemmc`) with the USB-drive region already claimed by the firmware's own claim code
//! (`ohfw_store::drive::claim`), so scenarios start like a unit after its first start without
//! simulating the 258 MiB uniformity read each time (`docs/host-testing.md` §2).
use crate::{run, Ctx};
use ohfw_app::app::store::allowed_slots;
use ohfw_app::drive::Drive;
use ohfw_app::files::{Files, Kind};
use ohfw_app::preset::ItemId;
use ohfw_app::upload::{Begin, Fail, Step, Upload, CHUNK};
use ohfw_store::kept::{Kept, AREAS};
use ohfw_store::slots;
use ohfw_store::{drive, fat, BlockDev, Error, SECTOR};
use soundpack::sha256::sha256;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

struct FileDev {
    f: File,
    first: u32,
    sectors: u32,
}

impl BlockDev for FileDev {
    // TRLC-LINKS: REQ-FW-024
    fn sectors(&self) -> u32 {
        self.sectors
    }
    // TRLC-LINKS: REQ-FW-024
    fn read(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), Error> {
        if lba as u64 + (buf.len() / SECTOR) as u64 > self.sectors as u64 {
            return Err(Error::Range);
        }
        self.f
            .seek(SeekFrom::Start((self.first + lba) as u64 * SECTOR as u64))
            .map_err(|_| Error::Io)?;
        self.f.read_exact(buf).map_err(|_| Error::Io)
    }
    // TRLC-LINKS: REQ-FW-024
    fn write(&mut self, lba: u32, buf: &[u8]) -> Result<(), Error> {
        if lba as u64 + (buf.len() / SECTOR) as u64 > self.sectors as u64 {
            return Err(Error::Range);
        }
        self.f
            .seek(SeekFrom::Start((self.first + lba) as u64 * SECTOR as u64))
            .map_err(|_| Error::Io)?;
        self.f.write_all(buf).map_err(|_| Error::Io)
    }
}

/// The drive's volume within its region.
struct Volume(FileDev);

impl BlockDev for Volume {
    // TRLC-LINKS: REQ-FW-024
    fn sectors(&self) -> u32 {
        drive::VOLUME_SECTORS
    }
    // TRLC-LINKS: REQ-FW-024
    fn read(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), Error> {
        self.0.read(drive::VOLUME_OFFSET + lba, buf)
    }
    // TRLC-LINKS: REQ-FW-024
    fn write(&mut self, lba: u32, buf: &[u8]) -> Result<(), Error> {
        self.0.write(drive::VOLUME_OFFSET + lba, buf)
    }
}

/// The library of the fixture: the items in `OHFW_SOUNDS` (a directory of .ohx, .ohi and .ohm
/// files) or, without it, the made-up ones of the previews, which no DSP can run.
// TRLC-LINKS: REQ-FW-024
pub fn library() -> Result<Vec<(Kind, Vec<u8>)>, String> {
    let Some(dir) = std::env::var_os("OHFW_SOUNDS") else {
        let made_up = ohfw_app::fixture::library();
        let files = made_up.files.into_iter();
        return Ok(files.map(|(f, data)| (f.kind, data)).collect());
    };
    let list = std::fs::read_dir(&dir).map_err(|e| format!("OHFW_SOUNDS: {e}"))?;
    let mut paths: Vec<PathBuf> = list.filter_map(|e| Some(e.ok()?.path())).collect();
    paths.sort();
    let items = paths.iter().filter_map(|p| Some((kind(p)?, p)));
    let items: Result<Vec<_>, String> = items.map(|(k, p)| Ok((k, crate::read(p)?))).collect();
    match items {
        Ok(i) if i.is_empty() => Err(format!("OHFW_SOUNDS: no sound in {}", dir.display())),
        items => items,
    }
}

/// A sound in `OHFW_SOUNDS/upload`: not on the drive of the fixture, for a scenario that uploads it.
// TRLC-LINKS: REQ-FW-024
pub fn to_upload(name: &str) -> Option<Vec<u8>> {
    waiting(&PathBuf::from(std::env::var_os("OHFW_SOUNDS")?), name)
}

// TRLC-LINKS: REQ-FW-024
fn waiting(sounds: &Path, name: &str) -> Option<Vec<u8>> {
    std::fs::read(sounds.join("upload").join(name).with_extension("ohx")).ok()
}

// TRLC-LINKS: REQ-FW-024
fn kind(p: &Path) -> Option<Kind> {
    let x = p.extension()?.to_str()?;
    let mut all = Kind::ALL.into_iter();
    all.find(|k| k.extension().eq_ignore_ascii_case(x))
}

/// What a player has allowed who has allowed every sound on the drive. Else the unit would ask before it
/// plays one; a scenario that uploads a sound allows it as Sound Studio does.
// TRLC-LINKS: REQ-FW-024, REQ-FW-414
fn all_allowed(items: &[(Kind, Vec<u8>)]) -> Vec<ItemId> {
    let id = |data: &[u8]| {
        let sha = sha256(data);
        core::array::from_fn(|i| sha[i])
    };
    let modules = items.iter().filter(|i| i.0 == Kind::Module);
    modules.map(|i| id(&i.1)).collect()
}

/// The first sectors of the store's three areas, in the order of the unit (docs/usb-drive.md §1 of the sounds).
const STORE: [u32; AREAS] = [
    drive::VOLUME_FIRST + drive::VOLUME_SECTORS + 0x800,
    drive::REGION_FIRST + 1,
    drive::VOLUME_FIRST + drive::VOLUME_SECTORS,
];

/// Store them as the unit does.
// TRLC-LINKS: REQ-FW-024, REQ-FW-414
fn store<D: BlockDev>(devs: [D; AREAS], ids: &[ItemId]) -> Result<Kept<D>, Error> {
    let mut s = Kept::open(devs)?;
    for (slot, b) in allowed_slots(ids) {
        s.write(slot, &b)?;
    }
    while s.is_waiting() {
        s.service()?;
    }
    Ok(s)
}

/// Put an item onto the drive as an upload does.
// TRLC-LINKS: REQ-FW-024
fn put(files: &mut impl Files, (kind, data): &(Kind, Vec<u8>)) -> Result<(), Fail> {
    let begin = Begin {
        kind: *kind,
        size: data.len() as u32,
        sha256: sha256(data),
        filename: "item".into(),
    };
    let mut u = Upload::new(1, begin)?;
    while !u.find_space(Some(0), files)? {}
    for (n, piece) in data.chunks(CHUNK as usize).enumerate() {
        u.data((n as u32 * CHUNK, piece))?;
        while u.write_some(files)?.is_none() {}
    }
    u.end(files)?;
    while !is_entered(u.step(files)?, &mut u) {}
    Ok(())
}

/// Whether the file is in its folder. One that is right goes there.
// TRLC-LINKS: REQ-FW-024
fn is_entered(s: Step, u: &mut Upload) -> bool {
    if let Step::Checked(item) = s {
        u.enter(item);
        return false;
    }
    matches!(s, Step::Entered(_))
}

/// A store with these settings, in the areas that it has on the unit.
// TRLC-LINKS: REQ-FW-024, REQ-FW-414
fn settings(img: &File, ids: &[ItemId]) -> Result<(), String> {
    let f = || img.try_clone().map_err(|e| e.to_string());
    let [a, b, c] = [f()?, f()?, f()?];
    let files = [a, b, c].into_iter().zip(STORE);
    let areas: Vec<_> = files
        .map(|(f, first)| FileDev {
            f,
            first,
            sectors: slots::SECTORS,
        })
        .collect();
    let areas = areas.try_into().map_err(|_| "three areas")?;
    store(areas, ids).map_err(|e| format!("settings: {e:?}"))?;
    Ok(())
}

/// Build `target/ohfw/emmc-fixture.img` from the current package.
// TRLC-LINKS: REQ-FW-024
pub fn fixture(ctx: &Ctx) -> Result<PathBuf, String> {
    let sim = crate::sim::simulator(ctx)?;
    let img = ctx.out.join("emmc-fixture.img");
    let _ = std::fs::remove_file(&img);
    run(Command::new(sim)
        .arg("mkemmc")
        .arg(ctx.out.join("ohfw-sim.hxf"))
        .arg("-o")
        .arg(&img))?;
    let f = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&img)
        .map_err(|e| e.to_string())?;
    let total = (f.metadata().map_err(|e| e.to_string())?.len() / SECTOR as u64) as u32;
    let mut dev = FileDev {
        f,
        first: drive::REGION_FIRST,
        sectors: drive::REGION_SECTORS,
    };
    let d = drive::claim(&mut dev, (total, 0x4F48_4657), |_| {})
        .map_err(|e| format!("claim: {e:?}"))?;
    let items = library()?;
    settings(&dev.f, &all_allowed(&items))?;
    let mut drive = Drive::new(Volume(dev));
    let filled = items.iter().try_for_each(|i| put(&mut drive, i));
    filled.map_err(|(_, why)| format!("library: {why}"))?;
    eprintln!(
        "emmc-fixture.img: {} library items, {total} sectors, drive region claimed (fill {:#04x})",
        items.len(),
        d.fill
    );
    Ok(img)
}

/// The fixture as `img`, with a drive that has `kb` KB left, all at its end.
// TRLC-LINKS: REQ-FW-024
pub fn nearly_full(ctx: &Ctx, img: &Path, kb: u32) -> Result<(), String> {
    run(Command::new("cp")
        .arg("--sparse=always")
        .arg(ctx.out.join("emmc-fixture.img"))
        .arg(img))?;
    let f = OpenOptions::new().read(true).write(true).open(img);
    let mut dev = Volume(FileDev {
        f: f.map_err(|e| e.to_string())?,
        first: drive::REGION_FIRST,
        sectors: drive::REGION_SECTORS,
    });
    leave(&mut dev, kb).map_err(|e| format!("a drive with {kb} KB left: {e:?}"))
}

/// Take all free space but the last `kb` KB.
// TRLC-LINKS: REQ-FW-024
fn leave(dev: &mut impl BlockDev, kb: u32) -> Result<(), Error> {
    let g = fat::Volume::mount(dev)?.g;
    let left = kb * 1024 / g.cluster_bytes() as u32;
    let first = g.clusters() + 2 - left;
    ohfw_app::fixture::fill_drive(dev, |c| c >= first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn the_end_of_the_drive_is_left() {
        let mut dev = ohfw_store::RamDev::new(fat::Geometry::DRIVE.total, 0);
        fat::format(&mut dev, &fat::Geometry::DRIVE, 1).unwrap();
        leave(&mut dev, 100).unwrap();
        let mut v = fat::Volume::mount(&mut dev).unwrap();
        let mut space = |kb: u32| {
            let mut s = fat::Search::new(Some(kb * 1024));
            while !v.search(&mut s).unwrap() {}
            s.space()
        };
        assert_eq!(
            space(100),
            Some(vec![(fat::Geometry::DRIVE.total - 200, 200)])
        );
        assert_eq!(space(101), None);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024, REQ-FW-414
    fn the_player_of_the_fixture_has_allowed_its_sounds() {
        let items = library().unwrap();
        let modules = items.iter().filter(|i| i.0 == Kind::Module).count();
        let ids = all_allowed(&items);
        assert_eq!(ids.len(), modules);
        let devs = [0; AREAS].map(|fill| ohfw_store::RamDev::new(slots::SECTORS, fill));
        let mut kept = store(devs, &ids).unwrap();
        assert_eq!(kept.ended(), None, "nothing is told at the first start");
        let kept = allowed_slots(&ids).map(|(slot, _)| kept.read(slot).unwrap().unwrap());
        let kept = kept.map(|b| ohfw_app::format::decode_allowed(&b));
        assert_eq!(kept.concat(), ids);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn a_sound_waits_for_its_upload_in_a_folder_of_its_own() {
        let sounds = std::env::temp_dir().join(format!("ohfw-xtask-{}", std::process::id()));
        std::fs::create_dir_all(sounds.join("upload")).unwrap();
        std::fs::write(sounds.join("upload/late.ohx"), b"late").unwrap();
        std::fs::write(sounds.join("middle.ohx"), b"middle").unwrap();
        assert_eq!(waiting(&sounds, "late").unwrap(), b"late");
        assert_eq!(waiting(&sounds, "middle"), None, "it is on the drive");
        std::fs::remove_dir_all(sounds).unwrap();
    }
}
