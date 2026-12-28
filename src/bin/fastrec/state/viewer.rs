//! The clip that is open in the viewer.

use std::sync::Arc;

use fastrec::audio::loudness;
use fastrec::library::{ClipRecord, Mark};
use fastrec::player::AudioTrackInfo;

use super::parts::Viewer;
use super::FastRecUiState;

/// The decoder's track list. It holds waveforms, so it is copied only when
/// the decoder has a new one.
pub(super) struct AudioTracks {
    clip_id: i64,
    generation: u64,
    list: Arc<Vec<AudioTrackInfo>>,
}

impl Viewer {
    pub fn clear_sound(&mut self) {
        self.muted_tracks.clear();
        self.track_db.clear();
    }

    pub fn sound_is_edited(&self) -> bool {
        !self.muted_tracks.is_empty() || !self.track_db.is_empty()
    }

    pub fn db_of(&self, track: usize) -> f32 {
        self.track_db.iter().find(|(t, _)| *t == track).map_or(0.0, |(_, db)| *db)
    }

    pub fn set_db(&mut self, track: usize, db: f32) {
        self.track_db.retain(|(t, _)| *t != track);
        if db != 0.0 {
            self.track_db.push((track, db));
        }
    }
}

impl FastRecUiState {
    /// Opens a clip, or goes to another one while the viewer is open.
    pub fn open_clip_modal_with_ctx(
        &mut self,
        ctx: &egui::Context,
        clip: &ClipRecord,
        now_secs: f64,
    ) {
        self.reset_viewer_for(clip, now_secs);
        self.player
            .open(clip, self.snapshot.config.app.autoplay, ctx);
    }

    pub(super) fn reset_viewer_for(&mut self, clip: &ClipRecord, now_secs: f64) {
        // Between two clips the backdrop stays, or it would flash.
        if self.viewer.clip.is_none() {
            self.forget_backdrop();
            self.viewer.opened_at = now_secs;
        }
        self.viewer.clip = Some(clip.id);
        self.viewer.clip_since = now_secs;
        self.viewer.fullscreen = false;
        self.pages.clip_menu = None;
        self.pages.hover = None;

        self.viewer.trim.from = 0.0;
        self.viewer.trim.to = clip.secs.max(0.5);
        self.viewer.clear_sound();
        self.viewer.mixer_open = false;
        self.audio_tracks = None;
        self.viewer.scrub.clear();

        self.viewer.title.text.clone_from(&clip.title);
        self.viewer.title.editing = false;
        self.viewer.title.just_opened = false;

        self.viewer.trim.ask_replace = None;
        self.viewer.ask_discard = false;
        self.viewer.open_next = None;
    }

    pub fn close_clip_modal(&mut self) {
        self.player.close();
        self.viewer.scrub.clear();
        self.viewer.film.clear();
        self.viewer.clip = None;
        self.viewer.list = None;
        self.audio_tracks = None;
        self.pages.clip_menu = None;
        self.viewer.compress_open = false;
        self.viewer.mixer_open = false;
        self.viewer.fullscreen = false;
        self.forget_backdrop();
        fastrec::player::free_frames();
    }

    fn forget_backdrop(&mut self) {
        self.viewer.backdrop = None;
        self.viewer.backdrop_asked_at = None;
    }

    /// The muted tracks this clip really has.
    pub fn effective_muted_tracks(&self, track_count: usize) -> Vec<usize> {
        self.viewer.muted_tracks
            .iter()
            .copied()
            .filter(|&track| track < track_count)
            .collect()
    }

    /// Every track that is not as it was recorded; a muted one plays at 0.
    pub fn active_stem_gains_vec(&self, track_count: usize) -> Vec<(usize, f32)> {
        let muted = self.effective_muted_tracks(track_count);
        let louder = self.viewer.track_db.iter().filter(|(track, _)| *track < track_count && !muted.contains(track));
        let louder: Vec<_> = louder.map(|&(track, db)| (track, loudness::from_db(db))).collect();
        muted.iter().map(|&track| (track, 0.0)).chain(louder).collect()
    }

    pub fn audio_tracks_cached(&mut self, clip_id: i64) -> Arc<Vec<AudioTrackInfo>> {
        let Some(decoder) = &self.player.decoder else {
            return Arc::default();
        };
        let generation = decoder.audio_tracks_gen();
        match &self.audio_tracks {
            Some(held) if held.clip_id == clip_id && held.generation == generation => {
                held.list.clone()
            }
            _ => {
                let list = Arc::new(crate::dev::tracks().unwrap_or_else(|| decoder.audio_tracks()));
                self.audio_tracks = Some(AudioTracks {
                    clip_id,
                    generation,
                    list: list.clone(),
                });
                list
            }
        }
    }

    /// The marked places of the clip that is open.
    pub fn open_clip_marks(&self) -> &[Mark] {
        let clip = self.viewer.clip.and_then(|id| self.any_clip(id));
        clip.map_or(&[], |clip| &clip.marks)
    }
}
