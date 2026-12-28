// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Uploads over the editor protocol (`docs/editor-protocol-impl.md` §4): written to free space of
//! the drive that no folder names, read back and checked piece by piece like any file of the
//! library, and only then entered into their folder.
//!
//! Resumable: data that is there already is answered with the next offset, and UPLOAD_BEGIN for
//! the same content while that transfer is open goes on with it.
use crate::files::{File, FileError, Files, Kind, Listing, Place, Quest, MAX_FILE};
use crate::module::{Check, Item, Refused};
use alloc::string::String;
use alloc::vec::Vec;
use ohfw_proto::ohep::err;

/// Bytes of data in one message, at most.
pub const CHUNK: u32 = 16 * 1024;
/// So much is written in a pass of the main loop: a sector takes about 0.35 ms, and the controls wait.
const SECTORS_A_PASS: usize = 2;
const SECTOR: usize = 512;

/// An error answer: code and message.
pub type Fail = (u16, String);

/// What UPLOAD_BEGIN asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Begin {
    pub kind: Kind,
    pub size: u32,
    pub sha256: [u8; 32],
    pub filename: String,
}

// ENGMODEL-LINKS: FLOW-FW-UPLOAD
#[derive(Debug)]
pub struct Upload {
    pub transfer: u32,
    pub begin: Begin,
    file: File,
    /// The search for space.
    quest: Quest,
    /// The next byte expected.
    pub next: u32,
    /// Where the piece that came last goes on from the ones before.
    piece: u32,
    /// Bytes not written yet; between two pieces less than a sector.
    tail: Vec<u8>,
    /// All data is written and is being read back.
    check: Option<Check>,
    /// It is right and gets its place in the folder.
    entering: Option<Entering>,
}

/// A checked file on its way into its folder.
#[derive(Debug)]
struct Entering {
    item: Item,
    /// The folder, first read for the names that are taken.
    folder: Listing,
    taken: Vec<String>,
    /// The part of [`Files::commit`] that comes next; none while the folder is read.
    part: Option<usize>,
}

/// What a step of the work after the last byte has brought.
#[derive(Debug)]
pub enum Step {
    More,
    /// The file is what the client has sent: [`Upload::enter`] goes on.
    Checked(Item),
    /// It is in its folder.
    Entered(Item),
}

// TRLC-LINKS: REQ-FW-087
pub fn storage_error(e: FileError) -> Fail {
    let (code, text) = match e {
        FileError::Away => (err::BUSY, "The drive is in use by a computer"),
        FileError::Full => (err::STORAGE_FULL, "The unit is full: remove something"),
        FileError::Io => (err::TRANSFER, "The drive does not work"),
    };
    (code, text.into())
}

// TRLC-LINKS: REQ-FW-086, REQ-FW-087
fn refusal(why: Refused) -> Fail {
    let code = match why {
        Refused::Damaged(_) => err::VERIFICATION,
        Refused::Licence => err::LICENCE,
        Refused::Shape => err::NOT_SUPPORTED,
        Refused::Drive => err::TRANSFER,
        Refused::Full | Refused::Room => err::STORAGE_FULL,
    };
    (code, why.text())
}

/// An 8.3 name from the client's file name that none of `taken` has.
// TRLC-LINKS: REQ-FW-087
fn short_name(filename: &str, kind: Kind, taken: &[String]) -> String {
    let stem = filename.rsplit(['/', '\\']).next().unwrap_or("");
    let stem = stem.split('.').next().unwrap_or("");
    let letters = stem.chars().filter(char::is_ascii_alphanumeric);
    let mut base: String = letters.take(8).collect();
    base.make_ascii_uppercase();
    if base.is_empty() {
        base = "SOUND".into();
    }
    let ext = kind.extension();
    let is_free = |n: &String| !taken.iter().any(|f| f.eq_ignore_ascii_case(n));
    let numbered = (1..).map(|k| {
        let end = alloc::format!("~{k}");
        let keep = base.len().min(8 - end.len());
        alloc::format!("{}{end}.{ext}", &base[..keep])
    });
    let first = core::iter::once(alloc::format!("{base}.{ext}"));
    first.chain(numbered).find(is_free).unwrap_or_default()
}

impl Upload {
    // TRLC-LINKS: REQ-FW-087
    // ENGMODEL-LINKS: TR-USB-UPLOAD-BEGIN, EVT-UPLOAD-BEGIN
    pub fn new(transfer: u32, begin: Begin) -> Result<Self, Fail> {
        if begin.size == 0 || begin.size > MAX_FILE {
            return Err((err::BAD_PAYLOAD, "The file is empty or above 1 MB".into()));
        }
        Ok(Upload {
            transfer,
            file: File {
                kind: begin.kind,
                name: String::new(),
                size: begin.size,
                runs: Vec::new(),
                rest: 0,
                at: (0, 0),
                before: [0; 2],
            },
            quest: Quest::new(Some(begin.size)),
            begin,
            next: 0,
            piece: 0,
            tail: Vec::new(),
            check: None,
            entering: None,
        })
    }

    /// A step of the search for space ([`Quest::step`]); true when there is some.
    // TRLC-LINKS: REQ-FW-087, REQ-FW-350
    pub fn find_space(&mut self, freed: Option<u32>, files: &mut impl Files) -> Result<bool, Fail> {
        if self.file.runs.is_empty() {
            let s = self.quest.step(freed, files).map_err(storage_error)?;
            let Some(s) = s else {
                return Ok(false);
            };
            self.file.runs = s.space().ok_or(FileError::Full).map_err(storage_error)?;
        }
        Ok(true)
    }

    /// A piece of the file at byte `at`. What is there already may be sent again.
    // TRLC-LINKS: REQ-FW-087
    // ENGMODEL-LINKS: TR-USB-UPLOAD-DATA, EVT-UPLOAD-DATA
    pub fn data(&mut self, (at, b): (u32, &[u8])) -> Result<(), Fail> {
        let end = at as u64 + b.len() as u64;
        let fits = b.len() as u32 <= CHUNK && end <= self.begin.size as u64;
        if at > self.next || !fits {
            return Err((err::TRANSFER, "The data came in the wrong order".into()));
        }
        let known = (self.next - at) as usize;
        let new = b.get(known..).unwrap_or_default();
        self.piece = self.next;
        self.tail.extend_from_slice(new);
        self.next += new.len() as u32;
        Ok(())
    }

    /// Write a little of what waits; the next byte expected when only the start of a sector is left. After an
    /// error the piece is sent once more.
    // TRLC-LINKS: REQ-FW-087, REQ-FW-350
    pub fn write_some(&mut self, files: &mut impl Files) -> Result<Option<u32>, Fail> {
        let n = (self.tail.len() / SECTOR).min(SECTORS_A_PASS) * SECTOR;
        if n == 0 {
            return Ok(Some(self.next));
        }
        self.write(files, n).inspect_err(|_| self.forget_piece())?;
        Ok(None)
    }

    /// Expect the piece again from the first byte that is neither written nor from the piece before.
    // TRLC-LINKS: REQ-FW-087
    fn forget_piece(&mut self) {
        let written = self.next - self.tail.len() as u32;
        self.next = self.piece.max(written);
        self.tail.truncate((self.next - written) as usize);
    }

    /// Write the first `n` bytes that wait.
    // TRLC-LINKS: REQ-FW-087
    fn write(&mut self, files: &mut impl Files, n: usize) -> Result<(), Fail> {
        if n > 0 {
            let at = self.next - self.tail.len() as u32;
            let r = files.write(&self.file, at, &self.tail[..n]);
            r.map_err(storage_error)?;
            self.tail.drain(..n);
        }
        Ok(())
    }

    /// All data was sent: write the rest and begin to check.
    // TRLC-LINKS: REQ-FW-087
    // ENGMODEL-LINKS: EVT-UPLOAD-END
    pub fn end(&mut self, files: &mut impl Files) -> Result<(), Fail> {
        if self.next != self.begin.size {
            return Err((err::TRANSFER, "The file is not complete".into()));
        }
        self.write(files, self.tail.len())?;
        self.check = Some(Check::new(self.file.clone()));
        Ok(())
    }

    // TRLC-LINKS: REQ-FW-087
    pub fn is_checking(&self) -> bool {
        self.check.is_some()
    }

    /// Check the next piece, or enter the next part.
    // TRLC-LINKS: REQ-FW-087, REQ-FW-281
    pub fn step(&mut self, files: &mut impl Files) -> Result<Step, Fail> {
        let (item, end): (_, fn(Item) -> Step) = if self.entering.is_some() {
            (self.enter_part(files)?, Step::Entered)
        } else {
            (self.check_piece(files)?, Step::Checked)
        };
        Ok(item.map_or(Step::More, end))
    }

    /// The item after the last piece. The check is the one of the library, and the id shows that the content
    /// is what the client has.
    // TRLC-LINKS: REQ-FW-087, REQ-FW-281
    fn check_piece(&mut self, files: &mut impl Files) -> Result<Option<Item>, Fail> {
        let Some(c) = &mut self.check else {
            return Ok(None);
        };
        let item = c.step(files).map_err(refusal)?;
        let is_other = |i: &Item| i.id[..] != self.begin.sha256[..16];
        if item.as_ref().is_some_and(is_other) {
            let text = "The file was damaged on the way";
            return Err((err::VERIFICATION, text.into()));
        }
        Ok(item)
    }

    /// The checked file, which holds `item`, is to be entered into its folder.
    // TRLC-LINKS: REQ-FW-087
    pub fn enter(&mut self, item: Item) {
        self.entering = Some(Entering {
            item,
            folder: Listing::new(self.begin.kind),
            taken: Vec::new(),
            part: None,
        });
    }

    /// The next part of entering the file: its folder is read, then the drive has something to write. The item
    /// after the last part. The drive taken in the middle leaves space without a file, as a power cut does.
    // TRLC-LINKS: REQ-FW-087, REQ-FW-131
    // ENGMODEL-LINKS: TR-USB-UPLOAD-END
    fn enter_part(&mut self, files: &mut impl Files) -> Result<Option<Item>, Fail> {
        let Some(mut e) = self.entering.take() else {
            return Ok(None);
        };
        let place = match e.part {
            None => self.read_folder(&mut e, files),
            Some(part) => {
                e.part = Some(part + 1);
                files.commit(&self.file, (&e.folder.folder, part))
            }
        };
        if let Some(at) = place.map_err(storage_error)? {
            self.file.at = at;
            e.item.file = self.file.clone();
            return Ok(Some(e.item));
        }
        self.entering = Some(e);
        Ok(None)
    }

    /// The names that are taken; after the last ones, that of the file.
    // TRLC-LINKS: REQ-FW-087
    fn read_folder(
        &mut self,
        e: &mut Entering,
        files: &mut impl Files,
    ) -> Result<Option<Place>, FileError> {
        match files.list(&mut e.folder)? {
            Some(some) => e.taken.extend(some.into_iter().map(|f| f.name)),
            None => {
                self.file.name = short_name(&self.begin.filename, self.begin.kind, &e.taken);
                e.part = Some(0);
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // TRLC-LINKS: REQ-FW-087
    fn a_file_gets_a_short_name_that_no_other_has() {
        let mut taken: Vec<String> = Vec::new();
        let names = [
            "Wide Hall 3s.ohsx",
            "wide-hall-2.ohsx",
            "a/b\\wide hall.x",
            "åäö.ohsx",
        ];
        for want in ["WIDEHALL", "WIDEHA~1", "WIDEHA~2", "SOUND"] {
            let name = short_name(names[taken.len()], Kind::Module, &taken);
            assert_eq!(name.split_once('.').unwrap().0, want);
            taken.push(name);
        }
    }
}
