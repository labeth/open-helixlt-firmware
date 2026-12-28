// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
use super::*;
use crate::library::MAX_ITEMS;
use soundpack::limits;

#[test]
// TRLC-LINKS: REQ-FW-012
fn an_editor_that_connects_hears_of_later_changes_only() {
    let mut d = Desk::new(Unit::new());
    let _ = d.ask(ty::METER_SUBSCRIBE, |w| {
        w.u16(50);
    });
    d.u.app.rescan();
    d.u.wait(2000);
    d.ed.connected(&d.u.app);
    assert_eq!(d.events().len(), 0);
    d.u.app.rescan();
    d.u.wait(2000);
    assert_eq!(d.next().unwrap().0, ty::LIBRARY_CHANGED);
}
use crate::files::Kind;

/// What the client reads of an item: number of its kind, flags, title, module and its class.
type Seen = (u8, u16, String, String, u8);

// TRLC-LINKS: REQ-FW-012
fn read_item(r: &mut Rd) -> Seen {
    r.take(16).unwrap();
    let kind = r.u8().unwrap();
    r.u32().unwrap();
    let flags = r.u16().unwrap();
    let mut text = || String::from(r.str().unwrap());
    let (title, module, _version) = (text(), text(), text());
    let class = r.u8().unwrap();
    r.take(3 + 2 + 2 + 16 + 2).unwrap();
    (kind, flags, title, module, class)
}

/// The whole library in pages of a frame, and how many pages there were.
// TRLC-LINKS: REQ-FW-012, REQ-FW-250
fn listed(d: &mut Desk) -> (Vec<Seen>, usize) {
    let (mut all, mut pages) = (Vec::new(), 0);
    loop {
        let from = all.len() as u16;
        let a = d.ask(ty::LIBRARY_LIST, |w| {
            w.u16(from);
        });
        let a = a.unwrap();
        let mut r = Rd::new(&a);
        let (total, n) = (r.u16().unwrap(), r.u16().unwrap());
        all.extend((0..n).map(|_| read_item(&mut r)));
        assert_eq!(r.u8(), None, "nothing after the last item");
        pages += 1;
        if all.len() >= total as usize {
            return (all, pages);
        }
    }
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-250
fn the_library_is_listed_in_pages() {
    let mut files = fixture::library();
    for i in 0..60 {
        files.add(Kind::Ir, &fixture::ir(&alloc::format!("Room {i}"), 64 + i));
    }
    let mut d = Desk::new(Unit::with(files));
    let (all, pages) = listed(&mut d);
    assert_eq!(all.len(), samples::ALL.len() + 62);
    assert!(pages > 1);
    let drive = all.iter().find(|i| i.2 == samples::DRIVE.name).unwrap();
    assert_eq!(
        (drive.0, drive.1, drive.4),
        (8, 1, samples::DRIVE.class as u8)
    );
    assert_eq!(all.iter().filter(|i| i.0 == 2).count(), 62);
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-253, REQ-FW-271, REQ-FW-275, REQ-FW-307
fn the_list_says_what_is_special_about_a_sound() {
    let mut files = fixture::MemFiles::default();
    let m = || fixture::module(&samples::PIANO);
    files.add(Kind::Module, &fixture::whole_unit(m(), "Grand"));
    let mut own = fixture::signed(m(), 3);
    own.experimental = true;
    files.add(Kind::Module, &fixture::file(&fixture::signed(own, 3)));
    let mut drive = fixture::module(&samples::DRIVE);
    drive.unfinished = true;
    files.add(Kind::Module, &fixture::file(&drive));
    let mut d = Desk::new(Unit::with(files));
    let flags = |d: &mut Desk| -> Vec<u16> { listed(d).0.iter().map(|i| i.1).collect() };
    assert_eq!(flags(&mut d), [0b1111, 0b1000_0001, 0b1_0000_0001]);
    let id = d.id_of(samples::PIANO.name);
    assert_eq!(allow(&mut d, (&id, 0)), Ok((0, 0)));
    assert_eq!(flags(&mut d), [0b0111, 0b1000_0001, 0b1_0000_0001]);
}

/// Allow an item: whether it still waits, and why.
// TRLC-LINKS: REQ-FW-012, REQ-FW-414
fn allow(d: &mut Desk, (id, again): (&[u8], u8)) -> Result<(u8, u8), u16> {
    let a = d.ask(ty::ITEM_ALLOW, |w| {
        w.raw(id).u8(again);
    });
    a.map(|a| (a[0], a[1])).map_err(|e| e.0)
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-413, REQ-FW-414, REQ-FW-417
fn a_sound_held_back_is_allowed_only_by_a_client_that_knows_it() {
    let mut files = fixture::MemFiles::default();
    let made = |version: &str| {
        let mut m = fixture::module(&samples::DRIVE);
        m.meta.set("version", version);
        fixture::file(&fixture::signed(m, 3))
    };
    files.add(Kind::Module, &made("1.0.0"));
    files.add(Kind::Module, &made("1.0.1"));
    let mut d = Desk::new(Unit::with(files));
    let ids: Vec<_> = d.u.app.library.items().iter().map(|i| i.id).collect();
    let held = d.u.app.library.items()[0].as_held();
    d.u.app.settings.hold(held);
    let flags = |d: &mut Desk| -> Vec<u16> { listed(d).0.iter().map(|i| i.1).collect() };
    // the first sound, the mended version that has its name, and what each may be after an answer
    let (held, name, plays) = (0b1_0101, 0b10_0000_1101, 0b0101);
    assert_eq!(flags(&mut d), [held, name]);
    let steps = [
        (1, 0, (1, 0b10), [held, name]),
        (0, 0, (1, 0b01), [held, name]),
        (1, 1, (0, 0b10), [held, plays]),
        (1, 0, (0, 0b10), [held, plays]),
        (0, 1, (0, 0b01), [plays, plays]),
    ];
    for (n, again, answer, then) in steps {
        let got = allow(&mut d, (&ids[n], again));
        assert_eq!(
            (got, &flags(&mut d)[..]),
            (Ok(answer), &then[..]),
            "{n} {again}"
        );
    }
    assert!(d.u.app.settings.keys.is_empty());
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-414
fn an_allowance_that_cannot_be_given_is_an_error() {
    let mut files = fixture::MemFiles::default();
    let m = fixture::signed(fixture::module(&samples::DRIVE), 3);
    files.add(Kind::Module, &fixture::file(&m));
    let mut d = Desk::new(Unit::with(files));
    let id = d.u.app.library.items()[0].id;
    assert_eq!(allow(&mut d, (&[9; 16], 0)), Err(err::NO_SUCH_ITEM));
    let short = d.ask(ty::ITEM_ALLOW, |w| {
        w.raw(&id);
    });
    assert_eq!(short.unwrap_err().0, err::BAD_PAYLOAD);
    // the list is full, and what is in the library is not known yet
    d.u.app.settings.allowed = (0..=255).map(|n| [n; 16]).collect();
    d.u.app.library.rescan();
    while d.u.app.library.items().is_empty() {
        d.u.app.service(&mut d.u.files);
    }
    assert_eq!(allow(&mut d, (&id, 0)), Err(err::STORAGE_FULL));
    d.u.wait(500);
    assert_eq!(
        allow(&mut d, (&id, 0)),
        Ok((0, 0)),
        "files that are gone make room"
    );
    assert_eq!(d.u.app.settings.allowed, [id]);
    d.ask(ty::ITEM_DELETE, |w| {
        w.raw(&id).u8(1);
    })
    .unwrap();
    assert!(d.u.app.settings.allowed.is_empty(), "gone with its file");
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-280
fn refused_files_are_listed_with_the_reason() {
    let mut files = fixture::library();
    files.add(Kind::Module, b"broken");
    let mut d = Desk::new(Unit::with(files));
    let a = d.ask(ty::LIBRARY_REFUSED, |_| {}).unwrap();
    let mut r = Rd::new(&a);
    assert_eq!((r.u16(), r.str()), (Some(1), Some("ITEM0014.OHX")));
    assert_eq!(r.str(), Some("Damaged file: too short"));
}

// TRLC-LINKS: REQ-FW-254
fn delete(d: &mut Desk, id: &[u8; 16], force: u8) -> Vec<u8> {
    let a = d.ask(ty::ITEM_DELETE, |w| {
        w.raw(id).u8(force);
    });
    a.unwrap()
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-254, REQ-FW-131
fn an_item_in_use_is_deleted_only_on_a_second_request() {
    let mut d = Desk::new(Unit::new());
    d.u.add(GUITAR, &samples::DRIVE);
    d.u.app.save_preset(4);
    let id = d.id_of(samples::DRIVE.name);
    let used = b"\x01\0\x04\0\x0C\0First Preset";
    assert_eq!(delete(&mut d, &id, 0), [&[0], &used[..]].concat());
    assert!(d.u.app.library.get(&id).is_some());
    assert_eq!(delete(&mut d, &id, 1), [&[1], &used[..]].concat());
    assert!(d.u.app.library.get(&id).is_none());
    let gone = d.ask(ty::ITEM_DELETE, |w| {
        w.raw(&id).u8(1);
    });
    assert_eq!(gone.unwrap_err().0, err::NO_SUCH_ITEM);
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-254
fn an_item_that_only_the_edited_preset_uses_is_in_use() {
    let mut d = Desk::new(Unit::new());
    d.u.add(GUITAR, &samples::DRIVE);
    let id = d.id_of(samples::DRIVE.name);
    let edited = b"\0\x01\0\xFF\xFF\x0C\0First Preset";
    assert_eq!(delete(&mut d, &id, 0), edited);
    assert!(d.u.app.library.get(&id).is_some());
    d.u.app.save_preset(0);
    let stored = b"\0\x01\0\0\0\x0C\0First Preset";
    assert_eq!(delete(&mut d, &id, 0), stored, "named once");
    d.u.app.preset.remove((GUITAR, 0));
    assert_eq!(delete(&mut d, &id, 0), stored, "it is stored with it");
}

#[test]
// TRLC-LINKS: REQ-FW-012
fn a_file_is_read_back_whole() {
    let mut d = Desk::new(Unit::new());
    let id = d.id_of("Warm 1x15");
    let mut got: Vec<u8> = Vec::new();
    loop {
        let at = got.len() as u32;
        let a = d.ask(ty::ITEM_READ, |w| {
            w.raw(&id).u32(at).u32(u32::MAX);
        });
        let a = a.unwrap();
        let mut r = Rd::new(&a);
        let size = r.u32().unwrap();
        got.extend_from_slice(r.bytes().unwrap());
        if got.len() as u32 >= size {
            break;
        }
    }
    assert_eq!(got, fixture::ir("Warm 1x15", 2048));
}

/// The answer's bytes for one item alone in the library.
// TRLC-LINKS: REQ-FW-012
fn record(d: &mut Desk) -> Vec<u8> {
    let a = d.ask(ty::LIBRARY_LIST, |w| {
        w.u16(0);
    });
    let a = a.unwrap();
    assert_eq!(a[..4], [1, 0, 1, 0]);
    a[4..].to_vec()
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-250, REQ-FW-275
fn the_list_has_every_number_of_a_module() {
    let mut files = fixture::MemFiles::default();
    files.add(
        Kind::Module,
        &fixture::file(&fixture::module(&samples::PIANO)),
    );
    let mut d = Desk::new(Unit::with(files));
    d.u.add(KEYS, &samples::PIANO);
    d.u.app.save_preset(4);
    d.u.app.save_preset(9);
    let i = &d.u.app.library.items()[0];
    let m = i.module().unwrap();
    let mut w = Wr::default();
    w.raw(&i.id).u8(8).u32(i.file.size).u16(1).str(&i.title);
    w.str(&m.name).str("1.0.0");
    w.raw(&[m.class, m.n_in, m.n_out, m.n_params]);
    w.u16(m.events as u16).u16(m.emits as u16).u32(m.cycles);
    w.u32(m.images[0].code).u32(m.state_int).u32(m.state_ext);
    w.u16(2);
    assert!(m.cycles > 0 && m.images[0].code > 0);
    assert_eq!(record(&mut d), w.0);
}

#[test]
// TRLC-LINKS: REQ-FW-288, REQ-FW-012
fn the_list_has_the_cost_of_a_response() {
    let mut files = fixture::MemFiles::default();
    files.add(Kind::Ir, &fixture::ir("Room", 700));
    let mut d = Desk::new(Unit::with(files));
    let i = &d.u.app.library.items()[0];
    let mut w = Wr::default();
    w.raw(&i.id).u8(2).u32(i.file.size).u16(1).str("Room");
    w.str("").str("").raw(&[0; 8]);
    w.u32(limits::IR_CYCLES).raw(&[0; 12]).u16(0);
    assert_eq!(record(&mut d), w.0);
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-266
fn a_sound_that_is_held_back_is_marked() {
    let mut files = fixture::MemFiles::default();
    files.add(
        Kind::Module,
        &fixture::file(&fixture::module(&samples::DRIVE)),
    );
    let mut d = Desk::new(Unit::with(files));
    let id = d.id_of(samples::DRIVE.name);
    let held = d.u.app.library.get(&id).unwrap().as_held();
    d.u.app.settings.hold(held);
    assert_eq!(listed(&mut d).0[0].1, 1 | 1 << 4);
}

#[test]
// TRLC-LINKS: REQ-FW-012
fn a_piece_of_a_file_starts_where_it_was_asked() {
    let mut d = Desk::new(Unit::new());
    let id = d.id_of("Warm 1x15");
    let whole = fixture::ir("Warm 1x15", 2048);
    let mut piece = |at: u32, n: u32| {
        let a = d.ask(ty::ITEM_READ, |w| {
            w.raw(&id).u32(at).u32(n);
        });
        let a = a.unwrap();
        let mut r = Rd::new(&a);
        assert_eq!(r.u32(), Some(whole.len() as u32));
        r.bytes().unwrap().to_vec()
    };
    let end = whole.len() as u32;
    assert_eq!(piece(100, 7), whole[100..107]);
    assert_eq!(piece(end - 3, 9), whole[whole.len() - 3..]);
    assert!(piece(end, 9).is_empty() && piece(u32::MAX, 9).is_empty());
}

/// Free bytes, largest file, cluster, free items, free presets; or the error.
// TRLC-LINKS: REQ-FW-352
fn space(d: &mut Desk) -> Result<([u32; 3], [u16; 2]), u16> {
    let a = d.ask(ty::SPACE, |_| {}).map_err(|e| e.0)?;
    let mut r = Rd::new(&a);
    let bytes = [(); 3].map(|()| r.u32().unwrap());
    Ok((bytes, [(); 2].map(|()| r.u16().unwrap())))
}

#[test]
// TRLC-LINKS: REQ-FW-352
fn the_unit_says_what_fits() {
    let mut d = Desk::new(Unit::new());
    let items = (MAX_ITEMS - d.u.app.library.items().len()) as u16;
    let presets = d.u.app.names.iter().filter(|n| n.is_empty()).count() as u16;
    for free in [64 << 20, (1 << 20) + 2048, 1 << 20, 2048, 0] {
        d.u.files.free = free;
        let want = ([free, free.min(1 << 20), 2048], [items, presets]);
        assert_eq!(space(&mut d), Ok(want));
    }
    // a stored preset takes a place and no space
    let json = crate::pjson::to_json(&d.u.app.preset);
    d.ask(ty::PRESET_PUT, |w| {
        w.u16(77).str(&json);
    })
    .unwrap();
    assert_eq!(space(&mut d).unwrap().1, [items, presets - 1]);
}

#[test]
// TRLC-LINKS: REQ-FW-352
fn a_full_library_takes_no_file() {
    let mut d = Desk::new(Unit::new());
    let mut i = d.u.app.library.items()[0].clone();
    for n in 0..MAX_ITEMS {
        i.id[..2].copy_from_slice(&(n as u16).to_le_bytes());
        d.u.app.library.add(i.clone());
    }
    let ([free, largest, _], [items, _]) = space(&mut d).unwrap();
    assert_eq!((free, largest, items), (64 << 20, 0, 0));
}

#[test]
// TRLC-LINKS: REQ-FW-352, REQ-FW-084
fn space_is_not_known_while_the_drive_is_away_or_read() {
    let mut d = Desk::new(Unit::new());
    d.u.files.away = true;
    assert_eq!(space(&mut d), Err(err::BUSY));
    d.u.files.away = false;
    d.u.app.rescan();
    assert_eq!(space(&mut d), Err(err::BUSY));
    d.events();
    assert!(space(&mut d).is_ok());
}
