//! What happens with the edits: undo, copy, save.

use super::*;
use copy_job::CopyJob;
use crate::state::Keep;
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
    if overwrite {
        release_file(state, f.clip);
    }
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
    let text = if f.has_unsaved_edits {
        let tracks = track_count(state, l);
        let job = CopyJob {
            clip_id: f.clip.id,
            src: f.clip.file.clone().into(),
            dir: std::env::temp_dir(),
            unix_secs: fastrec::win_ffi::unix_now_secs(),
            range: (state.viewer.trim.from, state.viewer.trim.to),
            muted: state.effective_muted_tracks(tracks),
            volumes: state.active_stem_gains_vec(tracks),
        };
        let keep = Keep {
            made: Made::Edited,
            clips_root: state.snapshot.config.library.folder.clone().into(),
            source_id: f.clip.id,
            title: f.clip.title.clone(),
            note: String::new(),
        };
        let ctx = f.ctx.clone();
        state.waiting.copy = Some(job.start(keep, move || ctx.request_repaint()));
        "Copying your edited clip..."
    } else if fastrec::win_ffi::copy_file_to_clipboard(&f.clip.file) {
        "Copied video file to clipboard"
    } else {
        "Failed to copy video to clipboard"
    };
    state.banner = Some((text.to_owned(), f.now_secs));
}
