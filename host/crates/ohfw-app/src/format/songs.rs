// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The song file (`docs/preset-format.md` §3).
use super::{read_into, unwrap, wrap, Error, Reader};
use crate::preset::{name, Song, SongStep, SNAPSHOTS};
use alloc::string::String;
use alloc::vec::Vec;

const MAGIC: [u8; 4] = *b"OHSG";
const NAME: u8 = 0x01;
const HEAD: u8 = 0x02;
const STEP: u8 = 0x03;
const MAX_STEPS: usize = 64;

// TRLC-LINKS: REQ-FW-092, REQ-FW-011
// ENGMODEL-LINKS: IF-FW-PRESET-FORMAT, DO-FW-PRESET
pub fn encode_song(s: &Song) -> Vec<u8> {
    wrap(MAGIC, |body| {
        body.record(NAME, |w| {
            w.str(&s.name);
        });
        body.record(HEAD, |w| {
            w.f32(s.tempo);
        });
        for st in &s.steps {
            body.record(STEP, |w| {
                w.str(&st.label).u16(st.preset).u8(st.snapshot);
            });
        }
    })
}

const READERS: [(u8, Reader<Song>); 3] = [
    (NAME, |s, r| s.name = name(&r.str())),
    (HEAD, |s, r| s.tempo = crate::tempo::clamp_bpm(r.f32())),
    (STEP, |s, r| {
        s.steps.push(SongStep {
            label: name(&r.str()),
            preset: r.u16(),
            snapshot: r.u8() % SNAPSHOTS as u8,
        })
    }),
];

// TRLC-LINKS: REQ-FW-092, REQ-FW-011
// ENGMODEL-LINKS: IF-FW-PRESET-FORMAT, DO-FW-PRESET
pub fn decode_song(f: &[u8]) -> Result<Song, Error> {
    let mut s = Song {
        name: String::new(),
        tempo: 120.0,
        steps: Vec::new(),
    };
    read_into(&mut s, unwrap(MAGIC, f)?, &READERS);
    s.steps.truncate(MAX_STEPS);
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // TRLC-LINKS: REQ-FW-092, REQ-FW-011
    fn a_song_comes_back() {
        let s = crate::preset::first_songs().remove(0);
        let f = encode_song(&s);
        assert_eq!(decode_song(&f), Ok(s));
        assert_eq!(super::super::decode_preset(&f), Err(Error::Magic));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-092, REQ-FW-011
    fn a_song_that_is_too_long_is_read_with_its_first_steps() {
        let mut s = crate::preset::first_songs().remove(0);
        let step = |preset| SongStep {
            preset,
            ..s.steps[0].clone()
        };
        s.steps = (0..MAX_STEPS as u16 + 1).map(step).collect();
        let read = decode_song(&encode_song(&s)).unwrap();
        s.steps.pop();
        assert_eq!(read, s);
        assert_eq!(decode_song(&encode_song(&read)), Ok(s), "none is lost now");
    }
}
