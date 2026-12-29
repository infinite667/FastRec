//! Longer work in the background: updates, edited copies, compressing.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fastrec::editor::outro;
use fastrec::editor::render::Options;
use fastrec::ipc::ClipChange;
use fastrec::library::{ClipRecord, Made};
use fastrec::remuxer::{kept_bookmarks, ClipEditSpec};
use fastrec::transcoder::{CompressOptions, KEEP};
use fastrec::updater::ReleaseInfo;

use super::{AskOriginal, FastRecUiState, Keep, Kept, MadeBefore, UpdateStatus};

const LOOK_FOR_UPDATES_EVERY: Duration = Duration::from_secs(4 * 60 * 60);

/// `None` while the thread is still busy; a thread that died counts as an error.
fn finished<T>(rx: &Receiver<Result<T, String>>) -> Option<Result<T, String>> {
    match rx.try_recv() {
        Ok(result) => Some(result),
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Disconnected) => Some(Err("it stopped unexpectedly".to_owned())),
    }
}

/// Starts an installer that was downloaded and checked.
pub(super) type Starter = Box<dyn FnOnce() -> Result<(), String> + Send>;

pub(super) struct Updates {
    pub(super) last_check: Instant,
    /// The user asked, so also tell them when there is nothing new.
    pub(super) manual: bool,
    /// It installs itself, so it also waits until the user does nothing with a clip.
    pub(super) by_itself: bool,
    pub(super) check: Option<Receiver<Result<Option<ReleaseInfo>, String>>>,
    /// The download that is running.
    pub(super) install: Option<(ReleaseInfo, Receiver<Result<Starter, String>>)>,
    /// Downloaded, and waiting for a moment when nothing gets lost.
    pub(super) ready: Option<(ReleaseInfo, Starter)>,
}

impl Updates {
    pub(super) fn new() -> Self {
        Self {
            last_check: Instant::now(),
            manual: false,
            by_itself: false,
            check: None,
            install: None,
            ready: None,
        }
    }
}

/// Not in tests: the one of the user is none of our business.
fn photo_window_is_open() -> bool {
    !cfg!(test) && fastrec::photo::window_is_open()
}

impl FastRecUiState {
    pub fn trigger_update_check(&mut self, manual: bool) {
        // A look at the server must not hide a download that is running.
        if matches!(self.settings.update, UpdateStatus::Downloading(_)) {
            return;
        }
        if self.updates.check.is_some() {
            self.updates.manual |= manual;
            return;
        }
        let (tx, rx) = channel();
        let waker = self.waker.clone();
        thread::spawn(move || {
            fastrec::updater::remove_old_downloads();
            // Nobody listens any more once the window is gone.
            let _ = tx.send(fastrec::updater::check_latest_release());
            waker.wake();
        });
        self.updates.last_check = Instant::now();
        self.updates.manual = manual;
        self.updates.check = Some(rx);
        self.settings.update = UpdateStatus::Checking;
    }

    pub fn start_update_install(&mut self, info: ReleaseInfo) {
        // Who asks for it does not wait for it.
        self.updates.by_itself = false;
        self.install_update(info, false);
    }

    fn install_update(&mut self, info: ReleaseInfo, by_itself: bool) {
        if self.updates.install.is_some() || self.updates.ready.is_some() {
            return;
        }
        self.updates.by_itself = by_itself;
        let (tx, rx) = channel();
        let (wanted, waker) = (info.clone(), self.waker.clone());
        thread::spawn(move || {
            let checked = fastrec::updater::download_installer(&wanted);
            let _ = tx.send(checked.map(|installer| -> Starter { Box::new(move || {
                fastrec::updater::note_tried(&wanted.version);
                installer.start()
            }) }));
            waker.wake();
        });
        self.updates.install = Some((info.clone(), rx));
        self.settings.update = UpdateStatus::Downloading(info);
    }

    pub(super) fn poll_updates(&mut self) {
        if self.update_check_due() {
            self.trigger_update_check(false);
        }
        self.take_update_check();
        self.take_download();
        if self.start_ready_update() {
            // The installer replaces this program and waits for it to end.
            crate::ui::editor::keep_draft(self);
            std::process::exit(0);
        }
    }

    pub(super) fn update_check_due(&self) -> bool {
        use UpdateStatus::*;
        matches!(self.settings.update, Idle | UpToDate | CheckFailed(_))
            && self.updates.last_check.elapsed() >= LOOK_FOR_UPDATES_EVERY
    }

    pub(super) fn take_update_check(&mut self) {
        let Some(result) = self.updates.check.as_ref().and_then(finished) else {
            return;
        };
        self.updates.check = None;
        // An install may have been started in the meantime; it goes first.
        if self.settings.update != UpdateStatus::Checking {
            return;
        }
        self.settings.update = match result {
            Ok(Some(info)) if !self.updates.manual && self.snapshot.config.app.auto_update && !fastrec::updater::was_tried(&info.version) => {
                self.install_update(info, true);
                return;
            }
            Ok(Some(info)) => UpdateStatus::Available(info),
            _ if !self.updates.manual => UpdateStatus::Idle,
            Ok(None) => UpdateStatus::UpToDate,
            Err(error) => UpdateStatus::CheckFailed(error),
        };
    }

    pub(super) fn take_download(&mut self) {
        let Some(result) = self
            .updates
            .install
            .as_ref()
            .and_then(|(_, rx)| finished(rx))
        else {
            return;
        };
        let Some((info, _)) = self.updates.install.take() else {
            return;
        };
        match result {
            Ok(start) => self.updates.ready = Some((info, start)),
            Err(error) => self.update_failed(info, error),
        }
    }

    fn update_failed(&mut self, info: ReleaseInfo, error: String) {
        if matches!(&self.settings.update, UpdateStatus::Downloading(current) if *current == info) {
            self.settings.update = UpdateStatus::Error(info, error);
        }
    }

    /// What an update that is ready waits for, in English. The installer ends
    /// this program, and with it whatever is under way.
    pub fn update_waits_for(&self) -> Option<&'static str> {
        self.updates.ready.as_ref()?;
        if self.editor_save.is_some() || self.waiting.compress.is_some() {
            return Some("Waits until your video is saved.");
        }
        let recording = &self.snapshot.recording;
        if recording.on || recording.countdown > 0 {
            return Some("Waits until your recording is stopped.");
        }
        let in_use = self.snapshot.capture.game.is_some() || self.editor.is_some() || self.viewer.clip.is_some();
        if self.updates.by_itself && in_use {
            return Some("Waits until your game and the clip are closed.");
        }
        let changed = self.photo.as_ref().is_some_and(|photo| photo.is_changed());
        (changed || photo_window_is_open()).then_some("Waits until the screenshot editor is closed. Keep FastRec open.")
    }

    /// True when the installer runs and this program has to go.
    pub(super) fn start_ready_update(&mut self) -> bool {
        if self.updates.ready.is_none() || self.update_waits_for().is_some() {
            return false;
        }
        // Over in a moment.
        if self.is_sending() || self.waiting.export.is_some() {
            return false;
        }
        let Some((info, start)) = self.updates.ready.take() else {
            return false;
        };
        match start() {
            Ok(()) => true,
            Err(error) => {
                self.update_failed(info, error);
                false
            }
        }
    }
}

pub(super) struct RunningExport {
    pub(super) cancel: Arc<AtomicBool>,
    pub(super) result: Receiver<Result<Kept, String>>,
    pub(super) order: Order,
}

/// What is compressed, and what comes after it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Order {
    pub(super) clip_id: i64,
    /// All that the result depends on.
    pub(super) key: String,
    /// The result lacks a part or a sound of the original.
    pub(super) less: bool,
    /// Asks whether the original goes. Not after a mere Copy.
    pub(super) ask: bool,
}

#[derive(Default)]
pub(super) struct ExportJobs {
    pub(super) running: Option<RunningExport>,
    /// The newest thread, which may still be busy stopping after a cancel.
    last_thread: Option<JoinHandle<()>>,
    made: Option<MadeBefore>,
}

/// What was changed about a clip in the viewer. Then it is an edited one, with
/// the outro at its end.
pub(super) struct Changes {
    range: (f32, f32),
    volumes: Vec<(usize, f32)>,
    options: Options,
    progress: Arc<AtomicU32>,
}

/// How far a compress job is.
#[derive(Default)]
pub struct Progress {
    pub(super) edit: Option<Arc<AtomicU32>>,
    pub(super) compress: Arc<AtomicU32>,
}

impl Progress {
    pub fn percent(&self) -> u32 {
        let of = |p: &AtomicU32| p.load(Ordering::Acquire).min(100);
        let small = of(&self.compress);
        self.edit.as_ref().map_or(small, |e| (of(e) + small) / 2)
    }
}

/// Everything the compress thread needs.
struct CompressJob {
    source: PathBuf,
    title: String,
    clip_id: i64,
    duration_secs: f32,
    options: CompressOptions,
    changes: Option<Changes>,
    keep: Keep,
    progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
}

impl CompressJob {
    fn run(mut self) -> Result<Kept, String> {
        let out = fastrec::transcoder::compress_path(&self.title, self.clip_id, self.options);
        let path = match self.changes.take() {
            None => self.encode(&self.source, &out, self.duration_secs)?,
            Some(changes) => {
                let edited = out.with_extension("edit.mp4");
                let result = self.edit(&edited, &changes).and_then(|secs| self.encode(&edited, &out, secs));
                // Also after an error; it may never have been written.
                let _ = std::fs::remove_file(&edited);
                result?
            }
        };
        Ok(self.keep.file(&path, true))
    }

    /// The smaller file of a whole one.
    fn encode(&self, source: &Path, out: &Path, secs: f32) -> Result<PathBuf, String> {
        let (path, _) =
            fastrec::transcoder::compress(source, out, self.options, None, secs, &self.progress, &self.cancel, None)?;
        // After "Stop" the clipboard of the user is none of our business.
        if self.cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".to_owned());
        }
        outro::carry(source, &path);
        Ok(path)
    }

    /// Writes the edited clip in full quality; gives its length.
    fn edit(&mut self, to: &Path, c: &Changes) -> Result<f32, String> {
        let muted: Vec<usize> = c.volumes.iter().filter(|v| v.1 == 0.0).map(|v| v.0).collect();
        let spec = ClipEditSpec {
            start_secs: c.range.0,
            end_secs: c.range.1,
            muted_audio_tracks: &muted,
            track_volumes: &c.volumes,
            ..ClipEditSpec::default()
        };
        let pieces =
            outro::edit(&self.source, self.duration_secs, to, &spec, c.options, &c.progress, &self.cancel).map_err(|e| {
                if self.cancel.load(Ordering::Relaxed) { "Cancelled".to_owned() } else { e }
            })?;
        self.keep.marks = kept_bookmarks(&pieces, &self.keep.marks);
        Ok(pieces.iter().map(|(from, to)| to - from).sum::<f32>() + outro::SECS as f32)
    }
}

impl FastRecUiState {
    pub fn start_compress(
        &mut self,
        clip: &ClipRecord,
        o: CompressOptions,
        trim_range: Option<(f32, f32)>,
        ask: bool,
        now_secs: f64,
    ) {
        if self.export.running.is_some() {
            self.show_banner("Already compressing a clip", now_secs);
            return;
        }
        let volumes = self.volumes_for(clip.id);
        let order = Order {
            clip_id: clip.id,
            key: format!("{} {} {o:?} {trim_range:?} {volumes:?}", clip.id, clip.bytes),
            less: trim_range.is_some() || !volumes.is_empty(),
            ask,
        };
        if let Some(kept) = self.made_before(&order.key) {
            self.tell_compressed(kept, order, now_secs);
            return;
        }
        let changes = order.less.then(|| Changes {
            range: trim_range.unwrap_or((0.0, clip.secs.max(0.1))),
            volumes,
            options: crate::ui::edit_options(&clip.codec, clip.width.max(clip.height)),
            progress: Arc::default(),
        });
        let job = CompressJob {
            source: PathBuf::from(&clip.file),
            title: clip.title.clone(),
            clip_id: clip.id,
            duration_secs: clip.secs,
            options: o,
            changes,
            keep: Keep {
                made: Made::Compressed,
                clips_root: PathBuf::from(&self.snapshot.config.library.folder),
                source_id: clip.id,
                title: clip.title.clone(),
                note: if o.max_mb == KEEP { "QUALITY".to_owned() } else { format!("{}MB", o.max_mb) },
                marks: clip.marks.clone(),
            },
            progress: Arc::default(),
            cancel: Arc::default(),
        };
        let edit = job.changes.as_ref().map(|c| c.progress.clone());
        self.waiting.compress = Some(Progress { edit, compress: job.progress.clone() });
        let cancel = job.cancel.clone();
        let (tx, result) = channel();
        let (waker, previous) = (self.waker.clone(), self.export.last_thread.take());
        self.export.last_thread = Some(thread::spawn(move || {
            // A stopped job may still write to the very same file.
            if let Some(previous) = previous {
                let _ = previous.join();
            }
            let _ = tx.send(job.run());
            waker.wake();
        }));
        self.export.running = Some(RunningExport { cancel, result, order });
    }

    /// Volumes are chosen in the viewer, so they only count for the clip in there.
    fn volumes_for(&mut self, clip_id: i64) -> Vec<(usize, f32)> {
        if self.viewer.clip != Some(clip_id) {
            return Vec::new();
        }
        let track_count = self.audio_tracks_cached(clip_id).len();
        self.active_stem_gains_vec(track_count)
    }

    /// The same as was made before and is still in the library, on the
    /// clipboard again.
    fn made_before(&mut self, key: &str) -> Option<Kept> {
        let path = self.export.made.get_or_insert_with(MadeBefore::own).find(key)?;
        let clip = self.snapshot.library.clips.iter().find(|c| Path::new(&c.file) == path.as_path())?;
        let there = path.exists() && fastrec::win_ffi::copy_file_to_clipboard(&clip.file);
        there.then(|| Kept { path, bytes: clip.bytes, on_clipboard: true, saved: true })
    }

    fn tell_compressed(&mut self, kept: Kept, order: Order, now_secs: f64) {
        self.show_banner(compressed_text(&kept), now_secs + 2.5);
        if !kept.saved {
            return;
        }
        self.export.made.get_or_insert_with(MadeBefore::own).note(order.key, kept.path.clone());
        if order.ask {
            self.waiting.ask_original = Some(AskOriginal { id: order.clip_id, kept: kept.path, kept_bytes: kept.bytes, less: order.less });
        }
    }

    /// The compressed clip takes over from the original, also its star.
    pub fn drop_original(&mut self, ask: &AskOriginal, now_secs: f64) {
        let Some(original) = self.snapshot.library.clips.iter().find(|c| c.id == ask.id) else { return };
        if original.favorite {
            let kept = self.snapshot.library.clips.iter().find(|c| Path::new(&c.file) == ask.kept && !c.favorite);
            if let Some(id) = kept.map(|c| c.id) {
                self.change_clips(vec![id], ClipChange::Star, now_secs);
            }
        }
        if self.viewer.clip == Some(ask.id) {
            // Lets go of the file first.
            self.close_clip_modal();
        }
        self.change_clips(vec![ask.id], ClipChange::ToTrash, now_secs);
    }

    /// The thread ends by itself; nobody waits for its result.
    pub fn cancel_export(&mut self, now_secs: f64) {
        if let Some(job) = self.export.running.take() {
            job.cancel.store(true, Ordering::Relaxed);
            self.waiting.compress = None;
            self.show_banner("Stopped", now_secs);
        }
    }

    pub(super) fn take_compressed(&mut self, now_secs: f64) {
        let Some(result) = self
            .export
            .running
            .as_ref()
            .and_then(|job| finished(&job.result))
        else {
            return;
        };
        let Some(job) = self.export.running.take() else { return };
        self.waiting.compress = None;
        let (text, extra_secs) = match result {
            Ok(kept) => return self.tell_compressed(kept, job.order, now_secs),
            Err(error) if error == "Cancelled" => ("Stopped".to_owned(), 2.0),
            Err(error) => (format!("Could not compress: {error}"), 2.0),
        };
        self.show_banner(text, now_secs + extra_secs);
    }
}

fn compressed_text(done: &Kept) -> String {
    let mb = done.bytes as f64 / (1024.0 * 1024.0);
    if done.on_clipboard && done.saved {
        format!("Ready: {mb:.1} MB, copied and saved in Projects. Paste it with Ctrl+V")
    } else if done.on_clipboard {
        format!("Ready: {mb:.1} MB, copied but not saved in Projects. Paste it with Ctrl+V")
    } else {
        format!("Saved {mb:.1} MB to {}", done.path.display())
    }
}
