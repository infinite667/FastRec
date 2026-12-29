//! The mixer: a button next to the tracks, and over it a card with a volume in
//! decibels for every sound of the clip, and what to keep of them.

use super::*;
use crate::ui::pages::widgets::{db_label, fader, fit as fit_words, segmented_in, DB_W, FADER_H};
use fastrec::player::AudioTrackInfo;
use fastrec::ui_kit::theme::{color, radius, space, text};
use fastrec::ui_kit::{icon_button, icons, Button};

const CARD_W: f32 = 460.0;
const NAME_W: f32 = 116.0;
const ICON_W: f32 = 28.0;
const PICKS_H: f32 = 32.0;

pub(super) fn is_mic(track: &AudioTrackInfo) -> bool {
    ["Microphone", "Mic"].contains(&track.label.as_str())
}

/// What is kept of the sound, in one click.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Keep {
    All,
    Game,
    /// Everything the PC played.
    Pc,
    Mic,
    /// Ticked by hand.
    Other,
}

impl Keep {
    fn has(self, track: &AudioTrackInfo) -> bool {
        match self {
            Self::All | Self::Other => true,
            Self::Game => track.label == "Game Audio",
            Self::Pc => !is_mic(track),
            Self::Mic => is_mic(track),
        }
    }

    /// The choices that differ for these tracks. None when there is nothing to
    /// choose from.
    pub(super) fn choices(tracks: &[AudioTrackInfo], desktop: bool) -> Vec<(Self, &'static str)> {
        let (game, mic) = (tracks.iter().any(|t| Self::Game.has(t)), tracks.iter().any(is_mic));
        let pc = tracks.iter().filter(|t| !is_mic(t)).count();
        let game_name = if desktop { "Desktop only" } else { "Game only" };
        let all = [
            (tracks.len() > 1, Self::All, "Everything"),
            (tracks.len() > 1 && game, Self::Game, game_name),
            (mic && pc > usize::from(game), Self::Pc, "Without mic"),
            (mic && pc > 0, Self::Mic, "Mic only"),
        ];
        all.into_iter().filter(|(there, ..)| *there).map(|(_, keep, name)| (keep, name)).collect()
    }

    pub(super) fn muted(self, tracks: &[AudioTrackInfo]) -> Vec<usize> {
        tracks.iter().filter(|t| !self.has(t)).map(|t| t.track_idx).collect()
    }

    fn now(choices: &[(Self, &str)], tracks: &[AudioTrackInfo], muted: &[usize]) -> Self {
        let same = |keep: &Self| tracks.iter().all(|t| keep.has(t) != muted.contains(&t.track_idx));
        choices.iter().map(|(keep, _)| *keep).find(same).unwrap_or(Self::Other)
    }
}

pub(super) fn button_width(ui: &Ui) -> f32 {
    let words = ui.painter().layout_no_wrap(tr_ui("Mixer").to_owned(), text::body(), color::TEXT).size().x;
    words + 38.0 + space::MD
}

/// Shows the button at the left of `row` and gives the place where it ends.
pub(super) fn button(ui: &mut Ui, state: &mut FastRecUiState, f: &ViewerFrame, tracks: &[AudioTrackInfo], row: Rect) -> f32 {
    if tracks.is_empty() {
        state.viewer.mixer_open = false;
        return row.left();
    }
    let rect = Rect::from_min_size(row.min, Vec2::new(button_width(ui) - space::MD, row.height()));
    let resp = ui.interact(rect, Id::new("viewer_mixer"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let open = state.viewer.mixer_open;
    let fill = if open || resp.hovered() { color::HOVER } else { color::RAISED };
    let p = ui.painter();
    p.rect_filled(rect, Rounding::same(radius::SM), fill);
    icons::paint(p, Pos2::new(rect.left() + 16.0, rect.center().y), icons::ADJUST, 15.0, color::TEXT);
    p.text(Pos2::new(rect.left() + 29.0, rect.center().y), egui::Align2::LEFT_CENTER, tr_ui("Mixer"), text::body(), color::TEXT);
    if resp.on_hover_text(tr_ui("How loud each sound is, and which ones to keep")).clicked() {
        state.viewer.mixer_open = !open;
    } else if open {
        card(ui.ctx(), state, f, tracks, rect);
    }
    rect.right() + space::MD
}

fn card(ctx: &egui::Context, state: &mut FastRecUiState, f: &ViewerFrame, tracks: &[AudioTrackInfo], anchor: Rect) {
    let levels = state.player.decoder.as_ref().map(|d| d.track_levels()).unwrap_or_default();
    let mut changed = false;
    let area = egui::Area::new(Id::new("mixer_card"))
        .order(Order::Tooltip)
        .pivot(egui::Align2::LEFT_BOTTOM)
        .fixed_pos(anchor.left_top() - Vec2::new(0.0, space::SM))
        .constrain(true)
        .show(ctx, |ui| {
            egui::Frame::none()
                .fill(color::MENU)
                .stroke(Stroke::new(1.0_f32, color::MENU_EDGE))
                .rounding(Rounding::same(radius::LG))
                .inner_margin(Margin::same(space::LG))
                .shadow(Shadow { offset: Vec2::new(0.0, 10.0), blur: 32.0, spread: 0.0, color: Color32::from_black_alpha(150) })
                .show(ui, |ui| {
                    ui.set_width(CARD_W - space::LG * 2.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.horizontal(|ui| {
                        ui.set_height(24.0);
                        ui.label(RichText::new(tr_ui("Sound of this clip")).font(text::title()).color(color::TEXT));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let edited = state.viewer.sound_is_edited();
                            if edited && ui.add(Button::ghost(tr_ui("Reset")).small()).clicked() {
                                state.viewer.clear_sound();
                                changed = true;
                            }
                        });
                    });
                    ui.add_space(space::MD);
                    changed |= choices(ui, state, f, tracks);
                    for track in tracks {
                        changed |= track_row(ui, state, f, track, &levels);
                    }
                    ui.add_space(space::SM);
                    let hint = if tracks.len() > 1 {
                        "Copy, Compress and Save use this mix."
                    } else {
                        "This clip has one track. Turn on \"Separate tracks\" in the settings to keep the next ones apart."
                    };
                    ui.label(RichText::new(tr_ui(hint)).font(text::caption()).color(color::TEXT_DIM));
                });
        });
    fastrec::ui_kit::settle(&area.response);
    if state.player.playing {
        ctx.request_repaint_after(std::time::Duration::from_millis(33));
    }
    if changed {
        pages::push_edit_state(state, tracks.len());
        ctx.request_repaint();
    }
    let outside = ctx.input(|i| {
        let at = i.pointer.interact_pos();
        i.pointer.any_click() && at.is_some_and(|p| !area.response.rect.contains(p) && !anchor.contains(p))
    });
    if outside {
        state.viewer.mixer_open = false;
    }
}

fn choices(ui: &mut Ui, state: &mut FastRecUiState, f: &ViewerFrame, tracks: &[AudioTrackInfo]) -> bool {
    let choices = Keep::choices(tracks, f.clip.game.eq_ignore_ascii_case("Desktop"));
    if choices.is_empty() {
        return false;
    }
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), PICKS_H), Sense::hover());
    let now = Keep::now(&choices, tracks, &state.viewer.muted_tracks);
    let picked = segmented_in(ui, rect, "mixer_keep", &choices, now);
    ui.add_space(space::MD);
    if let Some(keep) = picked {
        state.viewer.muted_tracks = keep.muted(tracks);
    }
    picked.is_some()
}

fn track_row(ui: &mut Ui, state: &mut FastRecUiState, f: &ViewerFrame, track: &AudioTrackInfo, levels: &[(usize, f32)]) -> bool {
    let idx = track.track_idx;
    let on = !state.viewer.muted_tracks.contains(&idx);
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::SM;
        ui.set_height(FADER_H + space::SM);
        let (icon, tip) = match (on, is_mic(track)) {
            (false, _) => (icons::MUTED, "Left out. Click to include this track"),
            (true, true) => (icons::MIC, "Included. Click to leave this track out"),
            (true, false) => (icons::AUDIO, "Included. Click to leave this track out"),
        };
        let tint = if on { color::TEXT } else { color::TEXT_DIM };
        if icon_button(ui, icon, ICON_W, 16.0, tint).on_hover_text(tr_ui(tip)).clicked() {
            if on {
                state.viewer.muted_tracks.push(idx);
            } else {
                state.viewer.muted_tracks.retain(|t| *t != idx);
            }
            changed = true;
        }
        let (name_at, _) = ui.allocate_exact_size(Vec2::new(NAME_W, FADER_H), Sense::hover());
        let name = fit_words(ui, pages::track_name(track, &f.clip.game), text::body(), NAME_W);
        ui.painter().text(name_at.left_center(), egui::Align2::LEFT_CENTER, name, text::body(), tint);
        if !on {
            ui.multiply_opacity(0.45);
        }
        let mut db = state.viewer.db_of(idx);
        let level = levels.iter().find(|(t, _)| *t == idx).filter(|_| state.player.playing).map_or(0.0, |(_, level)| *level);
        let width = ui.available_width() - DB_W - space::SM;
        if fader(ui, ("clip", idx), &mut db, Some(level), width) {
            state.viewer.set_db(idx, db);
            changed = true;
        }
        db_label(ui, db, text::label());
    });
    changed
}
