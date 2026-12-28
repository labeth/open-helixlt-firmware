// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The backup of the presets, as the player meets it: the store and its backup are the unit's own code, on
//! memory in place of the eMMC.
use super::*;
use alloc::rc::Rc;
use core::cell::RefCell;
use ohfw_store::kept::{Kept, AREAS};
use ohfw_store::slots::SECTORS;
use ohfw_store::{BlockDev, Error, RamDev};

/// A window that outlives the application on it. It can refuse all writes, and reads up to a sector.
#[derive(Clone, Debug)]
struct Chip(Rc<RefCell<(RamDev, bool, u32)>>);

impl BlockDev for Chip {
    // TRLC-LINKS: REQ-FW-357
    fn sectors(&self) -> u32 {
        SECTORS
    }
    // TRLC-LINKS: REQ-FW-357
    fn read(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), Error> {
        let (dev, _, deaf) = &mut *self.0.borrow_mut();
        if (1..*deaf).contains(&lba) {
            return Err(Error::Io);
        }
        dev.read(lba, buf)
    }
    // TRLC-LINKS: REQ-FW-357
    fn write(&mut self, lba: u32, buf: &[u8]) -> Result<(), Error> {
        let (dev, fails, _) = &mut *self.0.borrow_mut();
        if *fails {
            return Err(Error::Io);
        }
        dev.write(lba, buf)
    }
}

/// The store and the backup of a unit that is switched on and off.
struct Memory([Chip; AREAS]);

impl Memory {
    // TRLC-LINKS: REQ-FW-357
    fn new() -> Self {
        let chip = || Chip(Rc::new(RefCell::new((RamDev::new(SECTORS, 0), false, 0))));
        Memory([chip(), chip(), chip()])
    }
    // TRLC-LINKS: REQ-FW-357
    fn on(&self) -> App {
        App::new(Box::new(Kept::open(self.0.clone()).unwrap()), 0)
    }
    // TRLC-LINKS: REQ-FW-357
    fn fails(&self, fails: bool) {
        self.0.iter().for_each(|c| c.0.borrow_mut().1 = fails);
    }
    /// The store is as on a new unit; its backup is there.
    // TRLC-LINKS: REQ-FW-363
    fn lose_the_store(&self) {
        self.0[0].0.borrow_mut().0 = RamDev::new(SECTORS, 0);
    }
}

/// Passes until the unit says something new; what it says.
// TRLC-LINKS: REQ-FW-357
fn says(a: &mut App) -> String {
    let before = a.message.take();
    for _ in 0..20_000 {
        a.service_storage();
        if let Some((text, _)) = &a.message {
            return text.clone();
        }
    }
    panic!("nothing after {before:?}");
}

/// What the unit has just said.
// TRLC-LINKS: REQ-FW-357
fn said(a: &mut App) -> String {
    a.message.take().unwrap().0
}

// TRLC-LINKS: REQ-FW-357
fn choose(a: &mut App, title: &str) {
    let rows = a.rows();
    let row = rows.iter().find(|r| r.title == title);
    let (f, n) = row.unwrap().push.unwrap();
    f(a, n);
}

/// A unit with the preset "Mine" at 8, of which there is a backup, and which is then reset.
// TRLC-LINKS: REQ-FW-357
fn reset(m: &Memory) -> App {
    let mut a = m.on();
    a.store_preset(7, &Preset::empty("Mine"));
    a.settings.brightness = 33;
    a.save_settings();
    a.open(Page::Settings);
    choose(&mut a, "Back up");
    assert_eq!(says(&mut a), "Backup written");
    a.factory_reset();
    a
}

#[test]
// TRLC-LINKS: REQ-FW-081, REQ-FW-096, REQ-FW-357
fn a_backup_put_back_is_what_the_unit_goes_on_with() {
    let m = Memory::new();
    let mut a = reset(&m);
    let songs = a.songs.clone();
    assert_ne!((a.names[7].as_str(), a.settings.brightness), ("Mine", 33));
    a.open(Page::Restore);
    choose(&mut a, "Restore it");
    assert_eq!(a.message.as_ref().unwrap().0, "Putting the backup back");
    assert_eq!(says(&mut a), "Backup restored");
    assert_eq!((a.names[7].as_str(), a.settings.brightness), ("Mine", 33));
    assert!(a.songs == songs && !songs.is_empty());
}

#[test]
// TRLC-LINKS: REQ-FW-351, REQ-FW-357
fn what_was_put_back_is_read_one_slot_in_a_pass() {
    let m = Memory::new();
    let mut a = reset(&m);
    a.copy_store(true);
    let moved = |m: &Memory| {
        let of = |c: &Chip| c.0.borrow().0.moved;
        m.0.iter().map(of).sum::<usize>()
    };
    let mut most = 0;
    a.message = None;
    for _ in 0..20_000 {
        let before = moved(&m);
        a.service_storage();
        most = most.max(moved(&m) - before);
    }
    assert!(a.message.is_some(), "it is over");
    // a block, at the end the preset that plays
    assert!(most <= 16, "{most}");
}

#[test]
// TRLC-LINKS: REQ-FW-357
fn nothing_is_saved_while_the_backup_is_put_back() {
    let m = Memory::new();
    let mut a = reset(&m);
    a.copy_store(true);
    let text = "Not saved: the backup is being put back";
    a.save_preset(2);
    assert_eq!(said(&mut a), text);
    a.save_settings();
    assert_eq!(said(&mut a), text);
    a.factory_reset();
    assert_eq!(said(&mut a), "Not now: the backup is being put back");
    assert_eq!(says(&mut a), "Backup restored");
    a.save_preset(2);
    assert_eq!(a.message.as_ref().unwrap().0, "Saved to 003");
}

#[test]
// TRLC-LINKS: REQ-FW-358
fn a_restore_that_was_cut_changes_nothing() {
    let m = Memory::new();
    let mut a = reset(&m);
    a.store_preset(9, &Preset::empty("New"));
    let _ = [0; 2000].map(|_| a.service_storage());
    a.copy_store(true);
    let _ = [0; 300].map(|_| a.service_storage());
    let mut a = m.on();
    assert_eq!((a.names[7].as_str(), a.names[9].as_str()), ("", "New"));
    a.copy_store(true);
    assert_eq!(says(&mut a), "Backup restored");
    assert_eq!((a.names[7].as_str(), a.names[9].as_str()), ("Mine", ""));
}

#[test]
// TRLC-LINKS: REQ-FW-363
fn a_unit_whose_presets_are_gone_offers_the_backup() {
    let m = Memory::new();
    drop(reset(&m));
    m.lose_the_store();
    let mut a = m.on();
    assert_eq!(a.nav.page, Page::Restore);
    assert!(a.names.iter().all(String::is_empty), "nothing is written");
    choose(&mut a, "Restore it");
    assert_eq!(says(&mut a), "Backup restored");
    assert_eq!((a.names[7].as_str(), a.nav.page), ("Mine", Page::Home));
}

#[test]
// TRLC-LINKS: REQ-FW-088, REQ-FW-363
fn the_player_may_start_as_a_new_unit_instead() {
    let m = Memory::new();
    drop(reset(&m));
    m.lose_the_store();
    let mut a = m.on();
    choose(&mut a, "Start as a new unit");
    assert_eq!(
        (a.names[0].as_str(), a.nav.page),
        ("First Preset", Page::Home)
    );
    assert!(a.has_backup() && !a.songs.is_empty());
}

#[test]
// TRLC-LINKS: REQ-FW-364
fn an_empty_unit_asks_before_it_writes_over_a_backup() {
    let m = Memory::new();
    let mut a = m.on();
    a.open(Page::Settings);
    choose(&mut a, "Back up");
    assert_eq!(a.nav.page, Page::Settings, "there is none to lose");
    let mut a = reset(&Memory::new());
    a.open(Page::Settings);
    choose(&mut a, "Back up");
    assert_eq!(a.nav.page, Page::Backup);
    choose(&mut a, "Keep everything");
    a.open(Page::Restore);
    choose(&mut a, "Restore it");
    assert_eq!(says(&mut a), "Backup restored");
    assert_eq!(a.names[7], "Mine");
}

#[test]
// TRLC-LINKS: REQ-FW-094, REQ-FW-365
fn a_copy_that_fails_ends_with_a_message() {
    let m = Memory::new();
    let mut a = reset(&m);
    let _ = [0; 2000].map(|_| a.service_storage());
    for restores in [false, true] {
        a.copy_store(restores);
        m.fails(true);
        assert_eq!(says(&mut a), "Save failed");
        assert_eq!(says(&mut a), "Storage error: nothing has changed");
        m.fails(false);
        a.service_storage();
        a.save_preset(4);
        assert_eq!(a.message.as_ref().unwrap().0, "Saved to 005");
        let _ = [0; 20].map(|_| a.service_storage());
    }
}

#[test]
// TRLC-LINKS: REQ-FW-082, REQ-FW-357
fn without_a_store_there_is_no_backup() {
    let mut u = Unit::new();
    u.app.copy_store(false);
    assert_eq!(u.app.message.unwrap().0, "Storage error");
}

#[test]
// TRLC-LINKS: REQ-FW-357
fn the_sound_goes_on_when_it_is_the_one_that_was_put_back() {
    let m = Memory::new();
    let mut a = m.on();
    a.save_preset(0);
    a.copy_store(false);
    assert_eq!(says(&mut a), "Backup written");
    for (name, is_loaded) in [("First Preset", false), ("Edited", true)] {
        a.preset.name = name.into();
        // a preset that is loaded begins on its first page
        a.nav.page_no = 1;
        a.copy_store(true);
        assert_eq!(says(&mut a), "Backup restored");
        assert_eq!(a.preset.name, "First Preset");
        assert_eq!(a.nav.page_no == 0, is_loaded, "{name}");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-363
fn a_store_without_its_mark_is_found_again() {
    let m = Memory::new();
    let mut a = m.on();
    a.store_preset(7, &Preset::empty("Mine"));
    let _ = [0; 100].map(|_| a.service_storage());
    let end = SECTORS as usize * 512;
    for from in [0, 2041 * 512] {
        m.0[0].0.borrow_mut().0.data[from..end.min(from + 512)].fill(0);
    }
    let mut a = m.on();
    let text = "The mark of the store was damaged: presets found";
    assert_eq!(says(&mut a), text);
    assert_eq!(a.names[7], "Mine");
}

#[test]
// TRLC-LINKS: REQ-FW-364
fn a_unit_with_a_preset_of_the_player_is_not_new() {
    let named = |i: u16, name: &str| {
        let mut a = Memory::new().on();
        let was_new = a.is_new();
        assert!(a.store_preset(i, &Preset::empty(name)));
        (was_new, a.is_new())
    };
    assert_eq!(named(0, "Mine"), (true, false), "in the first place");
    assert_eq!(named(PRESETS - 1, "Mine"), (true, false), "in the last");
    assert_eq!(
        named(0, "First Preset"),
        (true, true),
        "the one of a new unit"
    );
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-091
fn there_is_no_place_after_the_last_preset() {
    let mut a = Memory::new().on();
    let p = Preset::empty("Mine");
    let stored = [PRESETS - 1, PRESETS].map(|i| a.store_preset(i, &p));
    assert_eq!(stored, [true, false]);
    let deleted = [PRESETS - 1, PRESETS].map(|i| a.delete_preset(i));
    assert_eq!(deleted, [true, false]);
    assert!(a.store_preset(PRESETS - 1, &p));
    let there = [PRESETS - 1, PRESETS, u16::MAX].map(|i| a.preset_at(i).is_some());
    assert_eq!(there, [true, false, false]);
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-259
fn the_screen_shows_what_the_computer_stores_and_deletes() {
    let mut a = Memory::new().on();
    let mut is_drawn = |change: &dyn Fn(&mut App) -> bool| {
        a.take_out();
        change(&mut a) && a.take_out().redraw
    };
    assert!(is_drawn(&|a| a.store_preset(7, &Preset::empty("Mine"))));
    assert!(is_drawn(&|a| a.delete_preset(7)));
}

#[test]
// TRLC-LINKS: REQ-FW-081, REQ-FW-372, REQ-FW-374
fn a_reset_during_a_backup_is_refused_and_the_backup_is_whole() {
    let m = Memory::new();
    let mut a = m.on();
    a.store_preset(7, &Preset::empty("Mine"));
    a.copy_store(false);
    for _ in 0..4 {
        let _ = [0; 90].map(|_| a.service_storage());
        a.factory_reset();
        assert_eq!(said(&mut a), "Not now: the backup is being written");
    }
    // the computer may go on: the backup is the one of its beginning
    assert!(a.delete_preset(7) && a.store_preset(8, &Preset::empty("New")));
    assert_eq!(says(&mut a), "Backup written");
    assert_eq!((a.names[7].as_str(), a.names[8].as_str()), ("", "New"));
    a.copy_store(true);
    assert_eq!(says(&mut a), "Backup restored");
    assert_eq!((a.names[7].as_str(), a.names[8].as_str()), ("Mine", ""));
}

#[test]
// TRLC-LINKS: REQ-FW-372
fn a_second_command_during_a_copy_is_refused_with_a_reason() {
    let m = Memory::new();
    let mut a = reset(&m);
    let texts = [
        (false, "Not now: the backup is being written"),
        (true, "Not now: the backup is being put back"),
    ];
    for (restores, text) in texts {
        a.copy_store(restores);
        for second in [false, true] {
            a.copy_store(second);
            assert_eq!(said(&mut a), text);
        }
        says(&mut a);
    }
}

#[test]
// TRLC-LINKS: REQ-FW-094
fn every_save_that_does_not_reach_the_memory_says_so() {
    let m = Memory::new();
    let mut a = m.on();
    let _ = [0; 2000].map(|_| a.service_storage());
    m.fails(true);
    a.message = None;
    a.save_preset(1);
    assert_eq!(said(&mut a), "Saved to 002");
    assert_eq!(says(&mut a), "Save failed");
    for _ in 0..3 {
        a.message = None;
        a.save_preset(2);
        assert_eq!(said(&mut a), "Save failed");
        a.save_settings();
        assert_eq!(said(&mut a), "Save failed");
        a.service_storage();
    }
    assert!(a.names[2].is_empty() && !a.delete_preset(1));
    // the first one is still waiting, and the next one is taken again
    m.fails(false);
    let _ = [0; 20].map(|_| a.service_storage());
    a.save_preset(2);
    assert_eq!(said(&mut a), "Saved to 003");
    let _ = [0; 20].map(|_| a.service_storage());
    let a = m.on();
    assert!(!a.names[1].is_empty() && !a.names[2].is_empty());
}

#[test]
// TRLC-LINKS: REQ-FW-094, REQ-FW-097
fn a_reset_that_the_memory_refuses_is_not_called_done() {
    let m = Memory::new();
    let mut a = m.on();
    let p = Preset::empty("Mine");
    for i in (0..PRESETS).cycle().take(300) {
        a.store_preset(i, &p);
        let _ = [0; 8].map(|_| a.service_storage());
    }
    m.fails(true);
    a.message = None;
    for _ in 0..2 {
        a.factory_reset();
        assert_eq!(said(&mut a), "Save failed");
        a.service_storage();
        a.message = None;
    }
}

#[test]
// TRLC-LINKS: REQ-FW-364
fn a_backup_with_more_presets_is_not_replaced_without_a_question() {
    let mut a = Memory::new().on();
    let store = |a: &mut App, n: u16| {
        (0..n).for_each(|i| assert!(a.store_preset(i, &Preset::empty("Mine"))));
    };
    store(&mut a, 5);
    a.copy_store(false);
    assert_eq!(says(&mut a), "Backup written");
    a.open(Page::Settings);
    choose(&mut a, "Back up");
    assert_eq!(a.nav.page, Page::Settings, "as many: nothing is lost");
    assert_eq!(says(&mut a), "Backup written");
    a.delete_preset(4);
    choose(&mut a, "Back up");
    let detail = "Presets on the unit: 4. In the backup that it replaces: 5";
    assert!(a.nav.page == Page::Backup && a.rows()[1].detail == detail);
    choose(&mut a, "Write it anyway");
    assert_eq!(says(&mut a), "Backup written");
    assert_eq!(a.presets(), (4, Some(4)));
}

#[test]
// TRLC-LINKS: REQ-FW-082, REQ-FW-373
fn a_unit_without_its_memory_says_that_it_stores_nothing() {
    let mut a = App::new(Box::new(NoStore), 0);
    assert!(!a.is_stored());
    assert_eq!(
        said(&mut a),
        "The unit cannot use its memory: nothing is stored"
    );
    let refused = "Not saved: the unit cannot use its memory";
    for change in [
        |a: &mut App| a.save_preset(3),
        App::factory_reset,
        App::save_settings,
    ] {
        change(&mut a);
        assert_eq!(said(&mut a), refused);
    }
    assert!(!a.store_preset(1, &Preset::empty("Mine")) && a.names[1].is_empty());
}

#[test]
// TRLC-LINKS: REQ-FW-371
fn the_player_reads_which_preset_is_concerned() {
    use super::super::store::unreadable as text;
    let known = [Some(8), Some(0), Some(129), Some(160)];
    assert_eq!(
        text(&known),
        "Cannot be read, so missing or old: preset 008, the settings, song 1, song 32"
    );
    let one = "Cannot be read, so missing or old: preset 128, maybe more";
    assert_eq!(text(&[None, Some(128)]), one);
    let none = "Part of the memory cannot be read: a preset may be missing or old";
    assert_eq!(text(&[None]), none);
}

#[test]
// TRLC-LINKS: REQ-FW-363, REQ-FW-371
fn a_unit_whose_presets_cannot_all_be_read_says_so_and_writes_none() {
    let m = Memory::new();
    let mut a = m.on();
    let _ = [0; 2000].map(|_| a.service_storage());
    // the first preset is in the second block, a song behind it
    for (deaf, name) in [(9, "First Preset"), (17, "")] {
        m.0[0].0.borrow_mut().2 = deaf;
        let before = m.0[0].0.borrow().0.writes;
        let mut a = m.on();
        let text = "Part of the memory cannot be read: a preset may be missing or old";
        assert_eq!(says(&mut a), text);
        let _ = [0; 100].map(|_| a.service_storage());
        assert_eq!(a.names[0], name);
        assert_eq!(m.0[0].0.borrow().0.writes, before, "nothing is written");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-492
fn a_preset_that_cannot_be_read_is_not_written_over_at_once() {
    let m = Memory::new();
    let mut a = reset(&m);
    a.store_preset(3, &Preset::empty("Next year"));
    let mut b = a.persist.load(4).unwrap();
    // the version of the format; the sum is not looked at then
    b[4] = 200;
    a.persist.save(4, &b);
    let _ = [0; 100].map(|_| a.service_storage());
    let mut a = m.on();
    assert_eq!(a.names[3], "(cannot be read)");
    a.load_preset(3);
    a.save_preset(3);
    let asks = "What is stored there cannot be read: SAVE again replaces it";
    assert_eq!(
        (said(&mut a).as_str(), a.persist.load(4)),
        (asks, Some(b.clone()))
    );
    // another place is no answer
    a.save_preset(5);
    assert_eq!(said(&mut a), "Saved to 006");
    a.save_preset(3);
    assert_eq!((said(&mut a).as_str(), a.persist.load(4)), (asks, Some(b)));
    a.save_preset(3);
    assert_eq!(said(&mut a), "Saved to 004");
}

#[test]
// TRLC-LINKS: REQ-FW-093, REQ-FW-492
fn settings_that_cannot_be_read_start_anew_and_it_is_said() {
    let m = Memory::new();
    let mut a = reset(&m);
    a.persist.save(0, b"next year's");
    let _ = [0; 100].map(|_| a.service_storage());
    let mut a = m.on();
    assert_eq!(said(&mut a), "The settings cannot be read: they start anew");
    assert_eq!(a.settings.brightness, Settings::default().brightness);
}

/// Every mark in the memory says another version.
// TRLC-LINKS: REQ-FW-491
fn next_version(m: &Memory) {
    for c in &m.0 {
        let data = &mut c.0.borrow_mut().0.data;
        for first in data.chunks_mut(512).filter(|s| s.starts_with(b"OHSTORE")) {
            first[8] = 200;
            let sum = ohfw_proto::crc::crc32(&first[..508]);
            first[508..].copy_from_slice(&sum.to_le_bytes());
        }
    }
}

#[test]
// TRLC-LINKS: REQ-FW-097, REQ-FW-491
fn the_presets_of_another_version_are_kept_until_a_reset() {
    let m = Memory::new();
    reset(&m);
    let _ = m.on();
    next_version(&m);
    let mut a = m.on();
    let text =
        "The presets of another version of this program are kept: this one starts without them";
    assert_eq!(says(&mut a), text);
    a.copy_store(false);
    let no_room = "No room for a backup: the presets of another version are kept until a reset";
    assert_eq!(says(&mut a), no_room);
    a.factory_reset();
    let _ = [0; 1_000].map(|_| a.service_storage());
    a.copy_store(false);
    assert_eq!(says(&mut a), "Backup written");
}

#[test]
// TRLC-LINKS: REQ-FW-359
fn a_damaged_backup_gives_back_what_it_has() {
    let m = Memory::new();
    let mut a = reset(&m);
    let is_mine = |s: &[u8]| s.windows(4).any(|w| w == b"Mine");
    for c in &m.0[1..] {
        let data = &mut c.0.borrow_mut().0.data;
        let mine = data.chunks_mut(512).filter(|s| is_mine(s));
        mine.for_each(|s| s[30] ^= 1);
    }
    a.copy_store(true);
    assert_eq!(
        says(&mut a),
        "Backup restored, but for what is damaged in it (1): that stays as it was"
    );
    assert_eq!((a.names[7].as_str(), a.settings.brightness), ("", 33));
}
