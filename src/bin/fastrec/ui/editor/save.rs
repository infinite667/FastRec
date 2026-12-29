//! Saving an edit, in the background and without any questions. The finished
//! file becomes a clip in Projects and lies on the clipboard; the original stays.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;

use egui::Id;
use fastrec::editor::render::{render as render_video, Options, CANCELLED};
use fastrec::config::{LibrarySettings, VideoCodec};
use fastrec::library::Made;
use fastrec::ui_kit::{ConfirmDialog, DialogOutcome};

use super::Editor;
use crate::state::{add_to_library, FastRecUiState, Kept};
use crate::ui::tr_ui;

/// Looks like the original next to it, without getting several times as big.
const QUALITY: u8 = 22;

/// An edit being made into a file: one of the editor, or a clip cut in the viewer.
pub(crate) struct SaveJob {
    pub(crate) progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
    rx: Receiver<Result<Kept, String>>,
}

impl SaveJob {
    /// Does `work` in the background. Whatever happens, one result arrives.
    pub(crate) fn start(ctx: &egui::Context, work: impl FnOnce(&AtomicU32, &AtomicBool) -> Result<Kept, String> + Send + 'static) -> Self {
        let (progress, cancel) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicBool::new(false)));
        let (tx, rx) = mpsc::channel();
        let job = Self { progress: progress.clone(), cancel: cancel.clone(), rx };
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            // Games come first.
            fastrec::win_ffi::lower_thread_priority();
            let _ = tx.send(work(&progress, &cancel));
            ctx.request_repaint();
        });
        job
    }

    #[cfg(test)]
    pub(crate) fn for_tests() -> Self {
        // The other end stays open, or the job would count as ended.
        let (tx, rx) = mpsc::channel();
        std::mem::forget(tx);
        Self { progress: Arc::default(), cancel: Arc::default(), rx }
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
    state.editor_save = None;
    let (text, longer) = told(done);
    state.banner = Some((text, now + longer));
}

/// What is said about a save, and for how much longer than usual.
fn told(done: Result<Kept, String>) -> (String, f64) {
    let text = match done {
        Ok(kept) if kept.saved && kept.on_clipboard => "Edited clip copied and saved in Projects".to_owned(),
        Ok(kept) if kept.saved => "Saved in Projects".to_owned(),
        // The next look through the clips folder finds it.
        Ok(kept) if Made::of(&kept.path).is_some() => {
            let name = kept.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            return (format!("{} {name}", tr_ui("Saved, but not in the library yet:")), 4.0);
        }
        Ok(_) => "Edited clip copied but not saved in Projects".to_owned(),
        Err(e) if e == CANCELLED => "Stopped".to_owned(),
        Err(e) => format!("Could not save the edit: {e}"),
    };
    (text, 0.0)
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
        if name.ends_with(".mp4.part") {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

/// Named as the edit is, else like its first clip.
fn file_name(name: &str, source: &Path) -> String {
    match name.trim() {
        "" => source.file_stem().map_or_else(|| "clip".to_owned(), |s| s.to_string_lossy().into_owned()),
        name => name.to_owned(),
    }
}

/// How an edit of a clip is written: like the clip.
pub(in crate::ui) fn options_for(codec: &str, longest_side: u32) -> Options {
    let codec = format_for(codec, longest_side, fastrec::capture::plays_hevc());
    Options { codec, quality: QUALITY, outro: true, ..Options::default() }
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

fn start(ctx: &egui::Context, e: &Editor, library: &LibrarySettings) -> Result<SaveJob, String> {
    let name = file_name(&e.name, Path::new(&e.clip.file));
    let out = Made::Edited.new_file(Path::new(&library.folder), &name, "")?;
    // Empty means: named by its game, shown as "Untitled".
    let title = e.name.trim().to_owned();
    let (source_id, project) = (e.clip.id, e.h.now().clone());
    let (w, h) = project.canvas();
    let o = options_for(&e.clip.codec, w.max(h));
    Ok(SaveJob::start(ctx, move |progress, cancel| {
        if let Some(dir) = out.parent() {
            clean_up(dir);
        }
        let bytes = render_video(&project, &out, o, progress, cancel)?;
        let on_clipboard = fastrec::win_ffi::copy_file_to_clipboard(&out.to_string_lossy());
        let saved = add_to_library(&out, source_id, &title, &[]);
        Ok(Kept { path: out, bytes, on_clipboard, saved })
    }))
}

/// Saves the edit as it is, with the outro behind it: the format, size and frame rate of the clip, and a
/// quality that looks the same. There is nothing to choose.
pub(super) fn save(ctx: &egui::Context, e: &mut Editor, state: &mut FastRecUiState) {
    if state.editor_save.is_some() || e.h.now().is_empty() {
        return;
    }
    e.preview.pause();
    state.banner = None;
    match start(ctx, e, &state.snapshot.config.library) {
        Ok(job) => state.editor_save = Some(job),
        Err(e) => state.banner = Some((format!("Could not save the edit: {e}"), ctx.input(|i| i.time))),
    }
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
    fn a_save_says_where_the_clip_is() {
        let kept = |path: &str, on_clipboard, saved| Ok(Kept { path: path.into(), bytes: 1, on_clipboard, saved });
        let there = r"D:\Clips\Projects\EDITED\a.mp4";
        assert_eq!(told(kept(there, true, true)).0, "Edited clip copied and saved in Projects");
        assert_eq!(told(kept(there, false, true)).0, "Saved in Projects");
        assert!(told(kept(there, true, false)).0.ends_with("a.mp4"));
        assert_eq!(told(kept(r"C:\Temp\a.mp4", true, false)).0, "Edited clip copied but not saved in Projects");
        assert_eq!(told(Err(CANCELLED.to_owned())).0, "Stopped");
        assert_eq!(told(Err("locked".to_owned())).0, "Could not save the edit: locked");
    }

    #[test]
    fn the_file_is_called_like_the_edit() {
        let source = Path::new("D:/Clips/Doom/a.mp4");
        assert_eq!(file_name(" Best jump ", source), "Best jump");
        assert_eq!(file_name(" ", source), "a");
    }
}
