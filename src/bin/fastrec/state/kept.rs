//! Edited and compressed clips that were made here: into their folder, onto the
//! clipboard and into the library.

use std::path::{Path, PathBuf};
use std::time::Duration;

use fastrec::ipc::Request;
use fastrec::library::Made;

/// A finished file.
#[derive(Debug, Clone, PartialEq)]
pub struct Kept {
    pub path: PathBuf,
    pub bytes: u64,
    pub on_clipboard: bool,
    /// It is in its folder and in the library. If not, it is only a copy that
    /// goes away some day.
    pub saved: bool,
}

/// Where a file goes, and what it was made of.
#[derive(Debug, Clone)]
pub struct Keep {
    pub made: Made,
    pub clips_root: PathBuf,
    pub source_id: i64,
    pub title: String,
    /// For the name of the file, like "20MB".
    pub note: String,
}

impl Keep {
    /// Slow. Without the drive of the clips the file is copied all the same.
    pub fn file(&self, file: &Path, wants_clipboard: bool) -> Kept {
        let name = if self.title.trim().is_empty() { "clip" } else { &self.title };
        let (path, in_place) = match self.made.keep(file, &self.clips_root, name, &self.note) {
            Ok(path) => (path, true),
            Err(e) => {
                fastrec::log::warn("library", &format!("{} stays where it is: {e}", file.display()));
                (file.to_owned(), false)
            }
        };
        let on_clipboard = wants_clipboard && fastrec::win_ffi::copy_file_to_clipboard(&path.to_string_lossy());
        let bytes = std::fs::metadata(&path).map_or(0, |m| m.len());
        let saved = in_place && add_to_library(&path, self.source_id, &self.title);
        Kept { path, bytes, on_clipboard, saved }
    }
}

/// Tells the recorder about a finished file. It may be restarting: tries for a
/// while. If it never hears of it, the next look through the folder finds it.
pub fn add_to_library(path: &Path, source_id: i64, title: &str) -> bool {
    let req = Request::AddEdited { path: path.to_string_lossy().into_owned(), source_id, title: title.trim().to_owned() };
    for _ in 0..15 {
        match fastrec::ipc::send_request(&req) {
            Ok(r) if r.ok => return true,
            Ok(r) => {
                fastrec::log::warn("library", &format!("not added to the library: {}", r.message.unwrap_or_default()));
                break;
            }
            Err(_) => std::thread::sleep(Duration::from_secs(2)),
        }
    }
    false
}

/// "Delete the original?", after a clip was compressed.
#[derive(Debug, Clone, PartialEq)]
pub struct AskOriginal {
    pub id: i64,
    /// The compressed clip.
    pub kept: PathBuf,
    pub kept_bytes: u64,
    /// It lacks something of the original: a part, or a sound.
    pub less: bool,
}
