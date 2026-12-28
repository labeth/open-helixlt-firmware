// ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
//! No test of the engine waits without an end.

use dsp_tests::one::{One, Turn};
use std::process::Command;
use std::time::{Duration, Instant};

/// A test that holds the value and asks for it again fails at once; the next test gets the value.
// TRLC-LINKS: REQ-FW-001
#[test]
fn a_second_request_of_the_same_test_fails_at_once() {
    static ONE: One<u32> = One::new(Turn::Host, 1);
    let twice = std::thread::spawn(|| {
        let mut first = ONE.take();
        *first = 2;
        *ONE.take()
    });
    let failed = twice.join().unwrap_err();
    let text = failed.downcast_ref::<&str>().unwrap();
    assert!(text.contains("wait for itself"), "{text}");
    assert_eq!(*ONE.take(), 2);
    assert_eq!(*ONE.take(), 2, "the one before gave it back");
}

/// The host's engine first and then the simulator fails at once and each time, not only when another test does it
/// the other way round at that moment. One after the other is no fault.
// TRLC-LINKS: REQ-FW-001
#[test]
fn a_test_asks_for_two_values_in_one_order() {
    static SIMULATOR: One<()> = One::new(Turn::Simulator, ());
    static HOST: One<()> = One::new(Turn::Host, ());
    let right = std::thread::spawn(|| {
        let both = (SIMULATOR.take(), HOST.take());
        drop(both);
        drop(HOST.take());
        drop(SIMULATOR.take());
    });
    right.join().unwrap();
    let wrong = std::thread::spawn(|| {
        let _host = HOST.take();
        drop(SIMULATOR.take());
    });
    let failed = wrong.join().unwrap_err();
    let text = failed.downcast_ref::<String>().unwrap();
    assert!(text.contains("the other way round"), "{text}");
}

/// Two tests that want the value at the same time get it one after the other.
// TRLC-LINKS: REQ-FW-001
#[test]
fn another_test_waits_for_its_turn() {
    static ONE: One<u32> = One::new(Turn::Host, 0);
    let add = || {
        for _ in 0..200 {
            let mut one = ONE.take();
            let before = *one;
            std::thread::yield_now();
            *one = before + 1;
        }
    };
    std::thread::scope(|s| {
        s.spawn(add);
        s.spawn(add);
    });
    assert_eq!(*ONE.take(), 400);
}

/// This program runs itself again with the test `name` alone, which then does `hang`; what it says at its end.
// TRLC-LINKS: REQ-FW-001
fn hung(name: &str, hang: fn(Instant)) -> String {
    static ONE: One<()> = One::new(Turn::Host, ());
    if std::env::var_os("DSP_TESTS_HANG").is_some() {
        let _one = ONE.take_for(Duration::from_millis(50));
        hang(Instant::now());
        return String::new();
    }
    let mut again = Command::new(std::env::current_exe().unwrap());
    let again = again
        .args(["--exact", name, "--test-threads=2"])
        .env("DSP_TESTS_HANG", "1");
    let out = again.output().unwrap();
    let text = String::from_utf8_lossy(&out.stderr).into_owned();
    assert_eq!(out.status.code(), Some(101), "{text}");
    let told = format!("{name} FAILED: no end after ");
    let end = text.split(&told).nth(1).unwrap_or_else(|| panic!("{text}"));
    assert!(end.contains("one.rs:"), "{text}");
    end.to_owned()
}

/// A test that works without an end stops its program as a failure that names it, by its processor time.
// TRLC-LINKS: REQ-FW-001
#[test]
fn a_test_that_works_on_and_on_fails_with_its_name() {
    let name = "a_test_that_works_on_and_on_fails_with_its_name";
    let end = hung(name, |start| while start.elapsed().as_secs() < 60 {});
    assert!(end.is_empty() || end.starts_with("50ms of work, "), "{end}");
}

/// So does one that only waits: ten times later, because waiting is also what a busy computer makes a test do.
// TRLC-LINKS: REQ-FW-001
#[test]
fn a_test_that_waits_without_an_end_fails_with_its_name() {
    let name = "a_test_that_waits_without_an_end_fails_with_its_name";
    let end = hung(name, |_| std::thread::sleep(Duration::from_secs(60)));
    assert!(end.is_empty() || end.starts_with("500ms, "), "{end}");
}

/// A test that waits longer than the limit, but not ten times as long, goes on.
// TRLC-LINKS: REQ-FW-001
#[test]
fn a_test_on_a_busy_computer_goes_on() {
    static ONE: One<()> = One::new(Turn::Host, ());
    let _one = ONE.take_for(Duration::from_millis(100));
    std::thread::sleep(Duration::from_millis(400));
}
