//! The recorder has the app read a picture. So the text recognition is only
//! part of the app, and not of what runs all the time.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::screenshot::{save_png, unique_screenshot_path, RawFrame};

/// Followed by a picture: the app writes the words in it to its output, and
/// shows nothing.
pub const ARG: &str = "--read-text";

/// All text in a picture, read by `app`. `None` when there is none.
pub fn ask(app: &Path, picture: &RawFrame) -> Option<String> {
    let file = unique_screenshot_path(&std::env::temp_dir().join("FastRec"), "text.png");
    let RawFrame { width, height, bgra } = picture;
    let read = save_png(&file, RawFrame { width: *width, height: *height, bgra: bgra.clone() })
        .and_then(|()| Command::new(app).arg(ARG).arg(&file).stdout(Stdio::piped()).output().map_err(|e| e.to_string()));
    let _ = std::fs::remove_file(&file);
    match read {
        Ok(done) => words(&done.stdout),
        Err(e) => {
            crate::log::warn("screenshot", &format!("the text could not be read: {e}"));
            None
        }
    }
}

fn words(output: &[u8]) -> Option<String> {
    let words = String::from_utf8_lossy(output);
    (!words.trim().is_empty()).then(|| words.into_owned())
}

/// The part of the app: true if that was all it was started for.
pub fn answer(args: &[String]) -> bool {
    let Some(at) = args.iter().position(|a| a == ARG) else { return false };
    let picture = args.get(at + 1).and_then(|file| image::open(file).ok()).map(image::DynamicImage::into_rgba8);
    if let Some(mut picture) = picture {
        picture.pixels_mut().for_each(|p| p.0.swap(0, 2));
        let frame = RawFrame { width: picture.width(), height: picture.height(), bgra: picture.into_raw() };
        if let Some(words) = super::built_in::words_in(&frame) {
            let _ = std::io::stdout().write_all(words.as_bytes());
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_its_own_argument_counts() {
        let args = |all: &[&str]| all.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>();
        assert!(!answer(&args(&["--photo", "a.png"])));
        assert!(answer(&args(&[ARG, "C:/no/such.png"])) && answer(&args(&[ARG])));
    }

    #[test]
    fn no_words_are_none() {
        assert_eq!(words(b" \r\n"), None);
        assert_eq!(words("Größe\r\n2".as_bytes()).as_deref(), Some("Größe\r\n2"));
    }

    #[test]
    fn without_the_app_there_are_no_words() {
        let picture = RawFrame { width: 1, height: 1, bgra: vec![0; 4] };
        assert_eq!(ask(Path::new("C:/no/such.exe"), &picture), None);
    }
}
