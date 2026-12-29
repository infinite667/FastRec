//! Reports a problem, only when somebody asks for it: the log is saved as a
//! file, and a new issue opens in the browser with what is known about the PC.
//! Nothing is sent by FastRec. The user adds the file, or leaves it out.

use std::path::{Path, PathBuf};

const NEW_ISSUE_URL: &str = "https://github.com/infinite667/FastRec/issues/new";
/// What is saved at most: the newest part of the last week of logs.
const MOST_LOG: usize = 6_500_000;
pub const MOST_NOTE: usize = 1_000;

/// The log as it is saved, with what it says about this PC.
#[derive(Debug, Clone)]
pub struct Prepared {
    pub log: String,
    pub windows: String,
    pub graphics: String,
}

/// Reads the log and takes out what is private. Reads files; call it off the
/// UI thread.
pub fn prepare() -> Prepared {
    let dir = crate::log::log_dir();
    let week = std::time::Duration::from_secs(crate::log::KEEP_DAYS * 24 * 3600);
    let mut files: Vec<_> = crate::log::old_logs(&dir)
        .into_iter()
        .filter(|(_, at, _)| at.elapsed().map_or(true, |age| age <= week))
        .map(|(path, _, _)| path)
        .collect();
    files.push(crate::log::log_path());
    let mut whole = String::new();
    for file in files {
        if let Ok(bytes) = std::fs::read(file) {
            whole.push_str(&String::from_utf8_lossy(&bytes));
        }
    }
    let private = private_words();
    let log = scrub(tail(&whole, MOST_LOG), &private);
    let graphics = graphics_in(&log);
    let windows = crate::log::windows_name();
    let head = scrub(&summary(&windows, &graphics, &log), &private);
    Prepared { log: format!("{head}\n{log}"), windows, graphics }
}

/// The graphics card the recorder found, else the one the player uses.
fn graphics_in(log: &str) -> String {
    let lines = || log.lines().rev();
    let hardware = lines().find_map(|l| l.split_once("[hardware] ").map(|(_, rest)| rest.split(" (").next().unwrap_or(rest).to_owned()));
    let player = || lines().find_map(|l| l.split_once("renderer=").map(|(_, rest)| rest.split(&['/', ','][..]).next().unwrap_or(rest).to_owned()));
    hardware.or_else(player).unwrap_or_default()
}

/// What a report starts with: this PC, the settings, the clips, and which
/// days the log covers.
fn summary(windows: &str, graphics: &str, log: &str) -> String {
    let config = crate::config::AppConfig::load_from_dir(&crate::config::AppConfig::app_data_dir());
    let clips = Path::new(&config.library.folder);
    let free = crate::library::free_disk_space_bytes(clips).map_or("unknown".to_owned(), |b| format!("{:.0} GB", b as f64 / 1e9));
    let drive = config.library.folder.chars().take(2).collect::<String>();
    let days = |mut lines: Box<dyn Iterator<Item = &str> + '_>| lines.find(|l| l.len() > 10 && l.as_bytes()[4] == b'-').map(|l| l[..10].to_owned());
    let first = days(Box::new(log.lines())).unwrap_or_default();
    let last = days(Box::new(log.lines().rev())).unwrap_or_default();
    let crashes = log.lines().filter(|l| l.contains("PANIC")).count();
    let problems = log.lines().filter(|l| l.contains(" ERROR ") || l.contains(" WARN ")).count();
    [
        format!("FastRec {} report, made {}", env!("CARGO_PKG_VERSION"), crate::log::now_text()),
        format!("Windows: {windows}"),
        format!("Graphics: {graphics}"),
        format!("Clips folder: on {drive}, {free} free"),
        format!("Log: {first} to {last}, {problems} warnings or errors, {crashes} crashes"),
        format!("Settings: {}", settings(&config)),
        "-".repeat(72),
    ]
    .join("\n")
}

/// The settings as one line, without folders, device names and other things
/// that say who somebody is.
pub fn settings(config: &crate::config::AppConfig) -> String {
    let Ok(mut all) = serde_json::to_value(config) else { return String::new() };
    // Named one by one, so say here when a new setting is private.
    let private = [
        "/library/folder", "/library/folders", "/library/trashed", "/sound/output", "/sound/mic/device",
        "/video/screen", "/app/discord_id",
    ];
    for place in private {
        if let Some(value) = all.pointer_mut(place) {
            let set = !(value.is_null() || value.as_str() == Some("") || value.as_array().is_some_and(Vec::is_empty));
            *value = serde_json::Value::from(if set { "set" } else { "default" });
        }
    }
    if let Some(all) = all.as_object_mut() {
        all.remove("window");
    }
    all.to_string()
}

/// What changed between two settings, like `video.fps: 60 -> 120`.
pub fn settings_changes(old: &crate::config::AppConfig, new: &crate::config::AppConfig) -> String {
    fn compare(place: &str, old: &serde_json::Value, new: &serde_json::Value, found: &mut Vec<String>) {
        match new {
            _ if old == new => {}
            serde_json::Value::Object(group) if old.is_object() => {
                for (key, value) in group {
                    let inner = if place.is_empty() { key.clone() } else { format!("{place}.{key}") };
                    compare(&inner, &old[key], value, found);
                }
            }
            _ => found.push(format!("{place}: {old} -> {new}")),
        }
    }
    let parse = |c| serde_json::from_str(&settings(c)).unwrap_or_default();
    let mut found = Vec::new();
    compare("", &parse(old), &parse(new), &mut found);
    found.join(", ")
}

/// The last `most` bytes, from the start of a line.
fn tail(text: &str, most: usize) -> &str {
    if text.len() <= most {
        return text;
    }
    let mut from = text.len() - most;
    while !text.is_char_boundary(from) {
        from += 1;
    }
    let rest = &text[from..];
    rest.find('\n').map_or(rest, |i| &rest[i + 1..])
}

/// The user folder and the Windows user name of this PC.
fn private_words() -> Vec<(String, &'static str)> {
    let mut words = Vec::new();
    if let Some(home) = std::env::var_os("USERPROFILE").map(|h| h.to_string_lossy().into_owned()) {
        words.push((home.replace('/', "\\"), "%USERPROFILE%"));
        words.push((home.replace('\\', "/"), "%USERPROFILE%"));
    }
    if let Some(name) = std::env::var_os("USERNAME").map(|n| n.to_string_lossy().into_owned()) {
        // A very short name would also hit ordinary words.
        if name.chars().count() >= 3 {
            words.push((name, "<user>"));
        }
    }
    words
}

/// What people named their clips, and lines saying what a file is called.
const NAMED: [&str; 7] = ["Saved clip: ", "Recording saved: ", "Renamed clip to ", "Exported edited clip: ", "Edited clip saved: ", "Compressed clip saved: ", "Screenshot saved: "];

/// Takes out the user name, the user folder and clip names.
pub fn scrub(log: &str, private: &[(String, &str)]) -> String {
    let mut out = String::with_capacity(log.len());
    for line in log.split_inclusive('\n') {
        let mut line = line.to_owned();
        for (word, instead) in private {
            line = replace_ignoring_case(&line, word, instead);
        }
        if let Some(start) = NAMED.iter().find_map(|n| line.find(n).map(|i| i + n.len())) {
            let end = if line.ends_with('\n') { "\n" } else { "" };
            line = format!("{}<name>{end}", &line[..start]);
        }
        out.push_str(&line);
    }
    out
}

fn replace_ignoring_case(text: &str, word: &str, instead: &str) -> String {
    if word.is_empty() {
        return text.to_owned();
    }
    let (low_text, low_word) = (text.to_lowercase(), word.to_lowercase());
    // Lowercase can change lengths outside ASCII; then only exact matches.
    if low_text.len() != text.len() || low_word.len() != word.len() {
        return text.replace(word, instead);
    }
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (i, _) in low_text.match_indices(&low_word) {
        if i < last || !text.is_char_boundary(i) || !text.is_char_boundary(i + word.len()) {
            continue;
        }
        out.push_str(&text[last..i]);
        out.push_str(instead);
        last = i + word.len();
    }
    out.push_str(&text[last..]);
    out
}

/// Saves the log and gives the address of a new issue that is filled in already.
/// Reads and writes files; call it off the UI thread.
pub fn save(note: &str, crash: bool) -> Result<(PathBuf, String), String> {
    let report = prepare();
    let file = crate::config::AppConfig::app_data_dir().join("fastrec-report.txt");
    std::fs::write(&file, &report.log).map_err(|why| {
        crate::log::warn("report", &format!("log not saved: {why}"));
        "Couldn't save the log.".to_owned()
    })?;
    crate::log::info("report", "log saved for a report");
    Ok((file, issue_url(&report, note, crash)))
}

fn issue_url(report: &Prepared, note: &str, crash: bool) -> String {
    let note: String = scrub(note.trim(), &private_words()).chars().take(MOST_NOTE).collect();
    let first = note.lines().next().unwrap_or_default();
    let title: String = if first.is_empty() { "What went wrong?" } else { first }.chars().take(70).collect();
    let kind = if crash { "Crash" } else { "Bug" };
    let body = format!(
        "{note}\n\n- FastRec {}\n- {}\n- {}\n\nDrag `fastrec-report.txt` in here: its folder is open.\n",
        env!("CARGO_PKG_VERSION"), report.windows, report.graphics,
    );
    format!("{NEW_ISSUE_URL}?title={}&body={}", encoded(&format!("[{kind}]: {title}")), encoded(&body))
}

/// For the part of an address after the question mark.
fn encoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_words_and_clip_names_are_taken_out() {
        let private = vec![(r"C:\Users\Deltu".to_owned(), "%USERPROFILE%"), ("deltu".to_owned(), "<user>")];
        let log = "2026-12-21 17:00:38 WARN  recorder [library] all clips are missing in c:\\users\\DELTU\\Desktop\\vid\n\
                   2026-12-21 17:00:39 INFO  recorder [event] Saved clip: deltu's ace on Bind\n\
                   2026-12-21 17:00:40 INFO  app      [start] FastRec 2.1.2 app starting\n";
        let clean = scrub(log, &private);
        assert!(clean.contains(r"missing in %USERPROFILE%\Desktop\vid"), "{clean}");
        assert!(clean.contains("Saved clip: <name>\n"), "{clean}");
        assert!(!clean.to_lowercase().contains("deltu"), "{clean}");
        assert!(clean.ends_with("app starting\n"));
    }

    #[test]
    fn the_end_of_a_long_log_is_kept_from_a_line_start() {
        let log = "aaaa\nbbbb\ncccc\n";
        assert_eq!(tail(log, 7), "cccc\n");
        assert_eq!(tail(log, 100), log);
    }

    #[test]
    fn the_new_issue_is_filled_in() {
        let report = Prepared { log: String::new(), windows: "Windows 11".into(), graphics: "RTX 4070".into() };
        let url = issue_url(&report, "No sound & \u{e4}\nin my last clip", false);
        assert!(url.starts_with("https://github.com/infinite667/FastRec/issues/new?title=%5BBug%5D%3A%20No%20sound%20%26%20%C3%A4&body=No%20sound"), "{url}");
        assert!(url.contains("RTX%204070") && !url.contains(' '));
        assert!(issue_url(&report, "", true).contains("%5BCrash%5D%3A%20What%20went%20wrong%3F"));
    }

    /// What this PC would save: the start, its size, and nothing private.
    #[test]
    #[ignore]
    fn what_this_pc_saves() {
        let report = prepare();
        report.log.lines().take(7).for_each(|l| println!("{}", &l[..l.len().min(400)]));
        println!("{} lines, {} KB; graphics: {}", report.log.lines().count(), report.log.len() / 1024, report.graphics);
        let name = std::env::var("USERNAME").unwrap().to_lowercase();
        assert!(!report.log.to_lowercase().contains(&name));
    }
}
