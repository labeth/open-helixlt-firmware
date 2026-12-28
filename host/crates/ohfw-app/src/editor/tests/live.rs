// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
use super::*;
use crate::files::Kind;
use crate::library::Use;

#[test]
// TRLC-LINKS: REQ-FW-012
fn a_request_waits_until_the_last_one_is_answered() {
    let mut d = Desk::new(Unit::new());
    d.u.add(GUITAR, &samples::DRIVE);
    let json = crate::pjson::to_json(&d.u.app.preset);
    let mut w = Wr::default();
    w.str(&json);
    assert!(d.send(ty::PRESET_LIVE, &w.0).is_none());
    assert!(d.ed.is_busy());
    let (_, flags, p) = d.send(ty::PING, &[0; 4]).unwrap();
    assert_eq!((flags, p[0]), (3, err::BUSY as u8));
    assert_eq!(d.next().unwrap().0, ty::PRESET_LIVE);
    assert!(!d.ed.is_busy());
    assert!(d.send(ty::PING, &[0; 4]).is_some());
}
use crate::app::Page;
use crate::engine::wire::msg;
use crate::preset::Preset;
use alloc::string::ToString;

/// Loads and problems of an answer.
// TRLC-LINKS: REQ-FW-012
fn load(a: &[u8]) -> ([u16; 2], Vec<String>) {
    let mut r = Rd::new(a);
    let loads = [r.u16().unwrap(), r.u16().unwrap()];
    let n = r.u16().unwrap();
    let text = (0..n).map(|_| r.str().unwrap().to_string());
    (loads, text.collect())
}

// TRLC-LINKS: REQ-FW-012
fn live(d: &mut Desk, json: &str) -> Result<([u16; 2], Vec<String>), (u16, String)> {
    let a = d.ask(ty::PRESET_LIVE, |w| {
        w.str(json);
    })?;
    Ok(load(&a))
}

/// A preset with these guitar sounds, by name and version; with an id by their items too.
// TRLC-LINKS: REQ-FW-255, REQ-FW-416
pub(super) fn json(modules: &[(&str, Option<[u8; 16]>)]) -> String {
    let hex = |id: [u8; 16]| -> String { id.iter().map(|b| alloc::format!("{b:02x}")).collect() };
    let block = |(m, id): &(&str, Option<[u8; 16]>)| {
        let item = id.map_or(String::new(), |id| {
            alloc::format!(r#","item":"{}""#, hex(id))
        });
        alloc::format!(r#"{{"module":"{m}","version":"1.0.0"{item}}}"#)
    };
    let blocks: Vec<String> = modules.iter().map(block).collect();
    let blocks = blocks.join(",");
    alloc::format!(r#"{{"v":1,"name":"Sent","parts":{{"guitar":{{"blocks":[{blocks}]}}}}}}"#)
}

// TRLC-LINKS: REQ-FW-255
fn module_of(d: &Desk, title: &str) -> String {
    let i = d.u.app.library.get(&d.id_of(title));
    i.and_then(|i| i.module()).unwrap().name.clone()
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-416
fn a_preset_that_gives_names_only_plays_nothing_there() {
    let mut d = Desk::new(Unit::new());
    let name = module_of(&d, samples::DRIVE.name);
    let (_, problems) = live(&mut d, &json(&[(&name, None)])).unwrap();
    assert_eq!(problems, [alloc::format!("{name}: Not in the library")]);
    assert_eq!(d.u.app.use_at((GUITAR, 0)), Use::Missing);
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-255
fn a_preset_that_gives_an_item_plays_it() {
    let mut d = Desk::new(Unit::new());
    let id = d.id_of(samples::DRIVE.name);
    let text = json(&[(&module_of(&d, samples::DRIVE.name), Some(id))]);
    let (loads, problems) = live(&mut d, &text).unwrap();
    assert!(loads[0] > 0 && problems.is_empty(), "{problems:?}");
    let b = &d.u.app.preset.parts[0][0];
    let open = d.u.app.open_at((GUITAR, 0)).unwrap();
    assert_eq!(
        (b.module.id, &b.values),
        (open.item.id, &open.block().values)
    );
    assert!(d.u.app.dirty);
    assert_eq!(d.u.app.nav.added, Some(b.module.id));
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-091
fn a_stored_preset_comes_back_as_it_was_sent() {
    let mut d = Desk::new(Unit::new());
    d.u.add(KEYS, &samples::PIANO);
    d.u.add(DRUMS, &samples::DRUMS);
    let get = |d: &mut Desk, n: u16| {
        let a = d.ask(ty::PRESET_GET, |w| {
            w.u16(n);
        });
        a.map(|a| Rd::new(&a).str().unwrap().to_string())
    };
    let text = get(&mut d, 0xFFFF).unwrap();
    let a = d.ask(ty::PRESET_PUT, |w| {
        w.u16(9).str(&text);
    });
    assert_eq!(load(&a.unwrap()).0, d.u.app.playing().permille);
    assert_eq!(get(&mut d, 9).unwrap(), text);
    assert_eq!(get(&mut d, 10).unwrap_err().0, err::NO_SUCH_ITEM);
    let list = d.ask(ty::PRESET_LIST, |_| {}).unwrap();
    assert_eq!(list[..5], [0, 0, 1, 2, 0], "first of two, edited");
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-256
fn a_missing_sound_is_a_problem_but_no_error() {
    let mut d = Desk::new(Unit::new());
    let text = json(&[("org.nobody.has", None)]);
    let missing = ["org.nobody.has: Not in the library"];
    assert_eq!(live(&mut d, &text).unwrap().1, missing);
    assert_eq!(d.u.app.preset.parts[0].len(), 1);
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-263
fn a_preset_that_is_too_much_is_stored_but_does_not_play() {
    let mut files = fixture::library();
    let mut heavy = fixture::module(&samples::AMP);
    heavy.provenance.title = "Heavy".into();
    heavy.cycles = soundpack::limits::NORMAL.cycles;
    files.add(Kind::Module, &fixture::file(&heavy));
    let mut d = Desk::new(Unit::with(files));
    d.u.add(GUITAR, &samples::GATE);
    let text = json(&[(&module_of(&d, "Heavy")[..], Some(d.id_of("Heavy"))); 3]);
    assert_eq!(live(&mut d, &text).unwrap_err().0, err::OVERLOAD);
    assert_eq!(d.u.sounds()[0], [samples::GATE.name]);
    let a = d.ask(ty::PRESET_PUT, |w| {
        w.u16(3).str(&text);
    });
    assert_eq!(load(&a.unwrap()).1.len(), 1);
    let select = d.ask(ty::PRESET_SELECT, |w| {
        w.u16(3);
    });
    assert_eq!(select.unwrap_err().0, err::OVERLOAD);
    assert_eq!(d.u.sounds()[0], [samples::GATE.name]);
}

#[test]
// TRLC-LINKS: REQ-FW-012
fn presets_are_selected_and_deleted() {
    let mut d = Desk::new(Unit::new());
    d.u.app.store_preset(5, &Preset::empty("Five"));
    let mut ask = |t: u16, n: u16| {
        let a = d.ask(t, |w| {
            w.u16(n);
        });
        a.map(|_| ()).map_err(|e| e.0)
    };
    let both = [ty::PRESET_SELECT, ty::PRESET_DELETE];
    assert_eq!(both.map(|t| ask(t, 5)), [Ok(()), Ok(())]);
    let again = [5, 128].map(|n| ask(ty::PRESET_SELECT, n));
    assert_eq!(again, [Err(err::NO_SUCH_ITEM); 2]);
    assert_eq!(d.u.app.preset_index, 5);
}

// TRLC-LINKS: REQ-FW-061
fn turn(d: &mut Desk, (k, v): (u8, f32)) -> Result<f32, u16> {
    let a = d.ask(ty::PARAM_SET, |w| {
        w.u8(GUITAR).u8(0).u8(k).f32(v);
    });
    a.map(|a| Rd::new(&a).f32().unwrap()).map_err(|e| e.0)
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-061
fn a_control_is_set_within_its_range() {
    let mut d = Desk::new(Unit::new());
    assert_eq!(turn(&mut d, (0, 1.0)), Err(err::NO_SUCH_ITEM));
    d.u.add(GUITAR, &samples::DRIVE);
    let max = d.u.app.open_at((GUITAR, 0)).unwrap().params[0].max;
    assert_eq!(turn(&mut d, (0, 1e9)), Ok(max));
    assert_eq!(d.u.app.preset.value((GUITAR, 0), 0), max);
    assert_eq!(turn(&mut d, (0, f32::NAN)), Err(err::BAD_PAYLOAD));
    assert_eq!(turn(&mut d, (99, 0.0)), Err(err::NO_SUCH_ITEM));
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-261
fn an_item_is_not_set_as_a_number() {
    let mut d = Desk::new(Unit::new());
    d.u.add(GUITAR, &samples::IRCAB);
    let params = &d.u.app.open_at((GUITAR, 0)).unwrap().params;
    let k = params.iter().position(|p| p.data_kind().is_some());
    let k = k.unwrap() as u8;
    assert_eq!(turn(&mut d, (k, 1.0)), Err(err::NO_SUCH_ITEM));
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-060
fn a_sound_is_turned_off_and_on() {
    let mut d = Desk::new(Unit::new());
    d.u.add(GUITAR, &samples::DRIVE);
    for on in [0, 0, 1] {
        d.ask(ty::BLOCK_SET, |w| {
            w.u8(GUITAR).u8(0).u8(on);
        })
        .unwrap();
        assert_eq!(d.u.app.preset.is_on((GUITAR, 0)), on == 1);
    }
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-257
fn trouble_reaches_the_editor() {
    let mut d = Desk::new(Unit::new());
    d.u.add(GUITAR, &samples::DRIVE);
    d.events();
    d.u.wait(10);
    let slot = d.u.app.engine.now.route.nodes((GUITAR, 0)).unwrap().slots[0];
    d.u.fault((slot.0, slot.1), 1);
    let (t, flags, p) = d.next().unwrap();
    assert_eq!((t, flags), (ty::TROUBLE, ohep::FLAG_EVENT));
    let text = &b"\x01\0\0\x23\0Green Drive took too long: bypassed"[..];
    assert_eq!(p, text);
    assert!(d.events().is_empty(), "each is told once");
}

#[test]
// TRLC-LINKS: REQ-FW-012
fn meters_come_as_often_as_asked() {
    let mut d = Desk::new(Unit::new());
    d.u.add(GUITAR, &samples::GATE);
    d.u.app.open(Page::Home);
    d.events();
    d.u.wait(10);
    let slot = d.u.app.engine.now.route.nodes((GUITAR, 0)).unwrap().slots[0];
    let half = 0.5f32.to_bits();
    let r = [slot.1, 1, half, half, half, half];
    d.u.app.report(slot.0, (msg::NODE_METERS, &r));
    d.ask(ty::METER_SUBSCRIBE, |w| {
        w.u16(10);
    })
    .unwrap();
    assert!(d.events().is_empty(), "not before 50 ms");
    d.u.app.tick(d.u.app.now + 50_000);
    let (t, _, p) = d.next().unwrap();
    assert_eq!((t, p.len()), (ty::METER, 8 + 2 + 7));
    assert_eq!(p[8..13], [1, 0, GUITAR, 0, 0]);
    assert!(d.events().is_empty());
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-357
fn while_the_backup_is_put_back_a_client_is_told_to_try_again() {
    use ohfw_store::kept::Kept;
    use ohfw_store::{slots::SECTORS, RamDev};
    let store = Kept::open([(); 3].map(|()| RamDev::new(SECTORS, 0))).unwrap();
    let mut d = Desk::new(Unit::new());
    d.u.app = App::new(Box::new(store), 0);
    d.u.app.copy_store(false);
    d.u.wait(20_000);
    d.ed.connected(&d.u.app);
    let json = crate::pjson::to_json(&Preset::empty("Mine"));
    let asked = |d: &mut Desk| {
        let put = d.ask(ty::PRESET_PUT, |w| {
            w.u16(4).str(&json);
        });
        let delete = d.ask(ty::PRESET_DELETE, |w| {
            w.u16(0);
        });
        [put, delete].map(|a| a.err())
    };
    d.u.app.copy_store(true);
    let text = "The unit is putting its backup back. Try again in a few seconds.";
    let busy = Some((err::BUSY, String::from(text)));
    assert_eq!(asked(&mut d), [busy.clone(), busy]);
    d.u.wait(20_000);
    assert_eq!(d.events(), [ty::LIBRARY_CHANGED]);
    assert_eq!(asked(&mut d), [None, None]);
    assert_eq!(d.events().len(), 0, "the client knows of its own changes");
    d.u.app.save_preset(6);
    assert_eq!(d.events(), [ty::LIBRARY_CHANGED]);
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-091
fn a_number_without_a_place_changes_nothing() {
    let mut d = Desk::new(Unit::new());
    let mine = Preset::empty("Mine");
    let json = crate::pjson::to_json(&mine);
    assert!(d.u.app.store_preset(5, &mine));
    let all = |d: &mut Desk| -> Vec<Option<Preset>> {
        (0..crate::app::PRESETS)
            .map(|i| d.u.app.preset_at(i))
            .collect()
    };
    let (before, songs) = (all(&mut d), d.u.app.songs.len());
    for n in crate::app::PRESETS..=u16::MAX {
        assert!(
            !d.u.app.store_preset(n, &mine) && !d.u.app.delete_preset(n),
            "{n}"
        );
        assert!(d.u.app.preset_at(n).is_none(), "{n}");
    }
    for n in [128, 129, 160, 161, 32_768, 65_534, 65_535] {
        let put = d.ask(ty::PRESET_PUT, |w| {
            w.u16(n).str(&json);
        });
        let others = [ty::PRESET_DELETE, ty::PRESET_SELECT].map(|t| {
            d.ask(t, |w| {
                w.u16(n);
            })
        });
        let refused = |a: &Result<Vec<u8>, (u16, String)>| matches!(a, Err((err::NO_SUCH_ITEM, _)));
        assert!(refused(&put) && others.iter().all(refused), "{n}");
    }
    assert!(all(&mut d) == before);
    assert_eq!(d.u.app.songs.len(), songs);
}

/// Memory that takes no write as long as it is told so.
#[derive(Clone, Debug)]
struct Stuck(ohfw_store::RamDev, alloc::rc::Rc<core::cell::Cell<bool>>);

impl ohfw_store::BlockDev for Stuck {
    // TRLC-LINKS: REQ-FW-094
    fn sectors(&self) -> u32 {
        self.0.sectors()
    }
    // TRLC-LINKS: REQ-FW-094
    fn read(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), ohfw_store::Error> {
        self.0.read(lba, buf)
    }
    // TRLC-LINKS: REQ-FW-094
    fn write(&mut self, lba: u32, buf: &[u8]) -> Result<(), ohfw_store::Error> {
        if self.1.get() {
            return Err(ohfw_store::Error::Io);
        }
        self.0.write(lba, buf)
    }
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-094
fn a_computer_hears_done_only_when_the_memory_has_it() {
    use ohfw_store::{kept::Kept, slots::SECTORS, RamDev};
    let is_stuck = alloc::rc::Rc::new(core::cell::Cell::new(false));
    let area = || Stuck(RamDev::new(SECTORS, 0), is_stuck.clone());
    let store = Kept::open([(); 3].map(|()| area())).unwrap();
    let mut d = Desk::new(Unit::new());
    d.u.app = App::new(Box::new(store), 0);
    d.u.wait(100);
    let json = crate::pjson::to_json(&Preset::empty("Mine"));
    let put = |d: &mut Desk| {
        d.ask(ty::PRESET_PUT, |w| {
            w.u16(4).str(&json);
        })
    };
    let delete = |d: &mut Desk| {
        d.ask(ty::PRESET_DELETE, |w| {
            w.u16(4);
        })
    };
    for ask in [&put as &dyn Fn(&mut Desk) -> _, &delete] {
        assert!(ask(&mut d).is_ok() && d.u.app.is_saved() == Some(true));
    }
    is_stuck.set(true);
    let refused = put(&mut d).unwrap_err();
    assert!(refused
        .1
        .starts_with("The memory of the unit refuses the change."));
    // the next one is not even taken
    assert_eq!(put(&mut d).unwrap_err().1, "Save failed");
    is_stuck.set(false);
    d.u.wait(100);
    assert!(put(&mut d).is_ok());
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-492
fn a_client_hears_that_a_preset_cannot_be_read() {
    let mut d = Desk::new(Unit::new());
    let mut store = crate::app::RamPersist::default();
    store.0.insert(8, b"of next year".to_vec());
    d.u.app = App::new(Box::new(store), 0);
    d.ed.connected(&d.u.app);
    let mut answer = |n: u16| {
        let a = d.ask(ty::PRESET_GET, |w| {
            w.u16(n);
        });
        a.err().unwrap().1
    };
    let why = "This preset is damaged, or of another version of the firmware";
    assert_eq!(answer(7), why);
    assert_eq!([8, 500].map(answer), ["This place is empty"; 2]);
}

/// Preset 5 with a gate is in use and stored; the computer stores another one, with a drive, in its place.
// TRLC-LINKS: REQ-FW-457
fn stored_from_the_computer(edit: impl FnOnce(&mut Unit)) -> (Desk, String) {
    let mut d = Desk::new(Unit::new());
    d.u.app.load_preset(5);
    d.u.add(GUITAR, &samples::GATE);
    d.u.app.save_preset(5);
    d.u.wait(100);
    edit(&mut d.u);
    let id = Some(d.id_of(samples::DRIVE.name));
    let text = json(&[(&module_of(&d, samples::DRIVE.name), id)]);
    let a = d.ask(ty::PRESET_PUT, |w| {
        w.u16(5).str(&text);
    });
    assert!(a.is_ok());
    d.u.wait(500);
    (d, text)
}

#[test]
// TRLC-LINKS: REQ-FW-457
fn a_preset_stored_in_the_place_in_use_plays_and_outlasts_a_save() {
    let (mut d, _) = stored_from_the_computer(|_| {});
    assert_eq!(d.u.sounds()[0], [samples::DRIVE.name]);
    assert!(!d.u.app.dirty);
    d.u.app.save_preset(5);
    let kept = d.u.app.preset_at(5).unwrap();
    assert_eq!(kept.items(), d.u.app.preset.items());
}

#[test]
// TRLC-LINKS: REQ-FW-457
fn what_was_changed_on_the_unit_is_not_lost_when_the_computer_stores() {
    let (d, _) = stored_from_the_computer(|u| u.app.turn_tempo(77.0));
    assert_eq!(d.u.sounds()[0], [samples::GATE.name]);
    assert!(d.u.app.dirty && d.u.message().contains("SAVE replaces"));
}

#[test]
// TRLC-LINKS: REQ-FW-457, REQ-FW-090
fn what_plays_and_is_stored_from_the_computer_is_not_edited_any_more() {
    let (mut d, text) = stored_from_the_computer(|_| {});
    live(&mut d, &text).unwrap();
    d.u.wait(500);
    assert!(d.u.app.dirty);
    let sent = d.ask(ty::PRESET_PUT, |w| {
        w.u16(5).str(&text);
    });
    assert!(sent.is_ok() && !d.u.app.dirty);
    let sent = d.u.wait(100).concat();
    assert!(!sent
        .iter()
        .any(|m| m.op == crate::engine::wire::op::GRAPH_BEGIN));
}

#[test]
// TRLC-LINKS: REQ-FW-457, REQ-FW-090
fn a_preset_whose_place_is_freed_is_no_longer_stored() {
    let (mut d, _) = stored_from_the_computer(|_| {});
    d.ask(ty::PRESET_DELETE, |w| {
        w.u16(5);
    })
    .unwrap();
    assert!(d.u.app.dirty);
}
