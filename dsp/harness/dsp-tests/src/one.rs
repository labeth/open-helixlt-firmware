// ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
//! A value that one test at a time uses. A test that asks for it twice, or for two such values in the wrong order,
//! or keeps it too long, fails with its name and place instead of waiting without an end.

use std::cell::RefCell;
use std::io::Write;
use std::ops::{Deref, DerefMut};
use std::panic::Location;
use std::path::PathBuf;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// Processor time that a test may take while it keeps the value: several times what the longest one takes.
const LIMIT: Duration = Duration::from_secs(300);
/// A test that waits for something takes no processor time: it ends after so many limits by the clock. A busy
/// computer gives a test that works far more than one part in so many.
const WAITS: u32 = 10;

/// The order in which a test that needs several values asks for them. Two tests with different orders could each
/// hold what the other one waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Turn {
    Simulator,
    Host,
}

thread_local! {
    /// What the test of this thread holds.
    static HOLDS: RefCell<Vec<Turn>> = const { RefCell::new(Vec::new()) };
}

#[derive(Debug)]
pub struct One<T> {
    value: Mutex<T>,
    turn: Turn,
}

/// The value while a test uses it; the next one gets it when this is dropped.
#[derive(Debug)]
pub struct Held<'a, T> {
    value: MutexGuard<'a, T>,
    turn: Turn,
    _in_use: Sender<()>,
}

impl<T> One<T> {
    // TRLC-LINKS: REQ-FW-001
    pub const fn new(turn: Turn, value: T) -> One<T> {
        One {
            value: Mutex::new(value),
            turn,
        }
    }

    /// Waits until no other test uses the value.
    // TRLC-LINKS: REQ-FW-001
    #[track_caller]
    pub fn take(&self) -> Held<'_, T> {
        self.take_for(LIMIT)
    }

    /// As [`One::take`], with a time limit of its own.
    // TRLC-LINKS: REQ-FW-001
    #[track_caller]
    pub fn take_for(&self, limit: Duration) -> Held<'_, T> {
        let turn = self.turn;
        let last = HOLDS.with_borrow(|h| h.iter().max().copied());
        assert!(
            last != Some(turn),
            "this test already holds what it asks for: it would wait for itself"
        );
        assert!(
            last < Some(turn),
            "this test asks for {turn:?} while it holds {last:?}: another one could wait for it the other way round"
        );
        let value = held(&self.value);
        HOLDS.with_borrow_mut(|h| h.push(turn));
        Held {
            value,
            turn,
            _in_use: watch(limit, Location::caller()),
        }
    }
}

/// A test that failed leaves a usable value: each user sets it up anew.
// TRLC-LINKS: REQ-FW-001
fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The processor time that the thread of this file (/proc/PID/task/TID/schedstat) has had; none where the system
/// does not tell.
// TRLC-LINKS: REQ-FW-001
fn worked(thread: &Option<PathBuf>) -> Option<Duration> {
    let text = std::fs::read_to_string(thread.as_ref()?).ok()?;
    let nanoseconds = text.split_whitespace().next()?.parse().ok()?;
    Some(Duration::from_nanos(nanoseconds))
}

/// Ends the test program when the result is not dropped within the limit: no thread can be stopped from
/// outside, so the other tests of the program end with it. (With one thread for all tests the name is `main`;
/// the place where the test asked for the value says which one it is.)
// TRLC-LINKS: REQ-FW-001
fn watch(limit: Duration, place: &'static Location<'static>) -> Sender<()> {
    let (in_use, done) = channel();
    let test = thread::current().name().unwrap_or("a test").to_owned();
    let of_test = std::fs::canonicalize("/proc/thread-self/schedstat").ok();
    let (before, start) = (worked(&of_test), Instant::now());
    thread::spawn(move || {
        while done.recv_timeout(limit / 10) == Err(RecvTimeoutError::Timeout) {
            let worked = worked(&of_test).zip(before).map(|(now, then)| now - then);
            let waited = start.elapsed();
            let after = match worked {
                Some(time) if time > limit => format!("{limit:?} of work"),
                _ if waited > limit * WAITS => format!("{:?}", limit * WAITS),
                _ => continue,
            };
            // not eprintln, whose text the test runner keeps for itself
            let _ = writeln!(
                std::io::stderr(),
                "{test} FAILED: no end after {after}, {place}"
            );
            std::process::exit(101);
        }
    });
    in_use
}

impl<T> Deref for Held<'_, T> {
    type Target = T;
    // TRLC-LINKS: REQ-FW-001
    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T> DerefMut for Held<'_, T> {
    // TRLC-LINKS: REQ-FW-001
    fn deref_mut(&mut self) -> &mut T {
        &mut self.value
    }
}

impl<T> Drop for Held<'_, T> {
    // TRLC-LINKS: REQ-FW-001
    fn drop(&mut self) {
        HOLDS.with_borrow_mut(|h| h.retain(|t| *t != self.turn));
    }
}
