// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Requests about the library.
use super::{need, Answer, Cx, Work, Wr};
use crate::app::trust::TOO_MANY;
use crate::app::App;
use crate::files::{Files, Quest, CLUSTER, MAX_FILE};
use crate::library::{Use, MAX_ITEMS};
use crate::module::{Item, Module, Refused, Signer, Size};
use crate::upload::{storage_error, Fail, CHUNK};
use alloc::string::String;
use ohfw_proto::ohep::err;

/// Room in a frame for what goes around a list or a piece of a file.
const MARGIN: usize = 64;

// TRLC-LINKS: REQ-FW-012
fn no_item() -> Fail {
    (err::NO_SUCH_ITEM, "This item is not on the unit".into())
}

/// The item a request names.
// TRLC-LINKS: REQ-FW-012
fn named<F>(cx: &mut Cx<F>) -> Result<Item, Fail> {
    let id = need(cx.r.id())?;
    cx.app.library.get(&id).cloned().ok_or_else(no_item)
}

/// As many items from the given number on as fit a frame.
// TRLC-LINKS: REQ-FW-012, REQ-FW-250
pub fn list<F>(cx: &mut Cx<F>) -> Answer {
    let first = need(cx.r.u16())? as usize;
    let all = cx.app.library.items();
    let (mut n, mut records) = (0, Wr::default());
    for i in all.iter().skip(first) {
        let mut w = Wr::default();
        item(&mut w, cx.app, i);
        if records.0.len() + w.0.len() + MARGIN > cx.ed.max_frame {
            break;
        }
        records.raw(&w.0);
        n += 1;
    }
    let mut w = Wr::default();
    w.u16(all.len() as u16).u16(n).raw(&records.0);
    Ok(w)
}

/// What an item is and what it needs; for data, only the cycles that it adds to a module.
// TRLC-LINKS: REQ-FW-288, REQ-FW-012, REQ-FW-250, REQ-FW-275
fn item(w: &mut Wr, app: &App, i: &Item) {
    w.raw(&i.id).u8(i.file.kind.code()).u32(i.file.size);
    w.u16(flags(app, i)).str(&i.title);
    match i.module() {
        Some(m) => module(w, m),
        None => {
            w.str("").str("").raw(&[0; 4]).raw(&[0; 4]);
            w.u32(i.cost.cycles).raw(&[0; 12]);
        }
    }
    w.u16(app.presets_using(&i.id).len() as u16);
}

// TRLC-LINKS: REQ-FW-012, REQ-FW-275
fn module(w: &mut Wr, m: &Module) {
    let [major, minor, patch] = m.version;
    let code = m.images.iter().map(|i| i.code).max();
    w.str(&m.name)
        .str(&alloc::format!("{major}.{minor}.{patch}"));
    w.raw(&[m.class, m.n_in, m.n_out, m.n_params]);
    w.u16(m.events as u16).u16(m.emits as u16).u32(m.cycles);
    w.u32(code.unwrap_or(0)).u32(m.state_int).u32(m.state_ext);
}

// TRLC-LINKS: REQ-FW-012, REQ-FW-253, REQ-FW-266, REQ-FW-275, REQ-FW-413, REQ-FW-414
pub fn flags(app: &App, i: &Item) -> u16 {
    let module = i.module();
    let is = |f: fn(&Module) -> bool| module.is_some_and(f);
    let s = &app.settings;
    let used = app.library.standing(&i.id, s);
    let bits = [
        i.redistributable,
        is(|m| m.experimental),
        is(|m| m.signer != Signer::None),
        used.asks() && used != Use::Held,
        s.is_held(&i.id),
        is(|m| m.source),
        is(|m| m.size == Size::Large),
        is(|m| m.size == Size::Unit),
        is(|m| m.unfinished),
        used == Use::Namesake,
    ];
    (0..).zip(bits).fold(0, |f, (n, b)| f | (b as u16) << n)
}

/// The files that are not used, with the reason.
// TRLC-LINKS: REQ-FW-012, REQ-FW-280
pub fn refused<F>(cx: &mut Cx<F>) -> Answer {
    let mut w = Wr::default();
    w.list(cx.app.library.refused().iter(), |w, (file, why)| {
        refused_file(w, file, why);
    });
    Ok(w)
}
// TRLC-LINKS: REQ-FW-012, REQ-FW-280
fn refused_file(w: &mut Wr, file: &str, why: &Refused) {
    w.str(file).str(&why.text());
}

/// Delete an item. One that presets use stays, unless the client insists; it learns which.
// TRLC-LINKS: REQ-FW-012, REQ-FW-254, REQ-FW-131
pub fn delete<F: Files>(cx: &mut Cx<F>) -> Answer {
    let id = named(cx)?.id;
    let force = need(cx.r.u8())? != 0;
    let used = cx.app.presets_using(&id);
    let go = force || used.is_empty();
    if go {
        let r = cx.app.delete_item(&id, cx.files);
        r.map_err(storage_error)?;
    }
    let mut w = Wr::default();
    w.u8(go as u8);
    names(&mut w, used.iter().map(|(n, s)| (*n, s)));
    Ok(w)
}

/// Presets by number and name.
// TRLC-LINKS: REQ-FW-012
pub fn names<'a>(w: &mut Wr, presets: impl Iterator<Item = (u16, &'a String)>) {
    w.list(presets, |w, (n, s)| {
        w.u16(n).str(s);
    });
}

/// How much the unit still takes, so that a client can say beforehand what fits.
// TRLC-LINKS: REQ-FW-352
pub fn space<F>(cx: &mut Cx<F>) -> Answer {
    if cx.app.library.is_scanning() {
        return Err((err::BUSY, "The library is being read".into()));
    }
    cx.later = Some(Work::Space(Quest::new(None)));
    Ok(Wr::default())
}

/// A step of counting; the answer at the end.
// TRLC-LINKS: REQ-FW-352
pub fn free(q: &mut Quest, (app, files): (&App, &mut impl Files)) -> Option<Answer> {
    let s = q.step(app.library.freed(), files).transpose()?;
    Some(s.map_err(storage_error).map(|s| {
        let items = MAX_ITEMS - app.library.items().len();
        let largest = if items == 0 { 0 } else { s.found.min(MAX_FILE) };
        let presets = app.names.iter().filter(|n| n.is_empty()).count();
        let mut w = Wr::default();
        w.u32(s.found).u32(largest).u32(CLUSTER);
        w.u16(items as u16).u16(presets as u16);
        w
    }))
}

/// A piece of an item's file.
// TRLC-LINKS: REQ-FW-012
pub fn read<F: Files>(cx: &mut Cx<F>) -> Answer {
    let i = named(cx)?;
    let at = need(cx.r.u32())?.min(i.file.size);
    let n = need(cx.r.u32())?;
    let most = (cx.ed.max_frame - MARGIN).min(CHUNK as usize) as u32;
    let n = n.min(most).min(i.file.size - at);
    let mut b = alloc::vec![0; n as usize];
    let r = cx.files.read(&i.file, at, &mut b);
    r.map_err(storage_error)?;
    let mut w = Wr::default();
    w.u32(i.file.size).bytes(&b);
    Ok(w)
}

/// Use one file from now on. One that was held back, or has the name of a sound that was, goes on waiting
/// unless the client says that the user knows that. The answer has both facts.
// TRLC-LINKS: REQ-FW-012, REQ-FW-413, REQ-FW-414, REQ-FW-417
pub fn allow<F>(cx: &mut Cx<F>) -> Answer {
    let i = named(cx)?;
    let again = need(cx.r.u8())? != 0;
    let s = &cx.app.settings;
    let (is_held, has_name) = (s.is_held(&i.id), s.has_held_name(&i.as_held()));
    let standing = cx.app.library.standing(&i.id, s);
    let waits = matches!(standing, Use::Held | Use::Namesake) && !again;
    let is_known = i.module().is_none() || s.allowed.contains(&i.id);
    if !waits && !is_known && !cx.app.permit(&[i.id]) {
        return Err((err::STORAGE_FULL, TOO_MANY.into()));
    }
    let mut w = Wr::default();
    w.u8(waits as u8);
    w.u8(is_held as u8 | (has_name as u8) << 1);
    Ok(w)
}
