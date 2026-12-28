//! Opening the window (`fastrec.exe`), as fast as possible. Starting a program
//! can take seconds while the virus scanner looks at a new version, so it never
//! happens on the thread with the tray icon and the hotkeys.

use std::process::Command;
use std::sync::atomic::AtomicBool;

use super::lifecycle::Claim;

/// A click opens the existing window or starts one off the tray thread.
pub(super) fn open() {
    static OPENING: AtomicBool = AtomicBool::new(false);
    let Some(opening) = Claim::take(&OPENING) else { return };
    std::thread::spawn(move || {
        let _opening = opening;
        if !fastrec::win_ffi::show_existing_window() {
            let started = std::env::current_exe()
                .and_then(|me| Command::new(me.with_file_name("fastrec.exe")).spawn());
            match started {
                Ok(child) => fastrec::win_ffi::allow_foreground(child.id()),
                Err(e) => fastrec::log::error("daemon", &format!("the window could not be started: {e}")),
            }
        }
    });
}

/// The whole app ends: the window closes too.
pub(super) fn quit() {
    if fastrec::win_ffi::is_fastrec_ui_open() {
        fastrec::win_ffi::quit_window();
    }
}
