//! Favorite screenshots, on the page with the favorite clips.

use egui::{RichText, Ui};
use fastrec::ui_kit::theme::{color, space, text};

use super::{finish, grid, picked, tend, Place, Screenshots};
use crate::state::FastRecUiState;
use crate::state::SortOrder;
use crate::ui::tr_ui;

impl Screenshots {
    /// How many there are, with the filter and the search of the page.
    pub(in crate::ui::pages) fn starred(&self) -> usize {
        if self.place == Place::Favorites { self.shown().len() } else { 0 }
    }
}

/// Before the page is drawn.
pub(in crate::ui::pages) fn before(ui: &Ui, state: &mut FastRecUiState, now: f64) {
    tend(ui.ctx(), state, Place::Favorites, now);
    let query = state.browsing.search.trim().to_lowercase();
    let page = &mut state.pages.screenshots;
    page.starred = (state.pages.game_filter.clone(), state.browsing.sort == SortOrder::Oldest);
    page.look_for(page.only.clone(), query);
}

/// The pictures, `below` the clips or alone. True when one was clicked.
pub(in crate::ui::pages) fn section(ui: &mut Ui, state: &mut FastRecUiState, below: bool) -> bool {
    let shots = state.pages.screenshots.shown();
    if shots.is_empty() {
        return false;
    }
    let page = &mut state.pages.screenshots;
    if !page.picked.is_empty() && page.large.is_none() && page.menu.is_none() && !ui.ctx().wants_keyboard_input() {
        picked::keys(ui, page, &shots);
    }
    if below {
        ui.label(RichText::new(tr_ui("Screenshots")).font(text::title()).color(color::TEXT));
        ui.add_space(space::MD);
    }
    let hit = grid(ui, state, &shots);
    if hit {
        // Clips or screenshots are chosen, not both.
        state.marked.clear();
    }
    hit
}

/// After everything else.
pub(in crate::ui::pages) fn after(ui: &Ui, state: &mut FastRecUiState, hit: bool, now: f64) {
    finish(ui, state, hit, now);
}
