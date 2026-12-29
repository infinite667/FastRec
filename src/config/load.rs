//! Finding usable settings, whatever state the files are in.
//!
//! A damaged file is set aside and replaced. One that merely cannot be read
//! right now is left alone, since it most likely holds good settings.

use super::parse::{from_json, from_toml, Parsed};
use super::save::{mark_unread, MAIN_FILE, RETRIES, RETRY_PAUSE, SPARE_FILE};
use super::AppConfig;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::{fs, io, thread};

const LOG: &str = "config";

/// What the app has to tell the user about the last loading.
static WARNING: WarningSlot = WarningSlot::new();

impl AppConfig {
    /// Loads the settings from `dir`. Always gives something to work with.
    pub fn load_from_dir(dir: &Path) -> Self {
        load(dir, &WARNING)
    }

    /// Whether a warning is waiting for the user.
    #[cfg(test)]
    fn last_load_failed() -> bool {
        WARNING.get().is_some()
    }

    /// Hands out the waiting warning, once.
    pub fn take_last_load_warning() -> Option<String> {
        WARNING.get().take()
    }
}

/// Holds the first warning until somebody takes it.
struct WarningSlot(Mutex<Option<String>>);

impl WarningSlot {
    const fn new() -> Self {
        Self(Mutex::new(None))
    }

    /// A panic elsewhere cannot leave the text half written, so a poisoned
    /// lock is still good.
    fn get(&self) -> MutexGuard<'_, Option<String>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The first problem is the cause, later ones mostly its consequences.
    fn report(&self, message: String) {
        crate::log::error(LOG, &message);
        self.get().get_or_insert(message);
    }
}

/// What was found in place of a settings file.
enum Found {
    Settings(Box<AppConfig>),
    Nothing,
    Unusable(Problem),
}

enum Problem {
    /// There, but not readable at the moment.
    Locked(String),
    Damaged(String),
}

type Reader = fn(&str) -> Result<Parsed, String>;

/// Where settings may be, best first.
const FILES: [(&str, Reader); 2] = [(MAIN_FILE, from_toml), (SPARE_FILE, from_json)];

fn load(dir: &Path, warning: &WarningSlot) -> AppConfig {
    let mut problems = Vec::new();
    if let Some(cfg) = first_usable(dir, &mut problems) {
        mark_unread(dir, false);
        return cfg;
    }
    start_over(dir, &problems, warning)
}

/// The first file that can be used. Notes what was wrong with the ones before
/// it.
fn first_usable(dir: &Path, problems: &mut Vec<(&'static str, Problem)>) -> Option<AppConfig> {
    for (name, parse) in FILES {
        match look_at(dir, name, parse) {
            Found::Settings(cfg) => {
                for (bad, problem) in problems.iter() {
                    let what = match problem {
                        Problem::Damaged(reason) => format!("is damaged ({reason})"),
                        Problem::Locked(reason) => format!("could not be read ({reason})"),
                    };
                    crate::log::warn(LOG, &format!("{bad} {what}; settings taken from {name}"));
                }
                return Some(*cfg);
            }
            Found::Nothing => {}
            Found::Unusable(problem) => problems.push((name, problem)),
        }
    }
    None
}

fn any_locked(problems: &[(&str, Problem)]) -> bool {
    problems.iter().any(|(_, problem)| matches!(problem, Problem::Locked(_)))
}

/// No file helps, so the defaults it is. They are only saved when that cannot
/// cost the user anything.
fn start_over(dir: &Path, problems: &[(&str, Problem)], warning: &WarningSlot) -> AppConfig {
    let defaults = AppConfig::default();
    for (name, problem) in problems {
        if let Problem::Locked(reason) = problem {
            warning.report(format!(
                "{name} could not be read ({reason}); it was left as it is and default settings are used for now."
            ));
        }
    }
    let locked = any_locked(problems);
    mark_unread(dir, locked);
    if !locked {
        set_damaged_aside(dir, problems, warning);
        // Without a file the next start simply tries again.
        let _ = defaults.save_to_dir(dir);
    }
    defaults
}

fn set_damaged_aside(dir: &Path, problems: &[(&str, Problem)], warning: &WarningSlot) {
    for (name, problem) in problems {
        if let Problem::Damaged(reason) = problem {
            warning.report(set_aside(dir, name, reason));
        }
    }
}

/// Renames a damaged file so its content can still be rescued by hand.
/// Returns what to tell the user.
fn set_aside(dir: &Path, name: &str, reason: &str) -> String {
    let now = crate::win_ffi::unix_now_secs();
    let backup = dir.join(format!("{name}.bad.{now}"));
    match fs::rename(dir.join(name), &backup) {
        Ok(()) => format!(
            "{name} failed to parse ({reason}); backed up to {} and reset to defaults.",
            backup.display()
        ),
        Err(err) => format!(
            "{name} failed to parse ({reason}); it could not be backed up ({err}) and was reset to defaults."
        ),
    }
}

fn look_at(dir: &Path, name: &str, parse: Reader) -> Found {
    let bytes = match read_patiently(&dir.join(name)) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Found::Nothing,
        Err(err) => return Found::Unusable(Problem::Locked(err.to_string())),
    };
    let parsed = std::str::from_utf8(&bytes)
        .map_err(|err| err.to_string())
        // Some editors put an invisible mark at the start.
        .and_then(|text| parse(text.trim_start_matches('\u{feff}')));
    match parsed {
        Ok(parsed) => {
            log_reset_keys(name, &parsed.reset_keys);
            Found::Settings(Box::new(parsed.config))
        }
        Err(reason) => Found::Unusable(Problem::Damaged(reason)),
    }
}

/// Another program often has the file open for only a moment.
fn read_patiently(path: &Path) -> io::Result<Vec<u8>> {
    for _ in 0..RETRIES {
        match fs::read(path) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => thread::sleep(RETRY_PAUSE),
            done => return done,
        }
    }
    fs::read(path)
}

fn log_reset_keys(name: &str, keys: &[String]) {
    if !keys.is_empty() {
        let keys = keys.join(", ");
        crate::log::warn(
            LOG,
            &format!("{name} has values that cannot be used; back to default: {keys}"),
        );
    }
}

#[cfg(test)]
mod tests;
