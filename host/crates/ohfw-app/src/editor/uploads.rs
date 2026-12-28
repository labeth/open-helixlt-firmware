// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Requests that bring a file into the library.
use super::{need, Answer, Cx, Editor, Work, Wr};
use crate::app::App;
use crate::files::{Files, Kind};
use crate::library::MAX_ITEMS;
use crate::module::Item;
use crate::preset::ItemId;
use crate::upload::{Begin, Fail, Step, Upload, CHUNK};
use ohfw_proto::ohep::{err, Rd};

// TRLC-LINKS: REQ-FW-087
fn busy(text: &str) -> Fail {
    (err::BUSY, text.into())
}

// TRLC-LINKS: REQ-FW-084, REQ-FW-251
fn given_up() -> Fail {
    (err::TRANSFER, "The upload was given up".into())
}

// TRLC-LINKS: REQ-FW-087, REQ-FW-411
fn full() -> Fail {
    let text = "The library is full: remove something";
    (err::STORAGE_FULL, text.into())
}

// TRLC-LINKS: REQ-FW-012, REQ-FW-087
fn request(r: &mut Rd) -> Result<Begin, Fail> {
    let kind = Kind::from_code(need(r.u8())?);
    let size = need(r.u32())?;
    let sha256 = need(r.take(32).and_then(|b| b.try_into().ok()))?;
    let filename = need(r.str())?.into();
    let text = "The unit does not take files of this kind";
    Ok(Begin {
        kind: kind.ok_or((err::NOT_SUPPORTED, text.into()))?,
        size,
        sha256,
        filename,
    })
}

/// A new upload takes the place of an open one; the same one goes on.
// TRLC-LINKS: REQ-FW-012, REQ-FW-087, REQ-FW-251
// ENGMODEL-LINKS: EVT-UPLOAD-BEGIN, EVT-UPLOAD-RESUME, TR-USB-UPLOAD-REPLACE, TR-USB-UPLOAD-RESUME
pub fn begin<F>(cx: &mut Cx<F>) -> Answer {
    let b = request(&mut cx.r)?;

    if cx.app.library.is_scanning() {
        return Err(busy("The library is being read"));
    }
    if cx.app.library.items().len() >= MAX_ITEMS {
        return Err(full());
    }
    let open = cx.ed.upload.take().filter(|u| u.begin == b);
    cx.ed.upload = match open {
        Some(u) => Some(u),
        None => {
            cx.ed.last_transfer += 1;
            Some(Upload::new(cx.ed.last_transfer, b)?)
        }
    };
    cx.later = Some(Work::Begin);
    Ok(Wr::default())
}

/// The open upload, when it is the one the request names.
// TRLC-LINKS: REQ-FW-012, REQ-FW-087
fn open<'a, F>(cx: &'a mut Cx<F>) -> Result<&'a mut Upload, Fail> {
    let id = need(cx.r.u32())?;
    let u = cx.ed.upload.as_mut().filter(|u| u.transfer == id);
    u.filter(|u| !u.is_checking())
        .ok_or((err::TRANSFER, "This transfer is not open".into()))
}

// TRLC-LINKS: REQ-FW-012, REQ-FW-087
// ENGMODEL-LINKS: EVT-UPLOAD-DATA
pub fn data<F>(cx: &mut Cx<F>) -> Answer {
    open(cx)?;
    let (at, b) = (need(cx.r.u32())?, need(cx.r.bytes())?);
    need(cx.ed.upload.as_mut())?.data((at, b))?;
    cx.later = Some(Work::Write);
    Ok(Wr::default())
}

/// The file is complete. Its check takes many passes: the answer comes when it is done.
// TRLC-LINKS: REQ-FW-012, REQ-FW-087
// ENGMODEL-LINKS: EVT-UPLOAD-END, FLOW-FW-UPLOAD
pub fn end<F: Files>(cx: &mut Cx<F>) -> Answer {
    open(cx)?;
    let u = need(cx.ed.upload.as_mut())?;
    u.end(cx.files)?;
    cx.later = Some(Work::Check);
    Ok(Wr::default())
}

// TRLC-LINKS: REQ-FW-012, REQ-FW-251
// ENGMODEL-LINKS: TR-USB-UPLOAD-ABORT, EVT-UPLOAD-ABORT
pub fn abort<F>(cx: &mut Cx<F>) -> Answer {
    let id = need(cx.r.u32())?;
    let ed = &mut *cx.ed;
    if ed.upload.as_ref().is_some_and(|u| u.transfer == id) {
        ed.drive_taken();
    }
    Ok(Wr::default())
}

impl Editor {
    /// The open upload ends without a trace: the computer takes the drive, or the client gives
    /// up. The space it wrote to is free, so the same file starts anew. An UPLOAD_END that
    /// waits for the check learns it from [`Self::check_upload`].
    // TRLC-LINKS: REQ-FW-084, REQ-FW-251
    // ENGMODEL-LINKS: TR-USB-DRIVE
    pub fn drive_taken(&mut self) {
        self.upload = None;
    }

    /// Look for space in a little of the drive; the answer when there is some, or none anywhere.
    // TRLC-LINKS: REQ-FW-087, REQ-FW-350
    pub(super) fn begin_upload(&mut self, (app, files): (&App, &mut impl Files)) -> Option<Answer> {
        let Some(mut u) = self.upload.take() else {
            return Some(Err(given_up()));
        };
        let found = match u.find_space(app.library.freed(), files) {
            Ok(found) => found,
            Err(e) => return Some(Err(e)),
        };
        let mut w = Wr::default();
        w.u32(u.transfer).u32(CHUNK);
        self.upload = Some(u);
        found.then_some(Ok(w))
    }

    /// Write a little of the data that came; the answer when all of it is written.
    // TRLC-LINKS: REQ-FW-087, REQ-FW-350
    pub(super) fn write_upload(&mut self, files: &mut impl Files) -> Option<Answer> {
        let Some(u) = &mut self.upload else {
            return Some(Err(given_up()));
        };
        let next = u.write_some(files).transpose()?;
        Some(next.map(|n| {
            let mut w = Wr::default();
            w.u32(n);
            w
        }))
    }

    /// One step of the check of the uploaded file; the answer when it is over.
    // TRLC-LINKS: REQ-FW-087, REQ-FW-250
    pub(super) fn check_upload(
        &mut self,
        (app, files): (&mut App, &mut impl Files),
    ) -> Option<Answer> {
        let Some(mut u) = self.upload.take() else {
            return Some(Err(given_up()));
        };
        match u.step(files) {
            Ok(Step::Checked(item)) if app.library.get(&item.id).is_some() => {
                return Some(answer(app, &item.id));
            }
            Ok(Step::Checked(item)) if !app.library.has_room(&item) => return Some(Err(full())),
            Ok(Step::Checked(item)) => u.enter(item),
            Ok(Step::Entered(item)) => return Some(join(app, item)),
            Ok(Step::More) => {}
            Err(e) => return Some(Err(e)),
        }
        self.upload = Some(u);
        None
    }
}

/// The new item is in the library. The preset is loaded again only when it waits for it: otherwise its
/// sounds would be interrupted for nothing.
// TRLC-LINKS: REQ-FW-087, REQ-FW-250, REQ-FW-131
fn join(app: &mut App, item: Item) -> Answer {
    let id = item.id;
    app.library.add(item);
    if app.preset.waits_for(&id) {
        app.reload();
    }
    answer(app, &id)
}

/// The answer names the item, whether it is new or was there already.
// TRLC-LINKS: REQ-FW-087
fn answer(app: &App, id: &ItemId) -> Answer {
    let item = need(app.library.get(id))?;
    let mut w = Wr::default();
    w.u16(super::items::flags(app, item)).raw(id);
    Ok(w)
}
