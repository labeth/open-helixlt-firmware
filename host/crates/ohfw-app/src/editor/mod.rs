// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The editor protocol (`docs/editor-protocol-impl.md`): requests and their answers, and the
//! events the unit sends on its own.
mod code;
mod items;
mod presets;
#[cfg(test)]
mod tests;
mod uploads;

use crate::app::{App, Sys};
use crate::files::{Files, Quest};
use crate::library::Shelf;
use crate::preset::Preset;
use crate::upload::{Fail, Upload};
use alloc::boxed::Box;
use alloc::string::ToString;
use alloc::vec::Vec;
use code::Wr;
use ohfw_proto::ohep::{self, err, ty, Rd};

/// Version of the protocol and of the module format.
const VERSION: u16 = 1;
const MODULE_ABI: u32 = 1;
/// Presets, live parameters, sound modules, meters.
const CAPABILITIES: u32 = 0b1111;
/// The unit was started without user modules.
const SAFE_START: u32 = 1 << 4;
/// Shortest time between two METER events, ms.
const METER_MIN: u16 = 50;

/// Who the unit is.
#[derive(Clone, Copy, Debug, Default)]
pub struct Identity {
    pub firmware: &'static str,
    pub serial: u32,
}

/// The connection to an editor.
// ENGMODEL-LINKS: IF-FW-EDITOR-PROTOCOL
#[derive(Debug, Default)]
pub struct Editor {
    identity: Identity,
    max_frame: usize,
    /// Time between two METER events in µs (0: none), and when the next one is due.
    meters: (u64, u64),
    /// The open upload: one at a time.
    upload: Option<Upload>,
    last_transfer: u32,
    /// The request that is answered when its work is done.
    later: Option<Later>,
    /// The state of the library the editor knows.
    library: u32,
}

/// A request that takes more than one pass of the main loop.
#[derive(Debug)]
struct Later {
    ty: u16,
    seq: u32,
    work: Work,
}

#[derive(Debug)]
enum Work {
    /// Space for an upload is looked for.
    Begin,
    /// Free space is counted.
    Space(Quest),
    /// Data of an upload is written.
    Write,
    /// The uploaded file is checked.
    Check,
    /// The preset loads.
    Load,
    /// The modules of a preset are opened, to store it with all its values.
    Store(u16, Box<Preset>, Shelf),
    /// A change of the presets is on its way to the memory; what to answer when it is there.
    Stored(Wr),
}

impl Work {
    /// A change is on its way to the memory: its answer waits until it is there. An error is told at once.
    // TRLC-LINKS: REQ-FW-012
    fn wait_for(&mut self, stored: Answer) -> Option<Answer> {
        match stored {
            Ok(answer) => {
                *self = Work::Stored(answer);
                None
            }
            Err(e) => Some(Err(e)),
        }
    }
}

/// A request being answered.
struct Cx<'a, F> {
    ed: &'a mut Editor,
    app: &'a mut App,
    files: &'a mut F,
    r: Rd<'a>,
    /// What is left to do before the answer.
    later: Option<Work>,
}

type Answer = Result<Wr, Fail>;
type Handler<F> = fn(&mut Cx<F>) -> Answer;

// TRLC-LINKS: REQ-FW-012
fn bad<T>() -> Result<T, Fail> {
    Err((err::BAD_PAYLOAD, "The message is damaged".into()))
}
// TRLC-LINKS: REQ-FW-012
fn need<T>(x: Option<T>) -> Result<T, Fail> {
    x.map_or_else(bad, Ok)
}

/// Every request with what answers it.
// TRLC-LINKS: REQ-FW-012
fn handlers<F: Files>() -> [(u16, Handler<F>); 22] {
    [
        (ty::HELLO, hello),
        (ty::PING, ping),
        (ty::DRIVE_MODE, drive_mode),
        (ty::METER_SUBSCRIBE, subscribe),
        (ty::LIBRARY_LIST, items::list),
        (ty::LIBRARY_REFUSED, items::refused),
        (ty::SPACE, items::space),
        (ty::ITEM_DELETE, items::delete),
        (ty::ITEM_READ, items::read),
        (ty::ITEM_ALLOW, items::allow),
        (ty::UPLOAD_BEGIN, uploads::begin),
        (ty::UPLOAD_DATA, uploads::data),
        (ty::UPLOAD_END, uploads::end),
        (ty::UPLOAD_ABORT, uploads::abort),
        (ty::PRESET_LIST, presets::list),
        (ty::PRESET_GET, presets::get),
        (ty::PRESET_PUT, presets::put),
        (ty::PRESET_LIVE, presets::live),
        (ty::PRESET_SELECT, presets::select),
        (ty::PRESET_DELETE, presets::delete),
        (ty::PARAM_SET, presets::set_param),
        (ty::BLOCK_SET, presets::set_block),
    ]
}

// TRLC-LINKS: REQ-FW-012
fn hello<F>(cx: &mut Cx<F>) -> Answer {
    need(cx.r.u16())?;
    let theirs = need(cx.r.u32())? as usize;
    cx.ed.max_frame = theirs.clamp(MIN_FRAME, ohep::MAX_FRAME);
    let safe = if cx.app.library.safe_start {
        SAFE_START
    } else {
        0
    };
    let mut w = Wr::default();
    w.u16(VERSION).u32(cx.ed.max_frame as u32);
    w.str("open helix LT").str(cx.ed.identity.firmware);
    w.str(&cx.ed.identity.serial.to_string());
    w.u32(CAPABILITIES | safe).u8(2).u32(MODULE_ABI);
    w.u16(crate::library::MAX_ITEMS as u16);
    Ok(w)
}

/// Every client takes frames of this size.
const MIN_FRAME: usize = 4096;

// TRLC-LINKS: REQ-FW-012
fn ping<F>(cx: &mut Cx<F>) -> Answer {
    let mut w = Wr::default();
    w.bytes(need(cx.r.bytes())?);
    Ok(w)
}

// TRLC-LINKS: REQ-FW-012, REQ-FW-083
// ENGMODEL-LINKS: EVT-DRIVE-REQUEST
fn drive_mode<F>(cx: &mut Cx<F>) -> Answer {
    let on = need(cx.r.u8())? != 0;
    cx.app.out.sys.push(Sys::Drive(on));
    Ok(Wr::default())
}

// TRLC-LINKS: REQ-FW-012
fn subscribe<F>(cx: &mut Cx<F>) -> Answer {
    let period = match need(cx.r.u16())? {
        0 => 0,
        ms => ms.max(METER_MIN) as u64 * 1000,
    };
    cx.ed.meters = (period, cx.app.now + period);
    Ok(Wr::default())
}

impl Editor {
    // TRLC-LINKS: REQ-FW-012
    pub fn new(identity: Identity) -> Self {
        Editor {
            identity,
            max_frame: MIN_FRAME,
            ..Editor::default()
        }
    }

    /// The connection is a new one. The editor asks for the library itself, and for meters if it wants them; a
    /// request of the connection before gets no answer. An upload goes on when it is asked for again, but not one
    /// that was being checked: that takes no more data.
    // TRLC-LINKS: REQ-FW-012, REQ-FW-494
    pub fn connected(&mut self, app: &App) {
        self.library = app.changes();
        self.meters = (0, 0);
        self.later = None;
        self.upload = self.upload.take().filter(|u| !u.is_checking());
    }

    // TRLC-LINKS: REQ-FW-012
    fn frame(&self, (flags, ty, seq): (u8, u16, u32), w: Wr) -> Vec<u8> {
        let mut out = alloc::vec![0; ohep::HEADER + w.0.len() + ohep::TRAILER];
        ohep::build(&mut out, (flags, ty, seq), &w.0);
        out
    }
    // TRLC-LINKS: REQ-FW-012
    fn event(&self, ty: u16, w: Wr) -> Option<Vec<u8>> {
        Some(self.frame((ohep::FLAG_EVENT, ty, 0), w))
    }
    /// The frame of an answer. One that does not fit what the client takes is an error.
    // TRLC-LINKS: REQ-FW-012
    fn answer(&self, (ty, seq): (u16, u32), a: Answer) -> Vec<u8> {
        let room = self.max_frame - ohep::HEADER - ohep::TRAILER;
        let a = a.and_then(|w| match w.0.len() <= room {
            true => Ok(w),
            false => Err((err::NOT_SUPPORTED, "Too long for one message".into())),
        });
        match a {
            Ok(w) => self.frame((ohep::FLAG_RESPONSE, ty, seq), w),
            Err((code, text)) => {
                let mut w = Wr::default();
                w.u16(code).str(&text);
                self.frame((ohep::FLAG_RESPONSE | ohep::FLAG_ERROR, ty, seq), w)
            }
        }
    }

    /// Whether a request is under way; another one is refused until it is answered.
    // TRLC-LINKS: REQ-FW-012
    pub fn is_busy(&self) -> bool {
        self.later.is_some()
    }

    /// Answer a request. A damaged frame gets no answer; one that takes longer gets it from
    /// [`Self::service`].
    // TRLC-LINKS: REQ-FW-012
    pub fn handle(
        &mut self,
        frame: &[u8],
        (app, files): (&mut App, &mut impl Files),
    ) -> Option<Vec<u8>> {
        let (h, payload) = ohep::parse(frame).ok()?;
        if h.flags != 0 {
            return None;
        }
        if self.is_busy() {
            let busy = Err((err::BUSY, "The last request is still under way".into()));
            return Some(self.answer((h.ty, h.seq), busy));
        }
        let known = handlers().into_iter().find(|(t, _)| *t == h.ty);
        let mut cx = Cx {
            ed: self,
            app,
            files,
            r: Rd::new(payload),
            later: None,
        };
        let a = match known {
            Some((_, f)) => f(&mut cx),
            None => Err((
                err::UNKNOWN_TYPE,
                "The unit does not know this message".into(),
            )),
        };
        let (ty, seq) = (h.ty, h.seq);
        match cx.later.filter(|_| a.is_ok()) {
            Some(work) => {
                self.later = Some(Later { ty, seq, work });
                None
            }
            None => Some(self.answer((ty, seq), a)),
        }
    }

    /// The work of one pass: a step of the request under way, or an event that is due.
    // TRLC-LINKS: REQ-FW-012, REQ-FW-087
    pub fn service(&mut self, (app, files): (&mut App, &mut impl Files)) -> Option<Vec<u8>> {
        if let Some(mut l) = self.later.take() {
            let Some(a) = self.go_on(&mut l.work, (app, files)) else {
                self.later = Some(l);
                return None;
            };
            return Some(self.answer((l.ty, l.seq), a));
        }
        self.library_event(app)
            .or_else(|| self.trouble_event(app))
            .or_else(|| self.meter_event(app))
    }

    /// One step of a longer request; its answer when it is done.
    // TRLC-LINKS: REQ-FW-012
    fn go_on(&mut self, w: &mut Work, (app, files): (&mut App, &mut impl Files)) -> Option<Answer> {
        match w {
            Work::Space(q) => items::free(q, (app, files)),
            Work::Write => self.write_upload(files),
            Work::Check => self.check_upload((app, files)),
            Work::Begin => self.begin_upload((app, files)),
            Work::Load => presets::loaded(app),
            Work::Store(n, p, shelf) => {
                let stored = presets::store((*n, p, shelf), (app, files))?;
                w.wait_for(stored)
            }
            Work::Stored(answer) => presets::stored(answer, app),
        }
    }

    /// The library has changed: the client lists it again.
    // TRLC-LINKS: REQ-FW-012, REQ-FW-250
    fn library_event(&mut self, app: &App) -> Option<Vec<u8>> {
        let now = app.changes();
        if app.library.is_scanning() || now == self.library {
            return None;
        }
        self.library = now;
        self.event(ty::LIBRARY_CHANGED, Wr::default())
    }

    // TRLC-LINKS: REQ-FW-012, REQ-FW-257
    fn trouble_event(&mut self, app: &mut App) -> Option<Vec<u8>> {
        if app.readings.trouble.is_empty() {
            return None;
        }
        let t = app.readings.trouble.remove(0);
        let mut w = Wr::default();
        w.u8(t.what as u8).u8(t.at.0).u8(t.at.1).str(&t.text);
        self.event(ty::TROUBLE, w)
    }

    // TRLC-LINKS: REQ-FW-012
    fn meter_event(&mut self, app: &App) -> Option<Vec<u8>> {
        let (period, due) = self.meters;
        if period == 0 || app.now < due {
            return None;
        }
        self.meters.1 = app.now + period;
        let mut w = Wr::default();
        for (load, peak) in app.readings.load {
            w.u16(load).u16(peak);
        }
        let all = app.readings.meters.iter();
        let shown = all.filter_map(|(at, v)| Some((*at, v, &app.open_at(*at)?.ui.meters)));
        let meters = shown
            .flat_map(|(at, v, m)| m.iter().map(move |m| (at, m.p, v[m.p as usize % v.len()])));
        w.list(meters, |w, ((part, block), k, v)| {
            w.u8(part).u8(block).u8(k).f32(v);
        });
        self.event(ty::METER, w)
    }
}
