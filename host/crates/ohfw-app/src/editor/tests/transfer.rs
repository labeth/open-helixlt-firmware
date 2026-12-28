// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
use super::*;
use crate::engine::wire::op;
use crate::files::{File, Kind};
use crate::library::{Use, MAX_ITEMS};
use soundpack::sha256::sha256;

// TRLC-LINKS: REQ-FW-087
fn drive() -> Vec<u8> {
    fixture::file(&fixture::module(&samples::DRIVE))
}

// TRLC-LINKS: REQ-FW-087
fn begin(d: &mut Desk, data: &[u8]) -> Result<u32, (u16, String)> {
    let a = d.ask(ty::UPLOAD_BEGIN, |w| {
        w.u8(8).u32(data.len() as u32).raw(&sha256(data));
        w.str("C:\\My sounds\\green drive.ohx");
    })?;
    Ok(Rd::new(&a).u32().unwrap())
}

/// Send `b` as the data at `at`; the next offset.
// TRLC-LINKS: REQ-FW-087
fn data(d: &mut Desk, (id, at): (u32, u32), b: &[u8]) -> Result<u32, u16> {
    let a = d.ask(ty::UPLOAD_DATA, |w| {
        w.u32(id).u32(at).bytes(b);
    });
    let a = a.map_err(|e| e.0)?;
    Ok(Rd::new(&a).u32().unwrap())
}

// TRLC-LINKS: REQ-FW-087
fn end(d: &mut Desk, id: u32) -> Result<Vec<u8>, (u16, String)> {
    d.ask(ty::UPLOAD_END, |w| {
        w.u32(id);
    })
}

/// The whole of a file in uneven pieces.
// TRLC-LINKS: REQ-FW-087
fn upload(d: &mut Desk, b: &[u8]) -> Result<Vec<u8>, (u16, String)> {
    let id = send_pieces(d, b)?;
    end(d, id)
}

/// All of a file but its end; its transfer.
// TRLC-LINKS: REQ-FW-087
fn send_pieces(d: &mut Desk, b: &[u8]) -> Result<u32, (u16, String)> {
    let id = begin(d, b)?;
    let mut at = 0;
    for piece in b.chunks(1111) {
        at = data(d, (id, at), piece).unwrap();
    }
    Ok(id)
}

#[test]
// TRLC-LINKS: REQ-FW-087
fn a_file_of_up_to_a_megabyte_is_taken() {
    let mut d = empty();
    let most = crate::files::MAX_FILE as usize;
    let mut ask = |n: usize| {
        begin(&mut d, &alloc::vec![0; n])
            .map(|_| ())
            .map_err(|e| e.0)
    };
    let refused = Err(err::BAD_PAYLOAD);
    assert_eq!(
        [0, 1, most, most + 1].map(&mut ask),
        [refused, Ok(()), Ok(()), refused]
    );
}

/// A unit without any item.
// TRLC-LINKS: REQ-FW-250
fn empty() -> Desk {
    Desk::new(Unit::with(fixture::MemFiles::default()))
}

#[test]
// TRLC-LINKS: REQ-FW-087, REQ-FW-131, REQ-FW-250
fn an_uploaded_sound_joins_the_library() {
    let mut d = empty();
    let id = upload(&mut d, &drive()).unwrap();
    let i = &d.u.app.library.items()[0];
    assert_eq!((&id[2..], i.title.as_str()), (&i.id[..], "Green Drive"));
    assert_eq!(i.file.name, "GREENDRI.OHX");
    assert_eq!(d.events(), [ty::LIBRARY_CHANGED]);
    d.u.allow_unsigned();
    d.u.add(GUITAR, &samples::DRIVE);
    assert_eq!(d.u.sounds()[0], [samples::DRIVE.name]);
}

#[test]
// TRLC-LINKS: REQ-FW-087, REQ-FW-250
fn the_same_content_is_stored_once_and_names_do_not_clash() {
    let mut d = empty();
    let first = upload(&mut d, &drive()).unwrap();
    assert_eq!(upload(&mut d, &drive()).unwrap(), first);
    assert_eq!(d.u.files.files.len(), 1);
    let other = fixture::file(&fixture::module(&samples::GATE));
    upload(&mut d, &other).unwrap();
    assert_eq!(d.u.files.files[1].0.name, "GREEND~1.OHX");
}

#[test]
// TRLC-LINKS: REQ-FW-087
fn an_upload_goes_on_where_it_was() {
    let mut d = empty();
    let b = drive();
    let id = begin(&mut d, &b).unwrap();
    assert_eq!(data(&mut d, (id, 0), &b[..700]), Ok(700));
    assert_eq!(begin(&mut d, &b).unwrap(), id);
    let known = [&[], &b[..700]].map(|b| data(&mut d, (id, 0), b));
    assert_eq!(known, [Ok(700); 2], "what is there already");
    assert_eq!(data(&mut d, (id, 600), &b[600..]), Ok(b.len() as u32));
    assert!(end(&mut d, id).is_ok());
}

#[test]
// TRLC-LINKS: REQ-FW-087
fn data_in_the_wrong_order_is_refused() {
    let mut d = empty();
    let b = drive();
    let id = begin(&mut d, &b).unwrap();
    assert_eq!(data(&mut d, (id, 512), &b[512..]), Err(err::TRANSFER));
    let long = [&b[..], &[0]].concat();
    assert_eq!(data(&mut d, (id, 0), &long), Err(err::TRANSFER));
    assert_eq!(data(&mut d, (id + 1, 0), &b), Err(err::TRANSFER));
    assert_eq!(end(&mut d, id).unwrap_err().0, err::TRANSFER);
}

#[test]
// TRLC-LINKS: REQ-FW-251
fn an_upload_that_is_not_finished_leaves_no_trace() {
    let mut d = empty();
    let b = drive();
    let id = begin(&mut d, &b).unwrap();
    data(&mut d, (id, 0), &b).unwrap();
    d.ask(ty::UPLOAD_ABORT, |w| {
        w.u32(id);
    })
    .unwrap();
    assert_eq!(end(&mut d, id).unwrap_err().0, err::TRANSFER);
    let id = begin(&mut d, &b).unwrap();
    d.ed.drive_taken();
    assert_eq!(data(&mut d, (id, 0), &b), Err(err::TRANSFER));
    assert!(d.u.files.files.is_empty());
    assert!(d.u.app.library.items().is_empty());
}

#[test]
// TRLC-LINKS: REQ-FW-087
fn an_upload_that_cannot_be_kept_is_refused_at_once() {
    let mut d = empty();
    let why = |d: &mut Desk, kind: u8, size: u32| {
        let a = d.ask(ty::UPLOAD_BEGIN, |w| {
            w.u8(kind).u32(size).raw(&[0; 32]).str("x");
        });
        a.unwrap_err().0
    };
    assert_eq!(why(&mut d, 3, 100), err::NOT_SUPPORTED);
    assert_eq!(why(&mut d, 8, 0), err::BAD_PAYLOAD);
    assert_eq!(why(&mut d, 8, 2 << 20), err::BAD_PAYLOAD);
}

#[test]
// TRLC-LINKS: REQ-FW-087, REQ-FW-250
fn an_upload_waits_until_the_unit_has_room_and_time() {
    let mut d = empty();
    d.u.files.away = true;
    assert_eq!(begin(&mut d, &drive()).unwrap_err().0, err::BUSY);
    d.u.files.away = false;
    d.u.files.free = 0;
    assert_eq!(begin(&mut d, &drive()).unwrap_err().0, err::STORAGE_FULL);
    d.u.files.free = 1 << 20;
    for i in 0..MAX_ITEMS {
        let ir = fixture::ir(&alloc::format!("Room {i}"), 64);
        d.u.files.add(Kind::Ir, &ir);
    }
    d.u.app.rescan();
    let text = "The library is being read";
    assert_eq!(begin(&mut d, &drive()), Err((err::BUSY, text.into())));
    while d.u.app.library.is_scanning() {
        d.u.app.service(&mut d.u.files);
    }
    let text = "The library is full: remove something";
    assert_eq!(
        begin(&mut d, &drive()),
        Err((err::STORAGE_FULL, text.into()))
    );
}

/// Send all of `b`, a piece again when it failed; how often that was.
// TRLC-LINKS: REQ-FW-087
fn send_all(d: &mut Desk, id: u32, b: &[u8]) -> usize {
    let (mut at, mut failed) = (0, 0);
    while at < b.len() {
        let end = b.len().min(at + 700);
        let r = data(d, (id, at as u32), &b[at..end]);
        failed += (r == Err(err::TRANSFER)) as usize;
        at = r.map_or(at, |next| next as usize);
    }
    failed
}

#[test]
// TRLC-LINKS: REQ-FW-087
fn a_piece_that_could_not_be_written_is_sent_again() {
    let b = drive();
    for works in 0..3 {
        let mut d = empty();
        let id = begin(&mut d, &b).unwrap();
        d.u.files.fail_after = Some(works);
        assert_eq!(send_all(&mut d, id, &b), 1, "after {works} writes");
        assert!(end(&mut d, id).is_ok());
        assert!(d.u.files.files[0].1 == b);
    }
}

/// A file of several pieces of 16 KB.
// TRLC-LINKS: REQ-FW-087, REQ-FW-350
fn room() -> Vec<u8> {
    fixture::ir("Wide Hall", 9000)
}

/// Upload it in the largest pieces; how many of them had to be sent again.
// TRLC-LINKS: REQ-FW-087, REQ-FW-350
fn send_room(d: &mut Desk, b: &[u8]) -> usize {
    let a = d.ask(ty::UPLOAD_BEGIN, |w| {
        w.u8(Kind::Ir.code())
            .u32(b.len() as u32)
            .raw(&sha256(b))
            .str("hall.ohi");
    });
    let id = Rd::new(&a.unwrap()).u32().unwrap();
    let (mut at, mut failed) = (0, 0);
    while at < b.len() {
        let end = b.len().min(at + 16 * 1024);
        let r = data(d, (id, at as u32), &b[at..end]);
        failed += r.is_err() as usize;
        at = r.map_or(at, |next| next as usize);
    }
    end(d, id).unwrap();
    failed
}

#[test]
// TRLC-LINKS: REQ-FW-350
fn a_pass_writes_two_sectors_of_a_large_piece() {
    let (mut d, b) = (empty(), room());
    assert!(b.len() > 32 * 1024);
    assert_eq!(send_room(&mut d, &b), 0);
    assert_eq!(d.u.files.largest, 1024);
}

#[test]
// TRLC-LINKS: REQ-FW-087
fn a_piece_that_was_written_in_part_is_sent_again() {
    let b = room();
    for works in [0, 1, 15, 16, 20, 34] {
        let mut d = empty();
        d.u.files.fail_after = Some(works);
        assert_eq!(send_room(&mut d, &b), 1, "after {works} writes");
        assert!(d.u.files.files[0].1 == b, "after {works} writes");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-251
fn data_is_answered_when_the_computer_takes_the_drive() {
    let (mut d, b) = (empty(), drive());
    let id = begin(&mut d, &b).unwrap();
    let mut w = Wr::default();
    w.u32(id).u32(0).bytes(&b);
    assert_eq!(d.send(ty::UPLOAD_DATA, &w.0), None);
    d.ed.drive_taken();
    let (_, flags, p) = d.next().unwrap();
    assert_ne!(flags & ohep::FLAG_ERROR, 0);
    assert_eq!(Rd::new(&p).u16(), Some(err::TRANSFER));
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-251
fn the_end_is_answered_when_the_computer_takes_the_drive() {
    let mut d = empty();
    let b = drive();
    let id = begin(&mut d, &b).unwrap();
    data(&mut d, (id, 0), &b).unwrap();
    assert_eq!(d.send(ty::UPLOAD_END, &id.to_le_bytes()), None);
    d.ed.drive_taken();
    let (t, flags, p) = d.next().unwrap();
    assert_eq!(
        (t, flags & ohep::FLAG_ERROR),
        (ty::UPLOAD_END, ohep::FLAG_ERROR)
    );
    assert_eq!(Rd::new(&p).u16(), Some(err::TRANSFER));
    assert!(begin(&mut d, &b).is_ok());
}

/// Files the library must not take, each damaged in another way.
// TRLC-LINKS: REQ-FW-281
fn bad_files() -> Vec<(u16, Vec<u8>)> {
    let good = drive();
    let change = |tag: &[u8; 4], f: fn(&mut Vec<u8>)| fixture::changed(&good, tag, f);
    let mut flipped = good.clone();
    let last = flipped.len() - 1;
    flipped[last] ^= 1;
    let damaged = [
        good[..good.len() - 4].to_vec(),
        flipped,
        b"not a module at all, but long enough to be one".to_vec(),
        change(b"MXHD", |h| h.truncate(60)),
        change(b"MXHD", |h| h[48] = 3 << 1),
        change(b"MXHD", |h| h[32..36].fill(0)),
        change(b"LICN", |l| l.clear()),
        change(b"UIJS", |u| u.truncate(9)),
        change(b"PARM", |p| p.truncate(20)),
        fixture::ir("In the wrong folder", 64),
    ];
    let unlicensed = change(b"LICN", |l| {
        let nothing = soundpack::licence::Provenance::default();
        *l = nothing.encode();
    });
    let damaged = damaged.into_iter().map(|b| (err::VERIFICATION, b));
    damaged.chain([(err::LICENCE, unlicensed)]).collect()
}

#[test]
// TRLC-LINKS: REQ-FW-281, REQ-FW-086, REQ-FW-280
fn a_bad_file_is_refused_for_the_same_reason_both_ways() {
    for (n, (want, bad)) in bad_files().iter().enumerate() {
        let mut d = empty();
        let (code, text) = upload(&mut d, bad).unwrap_err();
        assert_eq!(code, *want, "file {n}");
        assert!(d.u.files.files.is_empty(), "file {n} is not kept");
        let mut files = fixture::MemFiles::default();
        files.add(Kind::Module, bad);
        let u = Unit::with(files);
        let [(_, why)] = u.app.library.refused() else {
            panic!("file {n} is used");
        };
        assert_eq!(why.text(), text, "file {n}");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-087
fn a_file_that_is_not_what_was_announced_is_refused() {
    let mut d = empty();
    let (b, other) = (drive(), fixture::file(&fixture::module(&samples::DRIVE)));
    let other = fixture::changed(&other, b"META", |m| m.extend(b"\0"));
    let a = d.ask(ty::UPLOAD_BEGIN, |w| {
        w.u8(8).u32(b.len() as u32).raw(&sha256(&other)).str("x");
    });
    let id = Rd::new(&a.unwrap()).u32().unwrap();
    data(&mut d, (id, 0), &b).unwrap();
    let (code, text) = end(&mut d, id).unwrap_err();
    assert_eq!(code, err::VERIFICATION);
    assert_eq!(text, "The file was damaged on the way");
}

/// Graphs that DSP 2 gets now.
// TRLC-LINKS: REQ-FW-250
fn graphs(d: &mut Desk) -> usize {
    let msgs = d.u.wait(500);
    msgs[1].iter().filter(|m| m.op == op::GRAPH_END).count()
}

/// The player has said yes to the first sound of the library.
// TRLC-LINKS: REQ-FW-012, REQ-FW-414
fn yes(d: &mut Desk) {
    let id = d.u.app.library.items()[0].id;
    let answer = d.ask(ty::ITEM_ALLOW, |w| {
        w.raw(&id).u8(0);
    });
    assert_eq!(answer, Ok(alloc::vec![0, 0]));
}

#[test]
// TRLC-LINKS: REQ-FW-087, REQ-FW-250, REQ-FW-414
fn only_a_preset_that_waits_for_the_new_sound_is_loaded_again() {
    let mut d = empty();
    d.u.start_dsps();
    graphs(&mut d);
    upload(&mut d, &drive()).unwrap();
    yes(&mut d);
    assert_eq!(graphs(&mut d), 0, "nothing in the preset is missing");

    let mut d = empty();
    d.u.start_dsps();
    let sha = sha256(&drive());
    let id = core::array::from_fn(|i| sha[i]);
    let text = live::json(&[(samples::DRIVE.module, Some(id))]);
    d.ask(ty::PRESET_LIVE, |w| {
        w.str(&text);
    })
    .unwrap();
    graphs(&mut d);
    upload(&mut d, &drive()).unwrap();
    assert_eq!(graphs(&mut d), 1);
    assert_eq!(d.u.app.use_at((GUITAR, 0)), Use::Unsigned);
    yes(&mut d);
    assert_eq!(graphs(&mut d), 1, "the player has said yes");
    assert_eq!(d.u.app.use_at((GUITAR, 0)), Use::Ready);
}

#[test]
// TRLC-LINKS: REQ-FW-256, REQ-FW-276
fn a_preset_keeps_the_version_that_it_names() {
    let mut d = Desk::new(Unit::new());
    d.u.add(GUITAR, &samples::DRIVE);
    d.u.wait(500);
    let old = d.u.app.preset.parts[0][0].module.id;
    let mut newer = fixture::module(&samples::DRIVE);
    newer.meta.set("version", "1.9.0");
    upload(&mut d, &fixture::file(&newer)).unwrap();
    assert_eq!(d.u.app.preset.parts[0][0].module.id, old);
    assert_eq!(graphs(&mut d), 0, "what plays goes on");
}

#[test]
// TRLC-LINKS: REQ-FW-256, REQ-FW-281
fn a_sound_that_was_damaged_plays_when_it_is_sent_again() {
    let mut d = Desk::new(Unit::new());
    d.u.add(GUITAR, &samples::DRIVE);
    // the drive holds a damaged copy: the library does not take it
    let of_drive = |(f, _): &&mut (File, Vec<u8>)| f.kind == Kind::Module;
    let good = drive();
    let file =
        d.u.files
            .files
            .iter_mut()
            .filter(of_drive)
            .find(|f| f.1 == good);
    *file.unwrap().1.last_mut().unwrap() ^= 1;
    d.u.app.rescan();
    d.u.wait(5000);
    assert!(d.u.app.open_at((GUITAR, 0)).is_none());
    upload(&mut d, &good).unwrap();
    assert_eq!(graphs(&mut d), 1);
    assert!(d.u.app.open_at((GUITAR, 0)).is_some());
}

#[test]
// TRLC-LINKS: REQ-FW-087, REQ-FW-350
fn the_search_for_space_takes_several_passes() {
    let mut d = empty();
    d.u.files.search_steps = 40;
    let id = begin(&mut d, &drive()).unwrap();
    assert_eq!((id, d.u.files.search_steps), (1, 0));
    // the computer takes the drive in the middle
    d.u.files.search_steps = 40;
    let mut w = Wr::default();
    w.u8(8).u32(9).raw(&[0; 32]).str("a.ohx");
    assert_eq!(d.send(ty::UPLOAD_BEGIN, &w.0), None);
    d.ed.drive_taken();
    let (_, flags, _) = d.next().unwrap();
    assert_ne!(flags & ohep::FLAG_ERROR, 0);
}

#[test]
// TRLC-LINKS: REQ-FW-084, REQ-FW-254
fn the_drive_is_given_when_a_deleted_file_is_gone() {
    let mut u = Unit::new();
    let id = u.app.library.items()[0].id;
    u.app.delete_item(&id, &mut u.files).unwrap();
    let asked = [Sys::Drive(true), Sys::ExtAmp(1)];
    u.app.out.sys = asked.to_vec();
    assert_eq!(u.app.take_out().sys, asked[1..]);
    // (nobody answers for the DSPs here)
    for _ in 0..9 {
        u.app.service(&mut u.files);
    }
    assert_eq!(u.app.take_out().sys, asked[..1]);
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-087, REQ-FW-494
fn a_new_connection_gets_no_answer_of_the_one_before() {
    let mut d = empty();
    let b = drive();
    let id = send_pieces(&mut d, &b).unwrap();
    assert!(d.send(ty::UPLOAD_END, &id.to_le_bytes()).is_none());
    assert!(d.ed.is_busy(), "it is being checked");

    d.ed.connected(&d.u.app);
    assert!(!d.ed.is_busy());
    assert_eq!(d.ed.service((&mut d.u.app, &mut d.u.files)), None);
    // the same file can be sent again, and gets into the library
    upload(&mut d, &b).unwrap();
    assert_eq!(d.u.app.library.items().len(), 1);
}

#[test]
// TRLC-LINKS: REQ-FW-087, REQ-FW-494
fn an_upload_goes_on_over_a_new_connection() {
    let mut d = empty();
    let b = room();
    let ask = |d: &mut Desk| {
        let a = d.ask(ty::UPLOAD_BEGIN, |w| {
            let size = b.len() as u32;
            w.u8(Kind::Ir.code()).u32(size).raw(&sha256(&b)).str("x");
        });
        Rd::new(&a.unwrap()).u32().unwrap()
    };
    let id = ask(&mut d);
    assert_eq!(data(&mut d, (id, 0), &b[..16_384]), Ok(16_384));
    d.ed.connected(&d.u.app);
    assert_eq!(ask(&mut d), id);
    assert_eq!(data(&mut d, (id, 0), &b[..9]), Ok(16_384), "it is there");
}
