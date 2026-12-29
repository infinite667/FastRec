#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod art;
#[cfg(any(debug_assertions, feature = "dev"))]
mod dev;
#[cfg(not(any(debug_assertions, feature = "dev")))]
#[path = "no_dev.rs"]
mod dev;
mod game_icon;
mod host;
mod newest_first;
mod state;
mod ui;
mod window_place;

use fastrec::win_ffi;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if fastrec::read_text::by_app::answer(&args) || fastrec::transcoder::by_app::answer(&args) {
        return;
    }
    dev::boot_mark("main");
    let scripted = dev::window_pos().is_some();
    if scripted {
        fastrec::audio::out::SILENT.store(true, Ordering::Relaxed);
    }
    win_ffi::wait_for_the_old_window(&args);
    let role = match photo_to_edit(&args) {
        Some(path) => Role::Photo(path),
        None if scripted || win_ffi::become_the_window() => Role::Window,
        None => return,
    };
    fastrec::log::install_panic_hook("ui");
    fastrec::log::starting();
    std::thread::spawn(|| {
        let mut health = fastrec::health::Health::default();
        loop {
            std::thread::sleep(std::time::Duration::from_secs(60));
            health.look(String::new);
        }
    });
    app::run(role, scripted, setup_step(&args));
}

/// What this process is for.
pub(crate) enum Role {
    /// Shows its window right away.
    Window,
    /// Only the photo editor, beside whatever else is open.
    Photo(PathBuf),
}

/// `--photo <file>`, from the card after a screenshot.
fn photo_to_edit(args: &[String]) -> Option<PathBuf> {
    let at = args.iter().position(|a| a == fastrec::photo::PHOTO_ARG)?;
    args.get(at + 1).map(PathBuf::from).filter(|path| path.is_file())
}

/// The step asked for with `--onboarding` or `--onboarding=N`.
fn setup_step(args: &[String]) -> Option<usize> {
    args.iter().find_map(|arg| {
        let rest = arg.strip_prefix("--onboarding")?;
        if rest.is_empty() {
            return Some(0);
        }
        rest.strip_prefix('=').map(|n| n.parse().unwrap_or(0))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_photo_has_to_exist() {
        let photo = |args: &[&str]| photo_to_edit(&args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>());
        let here = std::env::current_exe().unwrap();
        assert_eq!(photo(&["--photo", &here.to_string_lossy()]), Some(here));
        assert_eq!(photo(&["--photo", "C:/no/such.png"]), None);
        assert_eq!(photo(&["--photo"]), None);
    }

    #[test]
    fn setup_argument() {
        let step = |arg: &str| setup_step(&["--other".into(), arg.into()]);
        assert_eq!(step("--onboarding"), Some(0));
        assert_eq!(step("--onboarding=3"), Some(3));
        assert_eq!(step("--onboarding=x"), Some(0));
        assert_eq!(step("--onboardings"), None);
        assert_eq!(step("onboarding"), None);
    }
}
