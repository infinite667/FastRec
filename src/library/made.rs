//! Clips that FastRec made of others. They have their own places in the clips
//! folder, whatever order the other clips are in, and are shown on the Projects
//! page instead of among the recordings.

use super::*;

const FOLDER: &str = "Projects";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Made {
    Edited,
    Compressed,
}

impl Made {
    /// Also the word in the names of the files.
    fn word(self) -> &'static str {
        match self {
            Self::Edited => "EDITED",
            Self::Compressed => "COMPRESSED",
        }
    }

    pub fn dir(self, clips_root: &Path) -> PathBuf {
        clips_root.join(FOLDER).join(self.word())
    }

    /// `None` for a recording. Goes by the folder, so it holds after a
    /// reinstall too, and for files moved there by hand.
    pub fn of(file: &Path) -> Option<Self> {
        let file = file.to_string_lossy();
        let mut above = file.rsplit(['\\', '/']).skip(1);
        let (kind, folder) = (above.next()?, above.next()?);
        let one = [Self::Edited, Self::Compressed].into_iter().find(|m| kind.eq_ignore_ascii_case(m.word()));
        one.filter(|_| folder.eq_ignore_ascii_case(FOLDER))
    }

    /// A free name for a new file: `<name>_COMPRESSED_20MB.mp4`. Also makes the
    /// folder.
    pub fn new_file(self, clips_root: &Path, name: &str, note: &str) -> Result<PathBuf, String> {
        let dir = self.dir(clips_root);
        fs::create_dir_all(&dir).map_err(|e| match StorageWarning::look(clips_root, 0, false, 0) {
            Some(StorageWarning::NoDrive) => "the drive with your clips is not connected".to_owned(),
            _ => format!("the folder {} cannot be made: {e}", dir.display()),
        })?;
        // Made of one that was made: the word is there already.
        let name = name.split(&format!("_{}", self.word())).next().unwrap_or(name);
        let name: String = sanitize_filename(name).chars().take(MAX_TITLE_CHARS).collect();
        let note = if note.is_empty() { String::new() } else { format!("_{note}") };
        Ok(unique_path(&dir, &format!("{}_{}{note}", name.trim_end(), self.word()), "mp4", Path::new("")))
    }

    /// Moves a finished file into its place, also from another drive. After an
    /// error it is still where it was.
    pub fn keep(self, file: &Path, clips_root: &Path, name: &str, note: &str) -> Result<PathBuf, String> {
        let to = self.new_file(clips_root, name, note)?;
        if fs::rename(file, &to).is_ok() {
            return Ok(to);
        }
        // Not called a video before it is whole, or a look through the folder
        // would find half of it.
        let part = to.with_extension("mp4.part");
        let copied = fs::copy(file, &part).and_then(|_| fs::rename(&part, &to));
        if let Err(e) = copied {
            let _ = fs::remove_file(&part);
            return Err(format!("save result: {e}"));
        }
        let _ = fs::remove_file(file);
        Ok(to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    #[test]
    fn known_by_their_folder() {
        for (file, made) in [
            (r"D:\Clips\Projects\EDITED\a.mp4", Some(Made::Edited)),
            ("D:/Clips/projects/compressed/a.mp4", Some(Made::Compressed)),
            (r"D:\Clips\Projects\a.mp4", None),
            (r"D:\Clips\EDITED\a.mp4", None),
            (r"D:\Clips\Doom\EDITED_a.mp4", None),
            ("a.mp4", None),
        ] {
            assert_eq!(Made::of(Path::new(file)), made, "{file}");
        }
    }

    #[test]
    fn files_get_a_free_name_in_capitals() {
        let root = TestDir::new("made");
        let new = |name: &str| {
            let from = root.join("out.tmp");
            fs::write(&from, "video").unwrap();
            let to = Made::Compressed.keep(&from, &root, name, "20MB").unwrap();
            assert!(!from.exists() && fs::read_to_string(&to).unwrap() == "video");
            assert_eq!(Made::of(&to), Some(Made::Compressed));
            to.file_name().unwrap().to_string_lossy().into_owned()
        };
        assert_eq!(new("What? A jump"), "What_ A jump_COMPRESSED_20MB.mp4");
        assert_eq!(new("What? A jump"), "What_ A jump_COMPRESSED_20MB_2.mp4", "the first one stays");
        assert_eq!(new("Ace_COMPRESSED_50MB"), "Ace_COMPRESSED_20MB.mp4");
    }

    #[test]
    fn a_file_that_cannot_be_kept_is_not_lost() {
        let dir = TestDir::new("made-fails");
        let (file, no_folder) = (dir.join("out.mp4"), dir.join("root"));
        fs::write(&file, "video").unwrap();
        fs::write(&no_folder, "a file").unwrap();
        assert!(Made::Edited.keep(&file, &no_folder, "a", "").is_err());
        assert!(file.exists());
    }
}
