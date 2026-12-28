// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! What an area of the store is for (`docs/preset-format.md` §2): a record in its first sector, and the same
//! behind its blocks. It is written when all of the area is, and the highest number counts, so one sector
//! switches from an area to another.
use crate::slots::{put_word, word, MARK_COPY};
use crate::{BlockDev, Error, SECTOR};
use ohfw_proto::crc::crc32;

const MAGIC: [u8; 8] = *b"OHSTORE\0";
const LAYOUT_VERSION: u32 = 3;
/// Where the record and its copy are.
pub const PLACES: [u32; 2] = [0, MARK_COPY];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// What the unit plays from and saves to.
    Live,
    Backup,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    pub seq: u32,
    pub role: Role,
    /// Slots in use when it was written.
    pub slots: u16,
    /// Presets among them.
    pub presets: u16,
}

// TRLC-LINKS: REQ-FW-011, REQ-FW-358
fn encode(m: Mark) -> [u8; SECTOR] {
    let mut s = [0; SECTOR];
    s[..8].copy_from_slice(&MAGIC);
    let counts = [m.slots, m.presets].map(u32::from);
    let words = [LAYOUT_VERSION, m.seq, m.role as u32]
        .into_iter()
        .chain(counts);
    for (i, v) in (2..).zip(words) {
        put_word(&mut s, i, v);
    }
    let sum = crc32(&s[..508]);
    put_word(&mut s, 127, sum);
    s
}

/// What the first sector of an area says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    Nothing,
    Mark(Mark),
    /// Another version of this program uses the area: it is not ours to write to.
    Other,
}

// TRLC-LINKS: REQ-FW-011, REQ-FW-358, REQ-FW-491
fn decode(s: &[u8; SECTOR]) -> Said {
    if !s.starts_with(&MAGIC) || crc32(&s[..508]) != word(s, 127) {
        Said::Nothing
    } else if word(s, 2) != LAYOUT_VERSION {
        Said::Other
    } else {
        fields(s).map_or(Said::Nothing, Said::Mark)
    }
}

// TRLC-LINKS: REQ-FW-011, REQ-FW-358
fn fields(s: &[u8]) -> Option<Mark> {
    let roles = [Role::Live, Role::Backup];
    Some(Mark {
        seq: word(s, 3),
        role: *roles.get(word(s, 4) as usize)?,
        slots: word(s, 5) as u16,
        presets: word(s, 6) as u16,
    })
}

impl Mark {
    /// The record of an area. An error only when neither copy says anything and one cannot be read: then it
    /// is unknown what the area holds.
    // TRLC-LINKS: REQ-FW-011, REQ-FW-358, REQ-FW-491
    pub fn read(dev: &mut impl BlockDev) -> Result<Said, Error> {
        match PLACES.map(|lba| Self::read_at(dev, lba)) {
            [Ok(Said::Other), _] | [_, Ok(Said::Other)] => Ok(Said::Other),
            [Ok(Said::Mark(m)), _] | [_, Ok(Said::Mark(m))] => Ok(Said::Mark(m)),
            [Err(e), _] | [_, Err(e)] => Err(e),
            _ => Ok(Said::Nothing),
        }
    }

    // TRLC-LINKS: REQ-FW-011, REQ-FW-358
    pub fn read_at(dev: &mut impl BlockDev, lba: u32) -> Result<Said, Error> {
        let mut s = [0; SECTOR];
        dev.read(lba, &mut s).map(|()| decode(&s))
    }

    // TRLC-LINKS: REQ-FW-011, REQ-FW-358
    pub fn write(self, dev: &mut impl BlockDev, lba: u32) -> Result<(), Error> {
        dev.write(lba, &encode(self))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slots::SECTORS;
    use crate::RamDev;

    #[test]
    // TRLC-LINKS: REQ-FW-358
    fn a_record_that_is_cut_does_not_count() {
        let mark = Mark {
            seq: 0x0102_0304,
            role: Role::Backup,
            slots: 161,
            presets: 128,
        };
        let whole = encode(mark);
        for cut in 0..=SECTOR {
            let mut dev = RamDev::new(SECTORS, 0xFF);
            dev.data[..cut].copy_from_slice(&whole[..cut]);
            let read = Mark::read(&mut dev).unwrap();
            let want = if cut == SECTOR {
                Said::Mark(mark)
            } else {
                Said::Nothing
            };
            assert_eq!(read, want, "{cut}");
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-011
    fn a_whole_record_of_another_kind_or_layout_does_not_count() {
        let mark = Mark {
            seq: 1,
            role: Role::Live,
            slots: 0,
            presets: 0,
        };
        let backup = Mark {
            role: Role::Backup,
            ..mark
        };
        // a letter of the name, the layout, the role
        let cases = [
            (7, Said::Nothing),
            (8, Said::Other),
            (16, Said::Mark(backup)),
            (17, Said::Nothing),
        ];
        for (at, says) in cases {
            let mut s = encode(mark);
            s[at] ^= 1;
            let sum = crc32(&s[..508]);
            put_word(&mut s, 127, sum);
            assert_eq!(decode(&s), says, "{at}");
            // the first copy may be older
            let mut dev = RamDev::new(SECTORS, 0);
            mark.write(&mut dev, PLACES[0]).unwrap();
            dev.write(PLACES[1], &s).unwrap();
            let is_other = Mark::read(&mut dev) == Ok(Said::Other);
            assert_eq!(is_other, at == 8, "{at}");
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-358
    fn either_copy_is_enough() {
        for place in PLACES {
            let mut dev = RamDev::new(SECTORS, 0);
            let mark = Mark {
                seq: 7,
                role: Role::Live,
                slots: 3,
                presets: 2,
            };
            mark.write(&mut dev, place).unwrap();
            assert_eq!(Mark::read(&mut dev), Ok(Said::Mark(mark)));
            dev.data[place as usize * SECTOR + 16] ^= 1;
            assert_eq!(Mark::read(&mut dev), Ok(Said::Nothing));
        }
    }
}
