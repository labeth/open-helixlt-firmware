// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
mod library;
mod live;
mod shared;
mod transfer;

use super::*;
use crate::bench::Unit;
use crate::fixture;
use crate::preset::{DRUMS, GUITAR, KEYS};
use alloc::string::String;
use ohfw_screen::samples;

/// An answer or an event: type, flags, payload.
type Frame = (u16, u8, Vec<u8>);

/// A unit with an editor connected to it.
struct Desk {
    u: Unit,
    ed: Editor,
    seq: u32,
}

impl Desk {
    // TRLC-LINKS: REQ-FW-012
    fn new(u: Unit) -> Desk {
        let who = Identity {
            firmware: "test",
            serial: 7,
        };
        let mut d = Desk {
            u,
            ed: Editor::new(who),
            seq: 0,
        };
        d.events();
        d
    }

    // TRLC-LINKS: REQ-FW-012
    fn send(&mut self, ty: u16, payload: &[u8]) -> Option<Frame> {
        self.seq += 1;
        let mut f = alloc::vec![0; 64 + payload.len()];
        let n = ohep::build(&mut f, (0, ty, self.seq), payload);
        let a = self
            .ed
            .handle(&f[..n], (&mut self.u.app, &mut self.u.files))?;
        assert!(a.len() <= self.ed.max_frame);
        let (h, p) = ohep::parse(&a).unwrap();
        assert_eq!((h.ty, h.seq), (ty, self.seq));
        Some((h.ty, h.flags, p.to_vec()))
    }

    /// The answer to a request, or its error code and message.
    // TRLC-LINKS: REQ-FW-012
    fn ask(&mut self, ty: u16, write: impl FnOnce(&mut Wr)) -> Result<Vec<u8>, (u16, String)> {
        let mut w = Wr::default();
        write(&mut w);
        let a = self.send(ty, &w.0).or_else(|| self.next());
        let (_, flags, p) = a.unwrap();
        if flags & ohep::FLAG_ERROR == 0 {
            return Ok(p);
        }
        let mut r = Rd::new(&p);
        Err((r.u16().unwrap(), r.str().unwrap().into()))
    }

    /// The next frame the unit sends on its own.
    // TRLC-LINKS: REQ-FW-012
    fn next(&mut self) -> Option<Frame> {
        for _ in 0..2000 {
            self.u.app.service(&mut self.u.files);
            let f = self.ed.service((&mut self.u.app, &mut self.u.files));
            if let Some(f) = f {
                let (h, p) = ohep::parse(&f).unwrap();
                return Some((h.ty, h.flags, p.to_vec()));
            }
        }
        None
    }

    /// Types of all events that wait.
    // TRLC-LINKS: REQ-FW-012
    fn events(&mut self) -> Vec<u16> {
        core::iter::from_fn(|| self.next()).map(|f| f.0).collect()
    }

    // TRLC-LINKS: REQ-FW-250
    fn id_of(&self, title: &str) -> [u8; 16] {
        let mut all = self.u.app.library.items().iter();
        all.find(|i| i.title == title).unwrap().id
    }
}

#[test]
// TRLC-LINKS: REQ-FW-012
fn the_unit_says_what_it_is() {
    let mut d = Desk::new(Unit::new());
    let hello = |w: &mut Wr| {
        w.u16(1).u32(1 << 20).str("test");
    };
    let a = d.ask(ty::HELLO, hello).unwrap();
    let mut r = Rd::new(&a);
    assert_eq!((r.u16(), r.u32()), (Some(1), Some(20 * 1024)));
    assert_eq!(r.str(), Some("open helix LT"));
    assert_eq!((r.str(), r.str()), (Some("test"), Some("7")));
    let numbers = (r.u32(), r.u8(), r.u32(), r.u16());
    assert_eq!(numbers, (Some(15), Some(2), Some(1), Some(256)));
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-265
fn a_safe_start_is_said() {
    let mut u = Unit::new();
    u.app.library.safe_start = true;
    let mut d = Desk::new(u);
    let a = d.ask(ty::HELLO, |w| {
        w.u16(1).u32(4096);
    });
    let a = a.unwrap();
    let mut r = Rd::new(&a);
    r.take(6).unwrap();
    let _ = (r.str(), r.str(), r.str());
    assert_eq!(r.u32(), Some(31));
}

#[test]
// TRLC-LINKS: REQ-FW-012
fn damaged_and_unknown_messages_do_no_harm() {
    let mut d = Desk::new(Unit::new());
    let mut f = [0; 32];
    let n = ohep::build(&mut f, (0, ty::PING, 1), &[0; 4]);
    f[n - 1] ^= 1;
    let to = (&mut d.u.app, &mut d.u.files);
    assert_eq!(d.ed.handle(&f[..n], to), None);
    let bytes = d.ask(ty::PING, |w| {
        w.bytes(b"hi");
    });
    assert_eq!(bytes.unwrap(), b"\x02\0\0\0hi");
    assert_eq!(d.ask(0x7777, |_| {}).unwrap_err().0, err::UNKNOWN_TYPE);
}

#[test]
// TRLC-LINKS: REQ-FW-012
fn every_request_with_nothing_in_it_is_answered() {
    let mut d = Desk::new(Unit::new());
    let empty = [ty::LIBRARY_REFUSED, ty::SPACE, ty::PRESET_LIST];
    for (t, _) in handlers::<fixture::MemFiles>() {
        let a = d.ask(t, |_| {}).map_err(|e| e.0);
        let good = empty.contains(&t);
        assert_eq!(a.is_ok(), good, "{t:#x} {a:?}");
        assert!(good || a == Err(err::BAD_PAYLOAD), "{t:#x} {a:?}");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-083
fn the_editor_asks_for_the_drive() {
    let mut d = Desk::new(Unit::new());
    d.u.app.take_out();
    d.ask(ty::DRIVE_MODE, |w| {
        w.u8(1);
    })
    .unwrap();
    assert_eq!(d.u.app.take_out().sys, [Sys::Drive(true)]);
}
