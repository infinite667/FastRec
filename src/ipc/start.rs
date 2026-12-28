//! Makes sure the recorder is running.

use std::process::Command;
use std::time::{Duration, Instant};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ACCESS_DENIED};
use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};

use super::{send_request, Request};

/// The mutex that a running recorder holds. One for tests has its own.
pub fn recorder_mutex(scripted: bool) -> PCWSTR {
    if scripted {
        w!("Local\\FastRecCaptureDaemonSingleton-Dev")
    } else {
        w!("Local\\FastRecCaptureDaemonSingleton")
    }
}

/// Whether a recorder runs, even if it does not answer yet.
pub fn is_recorder_running() -> bool {
    // SAFETY: only asks; the handle is closed at once.
    unsafe {
        match OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, recorder_mutex(crate::scripted::alone())) {
            Ok(held) => CloseHandle(held).is_ok(),
            // It runs with more rights than we do.
            Err(_) => GetLastError() == ERROR_ACCESS_DENIED,
        }
    }
}

/// Starts the recorder if there is none, and waits until it answers. Can take
/// seconds.
pub fn ensure_daemon_running() {
    let answers = || send_request(&Request::State).is_ok_and(|reply| reply.state.is_some());
    if answers() {
        return;
    }
    if !is_recorder_running() {
        let recorder = std::env::current_exe().ok().map(|me| me.with_file_name(super::RECORDER_EXE)).filter(|p| p.exists());
        let Some(recorder) = recorder else { return };
        if let Err(e) = Command::new(recorder).spawn() {
            crate::log::error("ipc", &format!("the recorder could not be started: {e}"));
            return;
        }
    }
    let end = Instant::now() + Duration::from_secs(15);
    while !answers() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
}
