//! Bodies of the first-run setup steps. They are built from the same rows as
//! Settings, so both always look and behave alike; `pages::setup` draws the
//! frame around them. Every page must fit without scrolling in the smallest
//! window (960 × 600): at most four rows, or one row of tiles plus two.

use fastrec::config::Hotkey;
use egui::{Align2, Margin, Pos2, RichText, Rounding, Sense, Ui, Vec2};
use fastrec::config::ClipLength;
use fastrec::ui_kit::theme::{color, radius, space, text};
use fastrec::ui_kit::Button;

use super::kit::{self, divider, row};
use super::{app, audio, commit, recording};
use crate::state::{FastRecUiState};
use crate::ui::pages::widgets;
use crate::ui::tr_ui;

/// Untitled group of rows.
fn panel(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::Frame::none()
        .fill(color::SURFACE)
        .rounding(Rounding::same(radius::LG))
        .inner_margin(Margin::symmetric(space::XL, space::XS))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            add(ui);
        });
}

pub(in crate::ui::pages) fn clips(ui: &mut Ui, state: &mut FastRecUiState, now: f64) {
    length_tiles(ui, state, now);
    ui.add_space(space::MD);
    panel(ui, |ui| {
        if state.snapshot.config.replay.length.is_custom() {
            recording::custom_length_row(ui, state, now);
            divider(ui);
        }
        recording::hotkey_row(ui, state, Hotkey::SaveClip);
        divider(ui);
        recording::clip_size_row(ui, state, now);
    });
    ui.add_space(space::MD);
    note(ui, &format!("{} {} {}", tr_ui("The replay buffer uses"), recording::ram_label(ui, state, now), tr_ui("of RAM.")));
}

pub(in crate::ui::pages) fn sound(ui: &mut Ui, state: &mut FastRecUiState, now: f64) {
    panel(ui, |ui| audio::mic_rows(ui, state, now));
}

pub(in crate::ui::pages) fn computer(ui: &mut Ui, state: &mut FastRecUiState, now: f64) {
    recording::quality_tiles(ui, state, now);
    ui.add_space(space::MD);
    panel(ui, |ui| {
        app::clips_folder_row(ui, state, now);
        divider(ui);
        app::start_with_windows_row(ui, state, now);
    });
    ui.add_space(space::MD);
    restore_offer(ui, state, now);
}

/// The one thing to remember, done once.
pub(in crate::ui::pages) fn first_clip(ui: &mut Ui, state: &mut FastRecUiState, now: f64) {
    let clips = state.snapshot.library.clips.len();
    state.first_run.clips_before.get_or_insert(clips);
    let saved = state.first_run.has_clip(clips);
    let key = fastrec::win_ffi::hotkey_display_label(&state.snapshot.config.keys.save_clip);
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 168.0), Sense::hover());
    ui.painter().rect_filled(r, Rounding::same(radius::LG), color::SURFACE);
    let middle = |y: f32| Pos2::new(r.center().x, r.top() + y);
    let (title, about) = if saved {
        fastrec::ui_kit::paint_tick(ui.painter(), middle(52.0), true);
        ("That was it. Your first clip is saved.", "You find it on the start page. In a game it works just the same.")
    } else {
        let w = widgets::keycap_width(ui, &key);
        widgets::keycap(ui, middle(52.0) - Vec2::new(w * 0.5, 0.0), &key);
        ("Press this key now", "It works everywhere: in games, in a call, on the desktop.")
    };
    ui.painter().text(middle(100.0), Align2::CENTER_CENTER, tr_ui(title), text::title(), color::TEXT);
    ui.painter().text(middle(128.0), Align2::CENTER_CENTER, tr_ui(about), text::body(), color::TEXT_MUTED);
    if !saved {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
    }
    ui.add_space(space::MD);
    panel(ui, |ui| {
        audio::sounds_row(ui, state, now);
        if app::has_discord(state) {
            divider(ui);
            app::discord_row(ui, state, now);
        }
    });
}

/// Small line under a panel.
fn note(ui: &mut Ui, s: &str) {
    ui.label(RichText::new(s).font(text::body()).color(color::TEXT_DIM));
}

/// One tile per clip length, plus "Custom".
fn length_tiles(ui: &mut Ui, state: &mut FastRecUiState, now: f64) {
    let len = state.snapshot.config.replay.length;
    let n = ClipLength::ALL.len() as f32 + 1.0;
    let gap = space::SM;
    let size = Vec2::new((ui.available_width() - gap * (n - 1.0)) / n, 52.0);
    let mut pick = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for l in ClipLength::ALL {
            if kit::small_tile(ui, size, tr_ui(l.settings_label()), len == l).clicked() {
                pick = Some(l);
            }
        }
        if kit::small_tile(ui, size, tr_ui("Custom"), len.is_custom()).clicked() && !len.is_custom() {
            pick = Some(ClipLength::Custom(len.seconds()));
        }
    });
    if let Some(l) = pick.filter(|l| *l != len) {
        state.snapshot.config.replay.length = l;
        commit(state, now);
    }
}

/// What a backup would bring back, once looked up (`None`: nothing to do).
type BackupSlot = std::sync::Arc<std::sync::OnceLock<Option<fastrec::backup::Preview>>>;

/// After a reinstall the clips folder may hold a library backup. Offered here,
/// under the folder it was found in, and only when it would change something.
fn restore_offer(ui: &mut Ui, state: &mut FastRecUiState, now: f64) {
    let folder = state.snapshot.config.library.folder.clone();
    let key = egui::Id::new(("page_setup_backup", folder.as_str()));
    let done_key = key.with("done");
    if ui.ctx().data(|d| d.get_temp::<bool>(done_key)).unwrap_or(false) {
        panel(ui, |ui| {
            row(ui, "Your library is back", tr_ui("Names, folders and favorites are as they were."), |ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(fastrec::ui_kit::theme::size::ICON), Sense::hover());
                fastrec::ui_kit::paint_tick(ui.painter(), r.center(), true);
            });
        });
        return;
    }
    // Looked up on a background thread: the folder may be on a sleeping or
    // network drive.
    let slot = match ui.ctx().data(|d| d.get_temp::<BackupSlot>(key)) {
        Some(s) => s,
        None => {
            let slot = BackupSlot::default();
            ui.ctx().data_mut(|d| d.insert_temp(key, slot.clone()));
            let (out, ctx, clips) = (slot.clone(), ui.ctx().clone(), state.snapshot.library.clips.clone());
            std::thread::spawn(move || {
                let _ = out.set(fastrec::backup::preview_newest(std::path::Path::new(&folder), &clips));
                ctx.request_repaint();
            });
            slot
        }
    };
    let Some(b) = slot.get().and_then(Option::as_ref) else { return };
    let count = |n: usize, one: &str, many: &str| format!("{n} {}", tr_ui(if n == 1 { one } else { many }));
    let desc = format!(
        "{}, {}, {}. {} {}. {}",
        count(b.clips, "clip", "clips"),
        count(b.folders, "folder", "folders"),
        count(b.favorites, "favorite", "favorites"),
        tr_ui("Saved"),
        fastrec::win_ffi::format_local_datetime(b.created_unix),
        tr_ui("Gives these clips their old names, folders and stars. Nothing is deleted.")
    );
    panel(ui, |ui| {
        row(ui, "FastRec was used here before", &desc, |ui| {
            if ui.add(Button::secondary(tr_ui("Bring it back"))).clicked() {
                let req = fastrec::ipc::Request::Restore {
                    path: b.path.to_string_lossy().into_owned(),
                    real_folders: b.real_files,
                };
                state.dispatch_ipc(req, now);
                ui.ctx().data_mut(|d| d.insert_temp(done_key, true));
            }
        });
    });
}
