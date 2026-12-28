// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The library's files as the application sees them: three folders of the USB-drive volume.
//! The hardware (or a test) provides [`Files`].
use alloc::string::String;
use alloc::vec::Vec;
use ohfw_store::fat::Geometry;
pub use ohfw_store::fat::{Before, Folder, Place, Run, Search};

/// Largest library file, bytes.
pub const MAX_FILE: u32 = 1 << 20;

/// Bytes of a cluster: a file takes a whole number of them.
pub const CLUSTER: u32 = Geometry::DRIVE.cluster_bytes() as u32;

/// What kind of item a file holds; each kind has its folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Module,
    Ir,
    Model,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Module, Kind::Ir, Kind::Model];
    /// Item kind number of the editor protocol.
    // TRLC-LINKS: REQ-FW-250
    pub fn code(self) -> u8 {
        [8, 2, 1][self as usize]
    }
    // TRLC-LINKS: REQ-FW-250
    pub fn from_code(c: u8) -> Option<Kind> {
        Self::ALL.into_iter().find(|k| k.code() == c)
    }
    // TRLC-LINKS: REQ-FW-250
    pub fn folder(self) -> &'static str {
        ["SOUNDS", "IRS", "MODELS"][self as usize]
    }
    // TRLC-LINKS: REQ-FW-250
    pub fn extension(self) -> &'static str {
        ["OHX", "OHI", "OHM"][self as usize]
    }
    // TRLC-LINKS: REQ-FW-250
    pub fn title(self) -> &'static str {
        ["Sound", "Impulse response", "Amp model"][self as usize]
    }
}

/// A file with the sectors that hold it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub kind: Kind,
    /// 8.3 name.
    pub name: String,
    pub size: u32,
    /// The sectors that hold it, as far as [`Files::locate`] has found them.
    pub runs: Vec<Run>,
    /// The cluster that follows them.
    pub rest: u32,
    /// Its entry in the folder.
    pub at: Place,
    /// Where a long name may begin.
    pub before: Before,
}

/// One of the folders, read in steps.
#[derive(Clone, Debug)]
pub struct Listing {
    pub kind: Kind,
    pub folder: Folder,
    /// Files listed so far.
    pub files: usize,
}

impl Listing {
    // TRLC-LINKS: REQ-FW-250
    pub fn new(kind: Kind) -> Self {
        Listing {
            kind,
            folder: Folder::new(kind.folder()),
            files: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileError {
    /// The computer has the drive, or there is none.
    Away,
    Full,
    Io,
}

/// Access to the library's folders. The drive takes about 0.35 ms for a sector in the
/// simulator, whose figure is assumed, and its table of clusters has a
/// thousand: whatever can take long is done in steps, each of which moves a few sectors, so that the main loop
/// goes on in between.
pub trait Files {
    /// The next files of the folder; none after the last ones.
    fn list(&mut self, l: &mut Listing) -> Result<Option<Vec<File>>, FileError>;
    /// Whether it is known where the first `end` bytes of the file are. Otherwise a step finds out more.
    fn locate(&mut self, f: &mut File, end: u32) -> Result<bool, FileError>;
    /// Read `buf.len()` bytes from byte `at` of the file; all of them must be in it, and located.
    fn read(&mut self, f: &File, at: u32, buf: &mut [u8]) -> Result<(), FileError>;
    /// A step of the search for free space; true when it is over. Nothing on the volume changes.
    fn search(&mut self, s: &mut Search) -> Result<bool, FileError>;
    /// Write into a file in reserved space; `at` is a multiple of 512, and so is the size of the data
    /// except at the end of the file. What does not lie in the file is refused.
    fn write(&mut self, f: &File, at: u32, data: &[u8]) -> Result<(), FileError>;
    /// Enter a written file into its folder, which was read to its end. It takes several parts, from 0 on;
    /// after the last one the file is there, and the place of its entry is returned.
    fn commit(&mut self, f: &File, to: (&Folder, usize)) -> Result<Option<Place>, FileError>;
    /// Delete a located file in parts, from 0 on. With the first one it is gone, the other ones free its
    /// space; true when nothing is left to do.
    fn delete(&mut self, f: &File, part: usize) -> Result<bool, FileError>;
}

/// A search that goes on from pass to pass. While a deleted file still takes space it waits, and then it begins
/// anew, for space may be free where it has been already. Nobody else changes what is free while the drive is
/// here: one upload is open at a time.
#[derive(Debug)]
pub struct Quest {
    bytes: Option<u32>,
    /// The search under way, and what [`crate::library::Library::freed`] was when it began.
    now: Option<(Search, u32)>,
}

impl Quest {
    /// For a file of `bytes`, or to count what is free.
    // TRLC-LINKS: REQ-FW-087, REQ-FW-352
    pub fn new(bytes: Option<u32>) -> Self {
        Quest { bytes, now: None }
    }

    /// One step; the search when it is over.
    // TRLC-LINKS: REQ-FW-087, REQ-FW-350, REQ-FW-352
    pub fn step(
        &mut self,
        freed: Option<u32>,
        files: &mut impl Files,
    ) -> Result<Option<Search>, FileError> {
        let known = self.now.take().filter(|s| Some(s.1) == freed);
        let Some(freed) = freed else {
            return Ok(None);
        };
        let mut s = known.map_or_else(|| Search::new(self.bytes), |s| s.0);
        if files.search(&mut s)? {
            return Ok(Some(s));
        }
        self.now = Some((s, freed));
        Ok(None)
    }
}
