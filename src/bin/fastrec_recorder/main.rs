//! The recorder: runs without a window next to games, keeps the last moments
//! in memory and saves them when asked.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio_loop;
#[cfg(feature = "auto-clips")]
mod auto_clips;
mod capture_loop;
mod core;
mod crash;
mod discord;
mod game_keys;
mod games;
mod hardware;
mod hotkeys;
mod lifecycle;
mod menu;
mod recording;
mod requests;
mod saving;
#[cfg(feature = "auto-clips")]
mod screen_words;
mod screenshot;
mod shrink;
mod snip;
mod talk_key;
#[cfg(test)]
mod testing;
mod tray;
mod upkeep;
mod window;

// Many modules begin with `use super::*`, so what they share is imported here.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, POINT};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{GetMessagePos, WM_APP};

use fastrec::audio::{
    enumerate_active_audio_apps, enumerate_input_devices, enumerate_output_devices, play,
    AudioCaptureManager, Chime,
};
use fastrec::capture::{GpuCapturePipeline, HardwareInfo, Source};
use fastrec::config::{AppConfig, VideoCodec};
use fastrec::discord_rpc::DiscordRpcClient;
use fastrec::game_detector::is_window_alive;
use fastrec::ipc::Reply;
use fastrec::library::{import_external_clips, total_disk_usage_bytes, ClipLibrary};
use fastrec::pace::Pacer;
use fastrec::recorder::RecordingSpooler;
use fastrec::ring_buffer::{EncodedPacket, Overflow, Room, StreamFormat};
use fastrec::win_ffi::{
    parse_hotkey_combo, qpc_now_100ns, to_wide_null, unix_now_secs,
};

use self::audio_loop::*;
use self::capture_loop::*;
use self::core::*;
use self::discord::*;
use self::games::*;
use self::hardware::*;
use self::hotkeys::*;
use self::lifecycle::*;
use self::recording::*;
use self::requests::*;
use self::saving::*;
#[cfg(feature = "auto-clips")]
use self::screen_words::{ScreenWords, WORDS_PENDING, WORDS_REQUESTED};
use self::screenshot::*;
use self::tray::*;

/// The one thread whose failures the user is told about.
const CAPTURE: &str = "capture";
/// Until the capture lets go of the recording. A driver may never return.
const CAPTURE_ENDS_WITHIN: Duration = Duration::from_secs(10);
const THREADS_END_WITHIN: Duration = Duration::from_secs(5);
const SAVES_END_WITHIN: Duration = Duration::from_secs(120);

fn main() {
    fastrec::win_ffi::harden_dll_search_order();
    fastrec::win_ffi::enable_per_monitor_dpi_awareness();
    if fastrec::screenshot::app::is_asked(std::env::args().skip(1)) {
        return fastrec::screenshot::app::pass_on(std::env::args().skip(1));
    }

    // A scripted run stays beside the installed recorder and changes nothing
    // on the PC.
    let scripted = fastrec::scripted::alone();
    let restarted = crash::was_restarted();
    let Some(_only_one) = OnlyOne::claim(scripted, restarted) else { return };

    fastrec::log::install_panic_hook("fastrec-recorder");
    fastrec::log::starting();
    crash::restart_after_crash();

    let core = Arc::new(Mutex::new(DaemonCore::new()));
    let stop = Arc::new(AtomicBool::new(false));
    // On this thread, because the hook needs a message loop.
    let hook = fastrec::game_detector::install_foreground_hook(|| GAME_CHANGE.wake());
    if hook.is_none() {
        fastrec::log::warn("daemon", "no foreground hook; games are found a little later");
    }

    let threads = Threads::start(&core, &stop);
    if let Err(e) = tray::run(&core) {
        fastrec::log::error("daemon", &format!("exit: {e}"));
    }
    drop(hook);
    shut_down(&core, &stop, threads);
    fastrec::log::info("daemon", "fastrec-recorder exited cleanly");
}

/// The named mutex that keeps a second recorder away. Setup and the window look
/// for its name.
struct OnlyOne(HANDLE);

impl OnlyOne {
    /// `None` if another recorder has it. After a crash the old one gets ten
    /// seconds to go.
    fn claim(scripted: bool, restarted: bool) -> Option<Self> {
        let name = fastrec::ipc::recorder_mutex(scripted);
        let tries = if restarted { 100 } else { 1 };
        for n in 0..tries {
            if n > 0 {
                thread::sleep(Duration::from_millis(100));
            }
            if let Some(claimed) = Self::try_claim(name) {
                return Some(claimed);
            }
        }
        None
    }

    fn try_claim(name: PCWSTR) -> Option<Self> {
        use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
        // SAFETY: the name is a text of ours that ends with 0. The error is
        // read before anything else can change it. Access denied means that a
        // recorder running as admin has the mutex.
        unsafe {
            let mutex = windows::Win32::System::Threading::CreateMutexW(
                None,
                true,
                name,
            );
            let existed = GetLastError() == ERROR_ALREADY_EXISTS;
            let claimed = Self(mutex.ok()?);
            (!existed).then_some(claimed)
        }
    }
}

impl Drop for OnlyOne {
    fn drop(&mut self) {
        // SAFETY: the handle is ours and used nowhere else.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

struct Threads {
    /// They can put something into a recording, so they end first.
    recording: Vec<thread::JoinHandle<()>>,
    others: Vec<thread::JoinHandle<()>>,
}

impl Threads {
    fn start(core: &Core, stop: &Arc<AtomicBool>) -> Self {
        // Listed before anything can record, or a new recording would be
        // taken for an interrupted one.
        let interrupted = hold(core).unfinished_recordings();

        let always = |name: &'static str, work: fn(&Core, &Arc<AtomicBool>)| {
            let (core, stop) = (core.clone(), stop.clone());
            spawn(name, move || {
                let tell = || {
                    if name == CAPTURE {
                        hold(&core).push_event("The capture failed and is started again");
                    }
                };
                supervise(name, &stop, || work(&core, &stop), tell);
            })
        };

        let recording = [
            always(CAPTURE, run_capture_loop),
            always("game watch", |core, stop| run_foreground_poll_loop(core, stop)),
        ];
        let mut others = vec![
            always("upkeep", |core, stop| upkeep::run_upkeep(core, stop)),
            always("shrink", |core, stop| shrink::run_shrink_loop(core, stop)),
            always("discord", |core, stop| run_discord_rpc_loop(core, stop)),
            #[cfg(feature = "auto-clips")]
            always("auto clips", |core, stop| auto_clips::run_auto_clips_loop(core, stop)),
            always("pipe", serve_pipe),
            always("graphics cards", watch_hardware),
        ];
        let (shared, stopping) = (core.clone(), stop.clone());
        others.push(spawn("recovery", move || {
            recover_recordings(&shared, interrupted, &stopping);
        }));
        Self {
            recording: recording.into_iter().flatten().collect(),
            others: others.into_iter().flatten().collect(),
        }
    }
}

fn serve_pipe(core: &Core, stop: &Arc<AtomicBool>) {
    let name = fastrec::ipc::pipe_name();
    fastrec::ipc::run_pipe_server(name, stop, |request| handle_ipc_request(request, core));
}

/// One missing thread is no reason to end the recorder.
fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> Option<thread::JoinHandle<()>> {
    thread::Builder::new()
        .name(name.to_owned())
        .spawn(work)
        .inspect_err(|e| fastrec::log::error("daemon", &format!("no thread for '{name}': {e}")))
        .ok()
}

/// Ends everything without losing a recording or a clip.
fn shut_down(core: &Core, stop: &AtomicBool, threads: Threads) {
    crash::ENDING.store(true, Ordering::Release);
    hold(core).shutting_down = true;
    stop_workers(stop);
    if !join_all(threads.recording, CAPTURE_ENDS_WITHIN) {
        fastrec::log::warn("daemon", "the capture does not end; going on without it");
    }
    let spooler = stop_recording_locked(&mut hold(core));
    if let Some(spooler) = spooler {
        finish_in_background(core, spooler);
    }
    join_all(threads.others, THREADS_END_WITHIN);
    let background = hold(core).background.clone();
    if !background.wait_idle(SAVES_END_WITHIN) {
        fastrec::log::warn("daemon", "Finalizer timed out during shutdown");
    }
}
