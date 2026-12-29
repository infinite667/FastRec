//! Up to 1.0 clips stayed as big as they were recorded, and had one sound
//! track unless somebody looked for the switch. Settings saved by then hold
//! those starting values, which nobody chose.

use super::parse::Tree;
use serde_json::{json, Value};

/// What a recording looked like then.
const FORMER_QUALITY: u64 = 23;

pub(super) fn from_big_clips(tree: &mut Tree) {
    let saved_by_1_0 = tree.get("sharing").and_then(Value::as_object).is_some_and(|sharing| {
        sharing.contains_key("fit_copies") && !sharing.contains_key("fit_clips")
    });
    if !saved_by_1_0 {
        return;
    }
    // It was the size picked last for a single clip, not one for all of them.
    if let Some(Value::Object(sharing)) = tree.get_mut("sharing") {
        if let Some(mb) = sharing.remove("mb") {
            sharing.insert("last_mb".to_owned(), mb);
        }
    }
    if let Some(Value::Object(sound)) = tree.get_mut("sound") {
        sound.insert("separate_tracks".to_owned(), json!(true));
    }
    if let Some(quality) = tree.get_mut("video").and_then(|video| video.get_mut("quality")) {
        if quality.as_u64() == Some(FORMER_QUALITY) {
            *quality = json!(super::VideoSettings::default().quality);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::config::parse::from_toml;

    #[test]
    fn settings_of_1_0_get_the_new_start_once() {
        let read = |text: &str| from_toml(text).unwrap().config;
        let old = "[video]\nquality = 23\n[sound]\ngame = true\nseparate_tracks = false\n[sharing]\nfit_copies = true\nmb = 250\n";
        let cfg = read(old);
        assert!(cfg.sharing.fit_clips && cfg.sound.separate_tracks);
        assert_eq!((cfg.video.quality, cfg.sharing.mb, cfg.sharing.last_mb), (26, 20, 250));
        assert_eq!(read(&old.replace("23", "19")).video.quality, 19, "chosen by hand");
        // Saved by this version, so it is what the user wants.
        let own = read(&format!("{old}fit_clips = false\n"));
        assert!(!own.sharing.fit_clips && !own.sound.separate_tracks);
        assert_eq!((own.video.quality, own.sharing.mb), (23, 250));
    }

    #[test]
    fn clips_are_compressed_during_games_after_the_update() {
        let read = |line: &str| from_toml(&format!("[sharing]\nfit_copies = true\nfit_clips = true\n{line}\n")).unwrap();
        let old = read("fit_after_game = true\nfit_between_games = true");
        assert!(old.config.sharing.fit_in_games && old.reset_keys.is_empty());
        assert!(!read("fit_in_games = false").config.sharing.fit_in_games, "chosen since then");
    }
}
