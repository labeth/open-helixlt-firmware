// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
use super::*;
use crate::midi::VelocityCurve;
use crate::preset::tests::{block, preset};
use crate::preset::*;
use alloc::string::ToString;
use alloc::vec::Vec;
use soundpack::json::Json;

/// A preset with something in every field.
// TRLC-LINKS: REQ-FW-012
fn rich() -> Preset {
    let mut p = preset();
    p.snapshot = 1;
    p.set_value((0, 1), 2, 0.25);
    p.parts[0][3].data.push(Data {
        param: 1,
        item: [7; 16],
        name: "Bright \"2x12\"".into(),
    });
    p.source = SourceRoute {
        plays: Some(KEYS),
        channel: 3,
    };
    p.pedals[0] = Pedal {
        target: PedalTarget::Param((1, 1), 2),
        heel: 1.0,
        toe: 0.25,
    };
    p.pedals[1].target = PedalTarget::Level(2);
    p.keys.velocity = VelocityCurve::Fixed(99);
    p.keys.octave = -2;
    p.drums.notes[7] = 56;
    p.drums.chain = alloc::vec![1, 0];
    p.mixer[2] = Strip {
        level_db: -3.5,
        pan: 0.5,
        mute: true,
    };
    p
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-255
fn a_preset_comes_back() {
    let p = rich();
    assert_eq!(from_json(&to_json(&p)), Ok(p));
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-060
fn every_footswitch_function_comes_back() {
    let mut p = preset();
    p.fs = [
        FsFunc::None,
        FsFunc::Block((0, 1)),
        FsFunc::Hold((1, 1), 2),
        FsFunc::Snapshot(7),
        FsFunc::Looper(LooperCmd::Reverse),
        cc(80, 127, 1),
        FsFunc::Tap,
        FsFunc::Tuner,
        FsFunc::PresetUp,
        FsFunc::PresetDown,
        FsFunc::ExtAmp(3),
        FsFunc::Play,
    ];
    p.pedals[0].target = PedalTarget::KeysMod;
    assert_eq!(from_json(&to_json(&p)), Ok(p));
}

// TRLC-LINKS: REQ-FW-060
fn cc(cc: u8, on: u8, off: u8) -> FsFunc {
    FsFunc::Cc { cc, on, off }
}

#[test]
// TRLC-LINKS: REQ-FW-012
fn a_short_preset_takes_the_first_values() {
    let text = r#"{"v":1,"parts":{"guitar":{"blocks":[
        {"module":"org.a.b","version":"1.2.0","values":[1,null]},
        {"module":"org.a.c","version":"2.0.0","on":false}]}}}"#;
    let p = from_json(text).unwrap();
    let b = &p.parts[0][0];
    assert_eq!((b.module.id, b.module.version), ([0; 16], [1, 2, 0]));
    assert!(b.on && b.values[1].is_nan());
    assert_eq!(p.snapshots[7].on, [0b01, 0, 0]);
    assert_eq!((p.fs[1], &p.name[..]), (FsFunc::Block((0, 1)), "Untitled"));
}

#[test]
// TRLC-LINKS: REQ-FW-012
fn wild_values_are_brought_into_range() {
    let text = r#"{"v":1,"name":"A\u0001very long name that does not fit the screen","tempo":1e9,
        "snapshot":-4,"parts":{"keys":{"octave":99,"bend":0,
        "velocity":0}},"footswitches":[{"do":"cc","cc":900},{"do":"dance"},{"do":"block"}],
        "midi_source":{"plays":"guitar","channel":99}}"#;
    let p = from_json(text).unwrap();
    assert_eq!((p.name.len(), p.tempo, p.snapshot), (NAME_MAX, 300.0, 0));
    assert_eq!(
        p.keys,
        Keys {
            octave: 3,
            velocity: VelocityCurve::Fixed(1),
            bend: 1,
        }
    );
    assert_eq!(p.fs[..3], [cc(127, 0, 0), FsFunc::None, FsFunc::None]);
    assert_eq!((p.source.plays, p.source.channel), (None, 16));
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-003, REQ-FW-004
fn wild_patterns_are_brought_into_range() {
    let text = r#"{"v":1,"parts":{"drums":{"level":1e300,"pan":-7,"swing":900,"chain":[9,1,-1],"notes":[400],
        "patterns":[{"steps":99,"lanes":[[500,-3],7,[]]},{}]}}}"#;
    let p = from_json(text).unwrap();
    assert_eq!((p.mixer[2].level_db, p.mixer[2].pan), (12.0, -1.0));
    let d = p.drums;
    assert_eq!((d.swing, &d.chain[..]), (75, &[1][..]));
    assert_eq!((d.patterns.len(), d.patterns[0].len), (2, 32));
    assert_eq!(d.patterns[0].vel[0][..2], [127, 0]);
    assert_eq!(d.notes[..2], [127, LANE_NOTES[1]]);
}

#[test]
// TRLC-LINKS: REQ-FW-012
fn what_is_no_preset_is_refused() {
    let bad = |t: &str| from_json(t).unwrap_err().0;
    assert_eq!(bad("{"), "This is not JSON");
    assert_eq!(bad("[]"), "This is not a preset");
    assert_eq!(bad(r#"{"v":2,"parts":{}}"#), "This is not a preset");
    let nameless = r#"{"v":1,"parts":{"keys":{"blocks":[{"version":"1.0.0"}]}}}"#;
    assert_eq!(bad(nameless), "A sound of the preset has no name");
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-011
fn a_preset_with_too_much_is_cut() {
    let mut p = preset();
    p.parts[0] = (0..16).map(|i| block(i, 3)).collect();
    let back = from_json(&to_json(&p)).unwrap();
    assert_eq!(back.parts[0].len(), MAX_BLOCKS[0]);
}

/// Every snapshot sets the 12 controls of the guitar blocks, and `more` one of the keys part's.
// TRLC-LINKS: REQ-FW-466
fn all_different(more: bool) -> Preset {
    let mut p = preset();
    for (n, s) in (0u8..).zip(&mut p.snapshots) {
        let all = (0..12u8).map(|i| ParamValue {
            at: (0, i / 3),
            param: i % 3,
            value: (n * 16 + i) as f32,
        });
        s.values = all.collect();
    }
    let value = ParamValue {
        at: (1, 0),
        param: 0,
        value: 1.0,
    };
    p.snapshots[7].values.extend(more.then_some(value));
    p
}

#[test]
// TRLC-LINKS: REQ-FW-466
fn more_snapshot_values_than_the_unit_keeps_are_refused() {
    let full = all_different(false);
    assert_eq!(full.snapshot_values(), MAX_SNAP_VALUES);
    assert_eq!(from_json(&to_json(&full)), Ok(full));
    let text = to_json(&all_different(true));
    let why = Bad("The snapshots change more than 96 values");
    assert_eq!(from_json(&text), Err(why));
}

#[test]
// TRLC-LINKS: REQ-FW-466, REQ-FW-255
fn a_snapshot_sets_a_value_that_the_block_leaves_out() {
    let text = r#"{"v":1,"parts":{"guitar":{"blocks":[{"module":"org.a.b","values":[1]}]}},
        "snapshots":[{"values":[["guitar",0,3,5],["guitar",0,200,5]]}]}"#;
    let p = from_json(text).unwrap();
    assert_eq!(p.value((0, 0), 3), 5.0);
    assert_eq!(p.parts[0][0].values.len(), 4);
    assert_eq!(p.snapshots[0].values.len(), 1);
}

#[test]
// TRLC-LINKS: REQ-FW-466, REQ-FW-011
fn values_of_controls_that_are_not_there_do_not_count() {
    let mut p = all_different(false);
    let gone = ParamValue {
        at: (2, 4),
        param: 0,
        value: 1.0,
    };
    p.snapshots[0].values.insert(0, gone);
    assert_eq!(from_json(&to_json(&p)), Ok(all_different(false)));
}

/// The presets with every function, which the studio's tests read too.
const EVERY: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../../open-helixlt-sounds/protocol/every-function.json"
));

/// A number for each footswitch function and each pedal target. A new one does not compile here
/// before it has a number, and then the test wants it in the file.
// TRLC-LINKS: REQ-FW-012, REQ-FW-060, REQ-FW-065
fn numbers(p: &Preset) -> Vec<u32> {
    let plain = |f: &FsFunc| match f {
        FsFunc::Tap => 5,
        FsFunc::Tuner => 6,
        FsFunc::PresetUp => 7,
        FsFunc::PresetDown => 8,
        FsFunc::Play => 9,
        _ => 0,
    };
    let switch = |f: &FsFunc| match f {
        FsFunc::None
        | FsFunc::Tap
        | FsFunc::Tuner
        | FsFunc::PresetUp
        | FsFunc::PresetDown
        | FsFunc::Play => plain(f),
        FsFunc::Block(_) => 1,
        FsFunc::Hold(..) => 2,
        FsFunc::Snapshot(_) => 3,
        FsFunc::Cc { .. } => 4,
        FsFunc::ExtAmp(_) => 10,
        FsFunc::Looper(c) => 11 + *c as u32,
    };
    let pedal = |e: &Pedal| match e.target {
        PedalTarget::None => 100,
        PedalTarget::Param(..) => 101,
        PedalTarget::KeysMod => 102,
        PedalTarget::Level(_) => 103,
    };
    let switches = p.fs.iter().map(switch);
    switches.chain(p.pedals.iter().map(pedal)).collect()
}

/// Equal, whatever the order of the members.
// TRLC-LINKS: REQ-FW-012
fn is_same(a: &Json, b: &Json) -> bool {
    let within = |a: &Json, b: &Json| {
        let mut all = a.members().iter();
        all.all(|(k, v)| b.get(k).is_some_and(|w| is_same(v, w)))
    };
    match (a, b) {
        (Json::Obj(_), Json::Obj(_)) => within(a, b) && within(b, a),
        (Json::Arr(x), Json::Arr(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| is_same(a, b))
        }
        _ => a == b,
    }
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-060, REQ-FW-065
fn the_presets_for_the_studio_have_every_function() {
    let all = Json::parse(EVERY).unwrap();
    let mut seen = Vec::new();
    for j in all.items() {
        let p = from_json(&j.to_string()).unwrap();
        let back = Json::parse(&to_json(&p)).unwrap();
        assert!(is_same(&back, j), "{back}\nis not\n{j}");
        seen.extend(numbers(&p));
    }
    let want = (0..11 + LooperCmd::ALL.len() as u32).chain(100..104);
    let missing: Vec<u32> = want.filter(|n| !seen.contains(n)).collect();
    assert_eq!(missing, []);
}
