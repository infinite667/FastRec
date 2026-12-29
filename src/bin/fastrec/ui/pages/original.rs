//! "Delete the original?", once a clip was compressed.

use fastrec::ui_kit::{ConfirmDialog, DialogOutcome};

use crate::state::FastRecUiState;
use crate::ui::{format_file_size, tr_ui};

/// The question is on the screen. It waits while something is edited.
pub(in crate::ui) fn is_asked(state: &FastRecUiState) -> bool {
    state.waiting.ask_original.is_some() && state.editor.is_none() && state.photo.is_none()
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
