// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Requests about presets, and live changes of the one that plays.
use super::{need, Answer, Cx, Work, Wr};
use crate::app::store::{self, TOO_LARGE};
use crate::app::{App, Estimate, EDITED, PRESETS};
use crate::files::Files;
use crate::library::Shelf;
use crate::pjson;
use crate::preset::{At, Preset};
use crate::upload::Fail;
use alloc::boxed::Box;
use ohfw_proto::ohep::err;

// TRLC-LINKS: REQ-FW-012
fn none(text: &str) -> Fail {
    (err::NO_SUCH_ITEM, text.into())
}

// TRLC-LINKS: REQ-FW-012
pub fn list<F>(cx: &mut Cx<F>) -> Answer {
    let mut w = Wr::default();
    w.u16(cx.app.preset_index).u8(cx.app.dirty as u8);
    let named = (0..).zip(&cx.app.names).filter(|(_, n)| !n.is_empty());
    super::items::names(&mut w, named);
    Ok(w)
}

// TRLC-LINKS: REQ-FW-012
fn slot<F>(cx: &mut Cx<F>) -> Result<u16, Fail> {
    let n = need(cx.r.u16())?;
    let ok = n < PRESETS;
    ok.then_some(n).ok_or(none("There is no such preset"))
}

// TRLC-LINKS: REQ-FW-012
pub fn get<F>(cx: &mut Cx<F>) -> Answer {
    let n = need(cx.r.u16())?;
    let mut w = Wr::default();
    if n == EDITED {
        w.str(&pjson::to_json(&cx.app.preset));
        return Ok(w);
    }
    let is_used = cx
        .app
        .names
        .get(usize::from(n))
        .is_some_and(|n| !n.is_empty());
    let why = if is_used {
        "This preset is damaged, or of another version of the firmware"
    } else {
        "This place is empty"
    };
    let p = cx.app.preset_at(n).ok_or(none(why))?;
    w.str(&pjson::to_json(&p));
    Ok(w)
}

// TRLC-LINKS: REQ-FW-012
fn preset<F>(cx: &mut Cx<F>) -> Result<Preset, Fail> {
    let text = need(cx.r.str())?;
    pjson::from_json(text).map_err(|e| (err::BAD_PAYLOAD, e.0.into()))
}

// TRLC-LINKS: REQ-FW-012, REQ-FW-263
fn load(e: Estimate) -> Wr {
    let mut w = Wr::default();
    w.u16(e.permille[0]).u16(e.permille[1]);
    w.list(e.problems.iter(), |w, p| {
        w.str(p);
    });
    w
}

/// Store a preset, also one that cannot play now; the client learns why.
// TRLC-LINKS: REQ-FW-012, REQ-FW-091
pub fn put<F: Files>(cx: &mut Cx<F>) -> Answer {
    cx.later = Some(Work::Store(
        slot(cx)?,
        Box::new(preset(cx)?),
        Shelf::default(),
    ));
    Ok(Wr::default())
}

/// Open one module of the preset that is to be stored; when all are open, store it.
// TRLC-LINKS: REQ-FW-012, REQ-FW-091
pub fn store(
    (n, p, shelf): (u16, &mut Preset, &mut Shelf),
    (app, files): (&mut App, &mut impl Files),
) -> Option<Answer> {
    if app.open_for((p, shelf), files) {
        return None;
    }
    let e = app.estimate(p, shelf);
    if !app.store_preset(n, p) {
        let failed = (err::STORAGE_FULL, "The preset cannot be stored");
        return Some(Err(match store::fits(p) {
            true => refused(app, failed),
            false => (err::STORAGE_FULL, TOO_LARGE.into()),
        }));
    }
    app.preset_came(n, p);
    Some(Ok(load(e)))
}

/// Why the store took no change: the reason given, or one that passes.
// TRLC-LINKS: REQ-FW-012, REQ-FW-094, REQ-FW-357, REQ-FW-373
fn refused(app: &App, (code, text): (u16, &str)) -> Fail {
    if app.is_restoring() {
        let passes = "The unit is putting its backup back. Try again in a few seconds.";
        return (err::BUSY, passes.into());
    }
    (code, app.refusal().unwrap_or(text).into())
}

/// Play a preset in the place of the one in use, without storing it.
// TRLC-LINKS: REQ-FW-012, REQ-FW-090, REQ-FW-266
pub fn live<F: Files>(cx: &mut Cx<F>) -> Answer {
    let p = preset(cx)?;
    let old = cx.app.preset.items();
    let new = p.blocks().map(|(_, b)| b.module.id);
    let added = new.into_iter().find(|id| !old.contains(id));
    cx.app.nav.added = added.or(cx.app.nav.added);
    cx.app.use_preset(p);
    cx.later = Some(Work::Load);
    Ok(Wr::default())
}

// TRLC-LINKS: REQ-FW-012, REQ-FW-001
pub fn select<F: Files>(cx: &mut Cx<F>) -> Answer {
    let n = slot(cx)?;
    if cx.app.names[n as usize].is_empty() {
        return Err(none("This place is empty"));
    }
    cx.app.load_preset(n);
    cx.later = Some(Work::Load);
    Ok(Wr::default())
}

/// The answer when the preset has loaded. One that does not fit leaves what played before.
// TRLC-LINKS: REQ-FW-012, REQ-FW-263
pub fn loaded(app: &App) -> Option<Answer> {
    let r = app.loaded()?;
    Some(
        r.map(|_| load(app.playing()))
            .map_err(|e| (err::OVERLOAD, e)),
    )
}

// TRLC-LINKS: REQ-FW-012
pub fn delete<F>(cx: &mut Cx<F>) -> Answer {
    let n = slot(cx)?;
    if !cx.app.delete_preset(n) {
        let failed = (err::TRANSFER, "The preset cannot be deleted");
        return Err(refused(cx.app, failed));
    }
    cx.later = Some(Work::Stored(Wr::default()));
    Ok(Wr::default())
}

/// The answer to a change of the presets, once the memory has it: a computer that is told so may be unplugged.
// TRLC-LINKS: REQ-FW-012, REQ-FW-094
pub fn stored(answer: &mut Wr, app: &App) -> Option<Answer> {
    let failed =
        "The memory of the unit refuses the change. It is tried again until the unit is off.";
    Some(match app.is_saved()? {
        true => Ok(core::mem::take(answer)),
        false => Err((err::TRANSFER, failed.into())),
    })
}

/// The address of a block that is there.
// TRLC-LINKS: REQ-FW-012
fn block<F>(cx: &mut Cx<F>) -> Result<At, Fail> {
    let at = (need(cx.r.u8())?, need(cx.r.u8())?);
    let there = cx.app.preset.block(at).map(|_| at);
    there.ok_or(none("There is no such sound in the preset"))
}

/// Set a control. The tempo is the preset's, and an item is chosen with the whole preset.
// TRLC-LINKS: REQ-FW-012, REQ-FW-061
pub fn set_param<F>(cx: &mut Cx<F>) -> Answer {
    let at = block(cx)?;
    let (k, v) = (need(cx.r.u8())?, need(cx.r.f32())?);
    let params = cx.app.open_at(at).map(|o| &o.params);
    let p = params.and_then(|p| p.get(k as usize));
    let p = p.filter(|p| !p.is_tempo() && p.data_kind().is_none());
    let p = p.ok_or(none("The sound has no such control"))?;
    let v = p.clamp(need(Some(v).filter(|v| v.is_finite()))?);
    cx.app.set_param(at, k, v);
    let mut w = Wr::default();
    w.f32(v);
    Ok(w)
}

// TRLC-LINKS: REQ-FW-012, REQ-FW-060
pub fn set_block<F>(cx: &mut Cx<F>) -> Answer {
    let at = block(cx)?;
    let on = need(cx.r.u8())? != 0;
    if cx.app.is_heard(at) != on {
        cx.app.toggle_block(at);
    }
    Ok(Wr::default())
}
