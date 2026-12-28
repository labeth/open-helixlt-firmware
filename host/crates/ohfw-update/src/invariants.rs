// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The §7.8 device contract as checkable invariants over a [`RamStore`]'s write log and
//! contents (used by the tests after every request and after a power cut at every write).
use crate::startup::{self, Mode};
use crate::store::{Header, PartStore, Partition, RamStore, WriteRec, SECTOR};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// I1 header last: per record, the header is zeroed (open) before any data, and a non-zero
/// header (commit) is the last write of that record until its next open.
// TRLC-LINKS: REQ-FW-042
pub fn header_last(s: &RamStore) -> Result<(), String> {
    for p in &s.parts {
        let mut open = false;
        for w in s.writes.iter().filter(|w| w.record == p.record) {
            open = header_step(open, w)?;
        }
    }
    Ok(())
}

/// One write of a record under I1: whether the record is open after it.
// TRLC-LINKS: REQ-FW-042
fn header_step(open: bool, w: &WriteRec) -> Result<bool, String> {
    match w.header {
        Some(v) if v == [0; 16] => Ok(true),
        Some(_) if !open => Err(format!(
            "record {}: header written without an open",
            w.record
        )),
        Some(_) => Ok(false),
        None if !open => Err(format!(
            "record {}: data written at {:#x} outside an open partition",
            w.record, w.at
        )),
        None => Ok(true),
    }
}

/// I2 twin rule: from the moment a host header is valid (in `start`, the store before the update,
/// or by a repair), one of the two is valid after every write.
// TRLC-LINKS: REQ-FW-043
pub fn twin_rule(start: &RamStore, end: &RamStore) -> Result<(), String> {
    let p = [
        start.partition(0).ok_or("no record 0")?,
        start.partition(1).ok_or("no record 1")?,
    ];
    let mut h = [header_bytes(start, 0), header_bytes(start, 1)];
    let mut had_valid = !both_invalid(&h, &p);
    for w in &end.writes {
        let (Some(v), Some(slot)) = (w.header, h.get_mut(w.record as usize)) else {
            continue;
        };
        *slot = v;
        let valid = !both_invalid(&h, &p);
        if had_valid && !valid {
            return Err(format!(
                "both host headers invalid after the write at {:#x}",
                w.at
            ));
        }
        had_valid |= valid;
    }
    Ok(())
}

// TRLC-LINKS: REQ-FW-043
fn both_invalid(h: &[[u8; 16]; 2], p: &[Partition; 2]) -> bool {
    let valid = |i: usize| Header::parse(&h[i]).valid_for(&p[i]);
    !valid(0) && !valid(1)
}

// TRLC-LINKS: REQ-FW-043
fn header_bytes(s: &RamStore, rec: u32) -> [u8; 16] {
    let p = s.partition(rec).unwrap();
    let mut h = [0u8; 16];
    h.copy_from_slice(s.peek(p.header_lba * SECTOR, 16));
    h
}

/// I3 nothing outside: every write lies within its partition's header sector and data area.
// TRLC-LINKS: REQ-FW-044
pub fn inside(s: &RamStore) -> Result<(), String> {
    for w in &s.writes {
        let p = s.partition(w.record).ok_or("write to an unknown record")?;
        let lo = p.header_lba * SECTOR;
        let hi = (p.data_lba() + p.capacity) * SECTOR;
        if w.at < lo || w.at + w.len as u64 > hi {
            return Err(format!(
                "record {}: write {:#x}+{} outside",
                w.record, w.at, w.len
            ));
        }
    }
    Ok(())
}

/// I4 next start: a normal start only with every partition equal to the package's content
/// (`expected[rec]` = the record's stored bytes from its header sector on); otherwise update
/// mode. Returns the mode.
// TRLC-LINKS: REQ-FW-045
pub fn next_start(
    s: &mut RamStore,
    expected_old: &[Vec<u8>],
    expected_new: &[Vec<u8>],
) -> Result<Mode, String> {
    let m = startup::mode(s, false);
    if m == Mode::Normal {
        one_side(s, expected_old, expected_new)?;
    }
    Ok(m)
}

/// At a normal start (all valid with equal versions) each partition must be completely old or
/// completely new, and all of them the same one.
// TRLC-LINKS: REQ-FW-045
fn one_side(
    s: &RamStore,
    expected_old: &[Vec<u8>],
    expected_new: &[Vec<u8>],
) -> Result<(), String> {
    let mut which = None;
    for rec in 0..16u32 {
        let p = s.partition(rec).unwrap();
        let got_old = matches_record(s, &p, &expected_old[rec as usize]);
        let got_new = matches_record(s, &p, &expected_new[rec as usize]);
        let this = record_side(rec, got_new, got_old)?;
        if *which.get_or_insert(this) != this {
            return Err(format!(
                "normal start with a mix of old and new (record {rec})"
            ));
        }
    }
    Ok(())
}

/// New (true) or old (false) content of record `rec`; an error if neither.
// TRLC-LINKS: REQ-FW-045
fn record_side(rec: u32, got_new: bool, got_old: bool) -> Result<bool, String> {
    if got_new {
        Ok(true)
    } else if got_old {
        Ok(false)
    } else {
        Err(format!(
            "normal start with record {rec} neither old nor new"
        ))
    }
}

// TRLC-LINKS: REQ-FW-045
fn matches_record(s: &RamStore, p: &Partition, rec: &[u8]) -> bool {
    s.peek(p.header_lba * SECTOR, rec.len()) == rec
}
