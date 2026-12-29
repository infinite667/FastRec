//! Edited and compressed clips that were made here: into their folder, onto the
//! clipboard and into the library.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use fastrec::ipc::Request;
use fastrec::library::{Made, Mark};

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
    /// Its bookmarks.
    pub marks: Vec<Mark>,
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
        let saved = in_place && add_to_library(&path, self.source_id, &self.title, &self.marks);
        Kept { path, bytes, on_clipboard, saved }
    }
}

/// Tells the recorder about a finished file. It may be restarting: tries for a
/// while. If it never hears of it, the next look through the folder finds it.
pub fn add_to_library(path: &Path, source_id: i64, title: &str, marks: &[Mark]) -> bool {
    let req = Request::AddEdited { path: path.to_string_lossy().into_owned(), source_id, title: title.trim().to_owned(), marks: marks.to_vec() };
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

/// What was made of what, so that compressing or copying the same again does not
/// make a second file. Kept on the disk, as people do that days later too.
#[derive(Default)]
pub struct MadeBefore {
    files: Option<HashMap<String, PathBuf>>,
    /// `None` in tests.
    list: Option<PathBuf>,
}

impl MadeBefore {
    pub fn own() -> Self {
        let list = (!cfg!(test)).then(|| fastrec::config::AppConfig::app_data_dir().join("made.json"));
        Self { files: None, list }
    }

    fn files(&mut self) -> &mut HashMap<String, PathBuf> {
        let list = &self.list;
        self.files.get_or_insert_with(|| {
            let text = list.as_ref().and_then(|l| std::fs::read_to_string(l).ok());
            text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
        })
    }

    pub fn find(&mut self, key: &str) -> Option<PathBuf> {
        self.files().get(key).cloned()
    }

    pub fn note(&mut self, key: String, file: PathBuf) {
        let files = self.files();
        files.insert(key, file);
        // Those that were deleted go, and the list stays short.
        files.retain(|_, file| file.exists());
        let text = serde_json::to_string(files);
        if let (Some(list), Ok(text)) = (&self.list, text) {
            if let Err(e) = std::fs::write(list, text) {
                fastrec::log::warn("library", &format!("made.json not written: {e}"));
            }
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_made_is_known_after_a_restart() {
        let dir = std::env::temp_dir().join(format!("fastrec-made-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let open = || MadeBefore { files: None, list: Some(dir.join("made.json")) };
        let (a, b) = (dir.join("a.mp4"), dir.join("b.mp4"));
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();
        let mut made = open();
        assert_eq!(made.find("1"), None);
        made.note("1".into(), a.clone());
        made.note("2".into(), b.clone());
        assert_eq!(open().find("1"), Some(a.clone()));
        std::fs::remove_file(&a).unwrap();
        made.note("2".into(), b.clone());
        assert_eq!((open().find("1"), open().find("2")), (None, Some(b)), "deleted files are forgotten");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
