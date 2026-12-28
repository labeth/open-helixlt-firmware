// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The content of a file, by the sectors that hold it.
use crate::{BlockDev, Error, SECTOR};
use alloc::vec::Vec;

/// Sectors of the volume one after the other: the first and how many.
pub type Run = (u32, u32);

/// Add the sectors after `runs`; the last run becomes longer when they follow it.
// TRLC-LINKS: REQ-FW-250
pub(super) fn add_run(runs: &mut Vec<Run>, new: Run) {
    match runs.last_mut() {
        Some(last) if last.0 + last.1 == new.0 => last.1 += new.1,
        _ => runs.push(new),
    }
}

/// Bytes that `runs` hold.
// TRLC-LINKS: REQ-FW-250
pub fn bytes_of(runs: &[Run]) -> u64 {
    runs.iter().map(|r| r.1 as u64 * SECTOR as u64).sum()
}

/// Volume sector and following sectors in its run for sector `n` of a file.
// TRLC-LINKS: REQ-FW-250
fn sector(runs: &[Run], mut n: u32) -> Result<Run, Error> {
    for &(first, len) in runs {
        if n < len {
            return Ok((first + n, len - n));
        }
        n -= len;
    }
    Err(Error::Range)
}

/// Read `buf.len()` bytes from byte `at` of a file.
// TRLC-LINKS: REQ-FW-250
pub fn read_at<D: BlockDev>(
    dev: &mut D,
    (runs, at): (&[Run], u32),
    buf: &mut [u8],
) -> Result<(), Error> {
    let mut done = 0;
    while done < buf.len() {
        let pos = at as usize + done;
        let place = sector(runs, (pos / SECTOR) as u32)?;
        done += read_some(dev, (place, pos % SECTOR), &mut buf[done..])?;
    }
    Ok(())
}

/// Read as much as goes in one access, from byte `skip` of the sector: whole sectors straight
/// into `buf`, a part of one through a sector in memory.
// TRLC-LINKS: REQ-FW-250
fn read_some<D: BlockDev>(
    dev: &mut D,
    ((lba, len), skip): (Run, usize),
    buf: &mut [u8],
) -> Result<usize, Error> {
    let whole = (buf.len() / SECTOR).min(len as usize) * SECTOR;
    if skip == 0 && whole > 0 {
        dev.read(lba, &mut buf[..whole])?;
        return Ok(whole);
    }
    let mut b = [0u8; SECTOR];
    dev.read(lba, &mut b)?;
    let n = buf.len().min(SECTOR - skip);
    buf[..n].copy_from_slice(&b[skip..skip + n]);
    Ok(n)
}

/// Write `data` at byte `at`, the start of a sector. The rest of the last sector becomes 0.
// TRLC-LINKS: REQ-FW-087
pub fn write_at<D: BlockDev>(
    dev: &mut D,
    (runs, at): (&[Run], u32),
    mut data: &[u8],
) -> Result<(), Error> {
    let mut n = at / SECTOR as u32;
    while !data.is_empty() {
        let (lba, len) = sector(runs, n)?;
        let whole = (data.len() / SECTOR).min(len as usize);
        let (now, rest) = data.split_at((whole.max(1) * SECTOR).min(data.len()));
        if whole > 0 {
            dev.write(lba, now)?;
        } else {
            let mut b = [0u8; SECTOR];
            b[..now.len()].copy_from_slice(now);
            dev.write(lba, &b)?;
        }
        n += whole.max(1) as u32;
        data = rest;
    }
    Ok(())
}
