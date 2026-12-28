// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! What a computer does with the USB drive, in scenarios (`docs/host-testing.md` §3): a line
//! `TIME drive COMMAND ...` becomes the transfers of the Bulk-Only Transport. Data moves in sectors, as
//! a computer moves a file of that many bytes: the last sector is filled up with zeros.
use std::path::{Path, PathBuf};

const SECTOR: usize = 512;
const READ_10: u8 = 0x28;
const WRITE_10: u8 = 0x2A;

/// `bytes` bytes that differ between any two places of a buffer and between two seeds, then zeros up to
/// the end of the sector: old or shifted data does not pass for it.
// TRLC-LINKS: REQ-FW-469
fn content(bytes: usize, seed: u32) -> Vec<u8> {
    let word = |i: usize| {
        (i as u32 ^ seed << 20)
            .wrapping_mul(0x9E37_79B1)
            .to_le_bytes()
    };
    let mut v: Vec<u8> = (0..bytes.div_ceil(4)).flat_map(word).collect();
    v.truncate(bytes);
    v.resize(bytes.next_multiple_of(SECTOR), 0);
    v
}

/// The command block of a read or write of `bytes` bytes (whole sectors) at sector `lba`, as hex.
// TRLC-LINKS: REQ-FW-469
fn command_block(op: u8, lba: u32, bytes: usize) -> Option<String> {
    let sectors = u16::try_from(bytes / SECTOR).ok()?;
    let mut b = b"USBC\x01\0\0\0".to_vec();
    b.extend((bytes as u32).to_le_bytes());
    b.extend([if op == READ_10 { 0x80 } else { 0 }, 0, 10, op, 0]);
    b.extend(lba.to_be_bytes());
    b.push(0);
    b.extend(sectors.to_be_bytes());
    b.resize(31, 0);
    Some(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// The transfers of a command; its files start with `out`.
// TRLC-LINKS: REQ-FW-469, REQ-FW-471
fn transfers(f: &[&str], out: &Path) -> Option<Vec<String>> {
    let file = |name: &str| format!("{}-{name}", out.display());
    let fresh = |name: String| {
        let _ = std::fs::remove_file(&name);
        name
    };
    let status = |name: &str| {
        let csw = fresh(file(&format!("{name}.csw")));
        format!("usb bulk-in 0x81 13 {csw}\n")
    };
    let number = |s: &str| match s.strip_prefix("0x") {
        Some(h) => u32::from_str_radix(h, 16).ok(),
        None => s.parse().ok(),
    };
    Some(match f {
        // `cut` sends only the first `part` bytes of what the command announces
        ["write", lba, bytes, name] | ["cut", lba, bytes, name, _] => {
            let lba = number(lba)?;
            let data = content(number(bytes)? as usize, lba);
            let part = f
                .get(4)
                .map_or(Some(data.len()), |n| Some(number(n)? as usize))?;
            let sent = file(name);
            std::fs::write(&sent, data.get(..part)?).ok()?;
            let cbw = command_block(WRITE_10, lba, data.len())?;
            vec![
                format!("usb bulk-out 0x01 {cbw}\n"),
                format!("usb bulk-out 0x01 @{sent}\n"),
                status(name),
            ]
        }
        ["read", lba, bytes, name] => {
            let len = (number(bytes)? as usize).next_multiple_of(SECTOR);
            let cbw = command_block(READ_10, number(lba)?, len)?;
            vec![
                format!("usb bulk-out 0x01 {cbw}\n"),
                format!("usb bulk-in 0x81 {len} {}\n", fresh(file(name))),
                status(name),
            ]
        }
        // after a stall in the data phase (BOT §5.3.1): release the endpoint; a halted IN endpoint has
        // kept the status back
        ["release", "out"] => vec!["usb ctrl-out 0x02 1 0 0x01\n".into()],
        ["release", "in", name] => vec!["usb ctrl-out 0x02 1 0 0x81\n".into(), status(name)],
        ["reset"] => vec![
            "usb ctrl-out 0x21 0xff 0 0\n".into(),
            "usb ctrl-out 0x02 1 0 0x81\n".into(),
            "usb ctrl-out 0x02 1 0 0x01\n".into(),
        ],
        _ => return None,
    })
}

/// The script lines of a command, with `@T` for the time of the first one. An unknown command stays a
/// line that the simulator refuses.
// TRLC-LINKS: REQ-FW-469
pub fn lines(f: &[&str], out: PathBuf) -> String {
    match transfers(f, &out) {
        Some(all) => format!("@T {}", all.join("+0 ")),
        None => format!("@T drive {}\n", f.join(" ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // TRLC-LINKS: REQ-FW-469
    fn a_command_becomes_transfers() {
        let out = std::env::temp_dir().join("ohfw-xtask-drive");
        let write = lines(&["write", "0x100", "20481", "big"], out.clone());
        let sent = format!("{}-big", out.display());
        let l: Vec<&str> = write.lines().collect();
        let cbw = "55534243010000000052000000000a2a000000010000002900000000000000";
        assert_eq!(l[0], format!("@T usb bulk-out 0x01 {cbw}"));
        assert_eq!(l[1], format!("+0 usb bulk-out 0x01 @{sent}"));
        assert_eq!(l[2], format!("+0 usb bulk-in 0x81 13 {sent}.csw"));
        let data = std::fs::read(&sent).unwrap();
        assert_eq!(data.len(), 41 * SECTOR);
        assert!(data[20481..].iter().all(|b| *b == 0));
        let read = lines(&["read", "0x100", "20481", "back"], out.clone());
        assert!(read.contains("usb bulk-in 0x81 20992 "));
        assert_eq!(lines(&["eat", "1"], out), "@T drive eat 1\n");
    }

    #[test]
    // TRLC-LINKS: REQ-FW-469
    fn no_piece_of_the_content_passes_for_another() {
        let all = content(1 << 20, 1);
        let mut pieces: Vec<&[u8]> = all.chunks(SECTOR).collect();
        pieces.sort_unstable();
        pieces.dedup();
        assert_eq!(pieces.len(), 2048);
        assert_ne!(content(512, 1), content(512, 2));
    }
}
