//! Saving an edit, in the background and without any questions. The finished
//! file becomes a new clip; the original stays.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;

use egui::Id;
use fastrec::editor::render::{render as render_video, Options, CANCELLED};
use fastrec::ipc::Request;
use fastrec::config::{LibrarySettings, VideoCodec};
use fastrec::library::Layout;
use fastrec::ui_kit::{ConfirmDialog, DialogOutcome};

use super::Editor;
use crate::state::FastRecUiState;
use crate::ui::tr_ui;

/// Looks like the original next to it, without getting several times as big.
const QUALITY: u8 = 22;

/// An edit being made into a file.
pub(crate) struct SaveJob {
    pub(crate) progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
    rx: Receiver<Result<u64, String>>,
    out: PathBuf,
}

impl SaveJob {
    #[cfg(test)]
    pub(crate) fn for_tests() -> Self {
        // The other end stays open, or the job would count as ended.
        let (tx, rx) = mpsc::channel();
        std::mem::forget(tx);
        Self { progress: Arc::default(), cancel: Arc::default(), rx, out: PathBuf::new() }
    }

    pub(crate) fn stop(&self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl Drop for SaveJob {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Looks whether the running job is done and adds its clip to the library.
pub(super) fn poll(state: &mut FastRecUiState, now: f64) {
    let Some(job) = &state.editor_save else { return };
    let done = match job.rx.try_recv() {
        Ok(r) => r,
        Err(mpsc::TryRecvError::Empty) => return,
        Err(_) => Err("it stopped unexpectedly".to_owned()),
    };
    let Some(job) = state.editor_save.take() else { return };
    match done {
        Ok(_) => state.banner = Some(("Your edit is in the library".to_owned(), now)),
        Err(e) if e == NOT_ADDED => {
            let name = job.out.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            state.banner = Some((format!("{} {name}", tr_ui(NOT_ADDED)), now + 4.0));
        }
        Err(e) if e == CANCELLED => state.banner = Some(("Stopped".to_owned(), now)),
        Err(e) => state.banner = Some((format!("Could not save the edit: {e}"), now)),
    }
}

/// Closing the window would end a running save. Keeps it open and asks.
pub(in crate::ui) fn hold_close(ctx: &egui::Context, state: &FastRecUiState) -> bool {
    if state.editor_save.is_none() {
        return false;
    }
    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
    ctx.data_mut(|d| d.insert_temp(Id::new(ASK), true));
    true
}

const ASK: &str = "editor_close_while_saving";

/// The question about closing while an edit is saved is on the screen.
pub(in crate::ui) fn asks_to_close(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp(Id::new(ASK))).unwrap_or(false)
}

pub(in crate::ui) fn render_close_question(ctx: &egui::Context, state: &mut FastRecUiState) {
    let ask = Id::new(ASK);
    if !asks_to_close(ctx) {
        return;
    }
    let outcome = ConfirmDialog::new(ask, tr_ui("Close without saving your edit?"), tr_ui("It is still being saved. Wait a moment, or stop it and close. The edit itself is kept."))
        .confirm(tr_ui("Stop and close"))
        .cancel(tr_ui("Keep saving"))
        .destructive()
        .show(ctx);
    // Finished while the question was up: nothing left to ask.
    let done = state.editor_save.is_none();
    if outcome == DialogOutcome::Confirmed {
        state.editor_save = None;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
    if done || outcome != DialogOutcome::Open {
        ctx.data_mut(|d| d.remove::<bool>(ask));
        state.frame.may_close &= !done && outcome == DialogOutcome::Confirmed;
    }
}

/// Removes what a save left behind when the app was ended in the middle.
fn clean_up(dir: &Path) {
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = f.file_name().to_string_lossy().into_owned();
        if name.contains("_edit_") && name.ends_with(".mp4.part") {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

/// The video is done but could not be registered; the next look through the
/// clips folder finds it.
const NOT_ADDED: &str = "Saved, but not in the library yet:";

/// Tells the recorder about the finished file. It may be restarting: tries for
/// a while.
fn add_to_library(req: &Request) -> Result<(), String> {
    for _ in 0..15 {
        match fastrec::ipc::send_request(req) {
            Ok(r) if r.ok => return Ok(()),
            Ok(r) => {
                fastrec::log::warn("editor", &format!("not added to the library: {}", r.message.unwrap_or_default()));
                break;
            }
            Err(_) => std::thread::sleep(std::time::Duration::from_secs(2)),
        }
    }
    Err(NOT_ADDED.to_owned())
}

/// A free name next to the original. What was made of pictures goes to the clips
/// without a game.
fn out_path(source: &Path, clips_folder: &Path, layout: Layout) -> PathBuf {
    let stem = source.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "clip".to_owned());
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let name = format!("{stem}_edit_{secs}.mp4");
    if fastrec::editor::media::is_picture(source) {
        return layout.dir(clips_folder, None, "Desktop").join(name);
    }
    source.with_file_name(name)
}

/// The same format as the clip, so it plays wherever that does. Very wide
/// pictures do not fit into H.264: they become HEVC, or smaller where Windows
/// can't play that.
fn format_for(clip: &str, longest_side: u32, plays_hevc: bool) -> VideoCodec {
    match clip {
        "AV1" => VideoCodec::Av1,
        "H.264" if longest_side <= 4096 => VideoCodec::H264,
        _ if plays_hevc => VideoCodec::Hevc,
        _ => VideoCodec::H264,
    }
}

fn start(ctx: &egui::Context, e: &Editor, library: &LibrarySettings) -> SaveJob {
    let (progress, cancel) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicBool::new(false)));
    let (tx, rx) = mpsc::channel();
    let out = out_path(Path::new(&e.clip.file), Path::new(&library.folder), library.layout());
    // Empty means: named by its game, shown as "Untitled".
    let title = e.name.trim().to_owned();
    let job = SaveJob { progress: progress.clone(), cancel: cancel.clone(), rx, out: out.clone() };
    let add = Request::AddEdited { path: out.to_string_lossy().into_owned(), source_id: e.clip.id, title };
    let (project, ctx) = (e.h.now().clone(), ctx.clone());
    let (w, h) = project.canvas();
    let codec = format_for(&e.clip.codec, w.max(h), fastrec::capture::plays_hevc());
    let o = Options { codec, quality: QUALITY, ..Options::default() };
    std::thread::spawn(move || {
        // Games come first.
        fastrec::win_ffi::lower_thread_priority();
        if let Some(dir) = out.parent() {
            let _ = std::fs::create_dir_all(dir);
            clean_up(dir);
        }
        let r = render_video(&project, &out, o, &progress, &cancel);
        let r = r.and_then(|n| add_to_library(&add).map(|()| n));
        let _ = tx.send(r);
        ctx.request_repaint();
    });
    job
}

/// Saves the edit as it is: the format, size and frame rate of the clip, and a
/// quality that looks the same. There is nothing to choose.
pub(super) fn save(ctx: &egui::Context, e: &mut Editor, state: &mut FastRecUiState) {
    if state.editor_save.is_some() || e.h.now().is_empty() {
        return;
    }
    e.preview.pause();
    state.editor_save = Some(start(ctx, e, &state.snapshot.config.library));
    state.banner = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edit_plays_on_this_pc() {
        assert_eq!(format_for("H.264", 1920, true), VideoCodec::H264);
        assert_eq!(format_for("H.264", 5120, true), VideoCodec::Hevc);
        assert_eq!(format_for("H.264", 5120, false), VideoCodec::H264);
        assert_eq!(format_for("HEVC", 1920, true), VideoCodec::Hevc);
        assert_eq!(format_for("HEVC", 1920, false), VideoCodec::H264, "also when only the file of a project is known");
        assert_eq!(format_for("AV1", 1920, false), VideoCodec::Av1);
    }

    #[test]
    fn videos_of_pictures_do_not_go_among_the_screenshots() {
        let clips = Path::new("D:/Clips");
        let of = |file: &str| out_path(Path::new(file), clips, Layout::ByGame).parent().unwrap().to_owned();
        assert_eq!(of("D:/Clips/Doom/a.mp4"), Path::new("D:/Clips/Doom"));
        assert_eq!(of("D:/Clips/Screenshots/a.png"), Path::new("D:/Clips/Desktop"));
    }
}
