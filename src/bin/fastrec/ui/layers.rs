//! What is open right now, and what follows from it.

use crate::state::FastRecUiState;

/// The viewer's picture has faded in completely after this time.
const VIEWER_FADE_SECS: f64 = 0.22;

#[derive(Clone, Copy, Default)]
pub struct Layers {
    pub viewer: bool,
    pub editor: bool,
    pub photo: bool,
    pub setup: bool,
    pub import: bool,
    pub rename: bool,
    pub close_notice: bool,
    pub news: bool,
    pub logs: bool,
    pub deleting: bool,
    pub original: bool,
}

impl Layers {
    pub fn of(state: &FastRecUiState) -> Self {
        Self {
            viewer: state.viewer.clip.is_some(),
            editor: state.editor.is_some(),
            photo: state.photo.is_some() || state.pages.screenshots.is_showing_one(),
            setup: state.link.up && setup_wanted(state),
            import: state.import.open,
            rename: state.rename.clip.is_some(),
            close_notice: state.frame.close_notice,
            news: state.pages.whats_new.is_some(),
            logs: state.pages.send_logs.is_some(),
            deleting: state.pages.deleting.is_some(),
            original: crate::ui::pages::original::is_asked(state),
        }
    }

    /// Nothing is open that would use Esc for itself.
    pub fn esc_is_free(self) -> bool {
        !(self.setup || self.any_window())
    }

    /// The app behind must not react to the pointer or keys.
    pub fn block_shell(self, state: &FastRecUiState) -> bool {
        self.any_window() || setup_wanted(state)
    }

    fn any_window(self) -> bool {
        self.viewer
            || self.editor
            || self.photo
            || self.import
            || self.rename
            || self.close_notice
            || self.news
            || self.logs
            || self.deleting
            || self.original
    }
}

fn setup_wanted(state: &FastRecUiState) -> bool {
    !state.snapshot.config.app.welcomed || state.first_run.again
}

pub fn viewer_is_opaque(state: &FastRecUiState, now: f64) -> bool {
    let faded_in =
        state.viewer.backdrop.is_some() && now - state.viewer.opened_at >= VIEWER_FADE_SECS;
    state.viewer.clip.is_some() && (state.viewer.fullscreen || faded_in)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn esc_is_free_only_with_nothing_open() {
        assert!(Layers::default().esc_is_free());
        let none = Layers::default();
        for open in [
            Layers { viewer: true, ..none },
            Layers { editor: true, ..none },
            Layers { setup: true, ..none },
            Layers { import: true, ..none },
            Layers { rename: true, ..none },
            Layers { close_notice: true, ..none },
            Layers { news: true, ..none },
            Layers { logs: true, ..none },
            Layers { original: true, ..none },
        ] {
            assert!(!open.esc_is_free());
        }
    }

    #[test]
    fn setup_needs_the_recorder_but_blocks_without_it() {
        let mut state = FastRecUiState::for_tests();
        state.snapshot.config.app.welcomed = false;
        state.link.up = false;
        let open = Layers::of(&state);
        assert!(!open.setup && open.block_shell(&state));
        state.link.up = true;
        assert!(Layers::of(&state).setup);
        state.snapshot.config.app.welcomed = true;
        let open = Layers::of(&state);
        assert!(!open.setup && !open.block_shell(&state));
    }

    #[test]
    fn viewer_hides_the_app_once_faded_in() {
        let mut state = FastRecUiState::for_tests();
        state.viewer.fullscreen = true;
        assert!(!viewer_is_opaque(&state, 9.0));
        state.viewer.clip = Some(1);
        assert!(viewer_is_opaque(&state, 9.0));
        state.viewer.fullscreen = false;
        assert!(!viewer_is_opaque(&state, 9.0));
    }
}
