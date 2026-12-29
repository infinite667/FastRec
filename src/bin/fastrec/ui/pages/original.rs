//! "Delete the original?", once a clip was compressed.

use std::path::Path;

use fastrec::ui_kit::{ConfirmDialog, DialogOutcome};

use crate::state::FastRecUiState;
use crate::ui::{format_file_size, tr_ui};

/// The question is on the screen. It waits while something is edited, and until
/// the compressed clip is seen in the library.
pub(in crate::ui) fn is_asked(state: &FastRecUiState) -> bool {
    let Some(ask) = &state.waiting.ask_original else { return false };
    let there = || state.snapshot.library.clips.iter().any(|c| Path::new(&c.file) == ask.kept);
    state.editor.is_none() && state.photo.is_none() && there()
}

pub(in crate::ui) fn render(ctx: &egui::Context, state: &mut FastRecUiState, now: f64) {
    if !is_asked(state) {
        return;
    }
    let Some(ask) = state.waiting.ask_original.take() else { return };
    // Deleted meanwhile.
    let Some(original) = state.snapshot.library.clips.iter().find(|c| c.id == ask.id) else { return };
    let sizes = format!("{}: {}. {}: {}.", tr_ui("Compressed"), format_file_size(ask.kept_bytes), tr_ui("Original"), format_file_size(original.bytes));
    let less = if ask.less { format!(" {}", tr_ui("You trimmed it or changed its sound, so the original has more.")) } else { String::new() };
    let words = format!("{sizes}{less} {}", tr_ui("The original goes to the Trash."));
    let outcome = ConfirmDialog::new("delete_original", tr_ui("Delete the original clip?"), &words)
        .confirm(tr_ui("Delete the original"))
        .cancel(tr_ui("Keep both"))
        .destructive()
        .show(ctx);
    match outcome {
        DialogOutcome::Confirmed => state.drop_original(&ask, now),
        DialogOutcome::Open => state.waiting.ask_original = Some(ask),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::AskOriginal;
    use crate::ui::viewer::tests::clip;

    #[test]
    fn nobody_is_asked_before_the_compressed_clip_is_there() {
        let mut state = FastRecUiState::for_tests();
        state.snapshot.library.clips = vec![clip(1)];
        let kept = clip(2);
        state.waiting.ask_original = Some(AskOriginal { id: 1, kept: kept.file.clone().into(), kept_bytes: 1, less: false });
        assert!(!is_asked(&state));
        state.snapshot.library.clips.push(kept);
        assert!(is_asked(&state));
    }
}
