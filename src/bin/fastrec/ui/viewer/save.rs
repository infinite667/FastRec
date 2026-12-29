//! What happens with the edits: undo, copy, save.

use super::*;
use copy_job::CopyJob;
use crate::state::Keep;
use crate::ui::editor::{options_for, SaveJob};
use fastrec::ipc::TrimEdit;
use fastrec::library::{Made, StorageWarning};

pub(super) fn reset(state: &mut FastRecUiState, f: &ViewerFrame, l: &ModalLayout) {
    state.viewer.trim.from = 0.0;
    state.viewer.trim.to = f.dur;
    state.viewer.clear_sound();
    crate::ui::pages::push_edit_state(state, l.audio_tracks().len());
    f.ctx.request_repaint();
}

/// The number of tracks for the edits of the sound. While the tracks are not known
/// yet it still covers every changed one: an edit is never dropped in silence.
fn track_count(state: &FastRecUiState, l: &ModalLayout) -> usize {
    match l.audio_tracks().len() {
        0 => {
            let louder = state.viewer.track_db.iter().map(|(t, _)| t);
            state.viewer.muted_tracks.iter().chain(louder).max().map_or(0, |t| t + 1)
        },
        n => n,
    }
}

pub(super) fn save_edits(state: &mut FastRecUiState, f: &ViewerFrame, l: &ModalLayout, overwrite: bool) {
    // The recorder does the saving. Keep viewer and edits for a second try.
    let trouble = if !state.link.up {
        Some("Could not save: the recorder is not running. Try again in a moment")
    } else if !overwrite && state.snapshot.library.warning == Some(StorageWarning::NoDrive) {
        Some("Could not save: the drive with your clips is not connected")
    } else {
        None
    };
    if let Some(text) = trouble {
        state.banner = Some((text.to_owned(), f.now_secs));
        state.viewer.trim.ask_replace = None;
        f.ctx.request_repaint();
        return;
    }
    if !overwrite {
        if save_new(state, f, l) {
            state.close_clip_modal();
        }
        return;
    }
    let tracks = track_count(state, l);
    let edit = TrimEdit {
        id: f.clip.id,
        start_secs: state.viewer.trim.from,
        end_secs: state.viewer.trim.to,
        overwrite,
        muted_audio_tracks: state.effective_muted_tracks(tracks),
        cut_ranges: Vec::new(),
        audio_mute_ranges: Vec::new(),
        track_volumes: state.active_stem_gains_vec(tracks),
    };
    release_file(state, f.clip);
    state.dispatch_ipc(Request::SaveEdit(edit), f.now_secs);
    state.close_clip_modal();
}

/// Lets go of the clip's file, which takes a moment. The recorder waits until it
/// is free before it puts the new one in its place.
fn release_file(state: &mut FastRecUiState, clip: &ClipRecord) {
    if let Some(decoder) = state.player.decoder.take() {
        decoder.end();
    }
    state.player.texture = None;
    state.viewer.film.clear();
    state.viewer.scrub.clear();
    state.invalidate_thumb_cache(&clip.picture);
}

pub(super) fn copy(state: &mut FastRecUiState, f: &ViewerFrame, l: &ModalLayout) {
    let trim = f.has_unsaved_edits.then_some((state.viewer.trim.from, state.viewer.trim.to));
    if crate::ui::pages::copy_that_fits(state, f.clip, trim, f.now_secs) {
        return;
    }
    if f.has_unsaved_edits {
        save_new(state, f, l);
        return;
    }
    let text = if fastrec::win_ffi::copy_file_to_clipboard(&f.clip.file) {
        "Copied video file to clipboard"
    } else {
        "Failed to copy video to clipboard"
    };
    state.banner = Some((text.to_owned(), f.now_secs));
}

/// Makes the edited clip in the background: into Projects and onto the
/// clipboard. False while another one is being made.
fn save_new(state: &mut FastRecUiState, f: &ViewerFrame, l: &ModalLayout) -> bool {
    if state.editor_save.is_some() {
        return false;
    }
    let (tracks, clip) = (track_count(state, l), f.clip);
    let job = CopyJob {
        clip_id: clip.id,
        src: clip.file.clone().into(),
        secs: clip.secs,
        dir: std::env::temp_dir(),
        unix_secs: fastrec::win_ffi::unix_now_secs(),
        range: (state.viewer.trim.from, state.viewer.trim.to),
        muted: state.effective_muted_tracks(tracks),
        volumes: state.active_stem_gains_vec(tracks),
    };
    let keep = Keep {
        made: Made::Edited,
        clips_root: state.snapshot.config.library.folder.clone().into(),
        source_id: clip.id,
        title: clip.title.clone(),
        note: String::new(),
        marks: clip.marks.clone(),
    };
    let o = options_for(&clip.codec, clip.width.max(clip.height));
    state.banner = None;
    state.editor_save = Some(SaveJob::start(f.ctx, move |progress, cancel| job.make(keep, o, progress, cancel)));
    true
}
