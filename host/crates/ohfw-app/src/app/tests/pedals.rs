// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! What each target of a pedal gets at heel, middle and toe.
use super::*;

const DRIVE: At = (GUITAR, 0);

/// The value that each move of pedal `n` to a place of `at` sent, as `read` finds it.
// TRLC-LINKS: REQ-FW-065
fn moved(
    u: &mut Unit,
    (n, at): (usize, &[f32]),
    read: impl Fn(&DspMsg) -> Option<f32>,
) -> Vec<f32> {
    let mut values = Vec::new();
    for pos in at {
        u.app.pedal(n, *pos);
        let sent = u.wait(10).concat();
        values.push(sent.iter().rev().find_map(&read).unwrap());
    }
    values
}

/// The value of parameter `i` in a message that sets it.
// TRLC-LINKS: REQ-FW-065
fn param(m: &DspMsg, i: u32) -> Option<f32> {
    let is_it = m.op == op::PARAM_SET && m.operands[1] == i;
    is_it.then(|| f32::from_bits(m.operands[2]))
}

/// A unit whose two pedals move `target`, over the whole scale and turned round over half of it.
// TRLC-LINKS: REQ-FW-065
fn unit(target: PedalTarget) -> Unit {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.add(KEYS, &samples::PIANO);
    u.wait(500);
    let back = Pedal {
        target,
        heel: 1.0,
        toe: 0.5,
    };
    u.app.preset.pedals = [
        Pedal {
            heel: 0.0,
            toe: 1.0,
            ..back
        },
        back,
    ];
    u
}

#[test]
// TRLC-LINKS: REQ-FW-065
fn a_pedal_moves_a_control_over_its_part_of_the_scale() {
    let mut u = unit(PedalTarget::Param(DRIVE, 0));
    let c = u.app.open_at(DRIVE).unwrap().ui.pages[0].items[0].clone();
    let read = |m: &DspMsg| param(m, c.p as u32);
    let all = moved(&mut u, (0, &[1.0, 0.5, 0.0]), read);
    assert_eq!(all, [1.0, 0.5, 0.0].map(|x| c.at(x)));
    let back = moved(&mut u, (1, &[1.0, 0.0]), read);
    assert_eq!(back, [0.5, 1.0].map(|x| c.at(x)));
}

#[test]
// TRLC-LINKS: REQ-FW-065, REQ-FW-004
fn a_volume_pedal_stays_below_the_level_of_the_mixer() {
    let mut u = unit(PedalTarget::Level(GUITAR));
    u.app.preset.mixer[GUITAR as usize].level_db = -9.0;
    let level = moved(&mut u, (0, &[1.0, 0.5, 0.0]), |m| param(m, 0));
    let want = [-9.0, -15.02, -69.0];
    let is_near = |(a, b): (&f32, &f32)| (a - b).abs() < 0.01;
    assert!(level.iter().zip(&want).all(is_near), "{level:?}");
}

#[test]
// TRLC-LINKS: REQ-FW-065, REQ-FW-002
fn a_pedal_is_the_mod_wheel_of_the_keys() {
    let mut u = unit(PedalTarget::KeysMod);
    let wheel = |m: &DspMsg| {
        let is_it = m.op == op::CONTROL && m.operands[1..3] == [KEYS as u32, 1];
        is_it.then(|| f32::from_bits(m.operands[3]))
    };
    assert_eq!(moved(&mut u, (0, &[1.0, 0.5, 0.0]), wheel), [1.0, 0.5, 0.0]);
}

#[test]
// TRLC-LINKS: REQ-FW-065
fn a_pedal_without_a_target_does_nothing() {
    let mut u = unit(PedalTarget::None);
    u.app.pedal(0, 1.0);
    assert_eq!(count(&u.wait(10), op::PARAM_SET), 0);
    assert_eq!(count(&u.wait(10), op::CONTROL), 0);
}
