//! The About page: version, updates, where to find us and who made it.

use egui::Ui;
use fastrec::ui_kit::theme::color;
use fastrec::ui_kit::{Button, Toggle};
use fastrec::updater::{open_url, CURRENT_VERSION, HOME_PAGE_URL};

use super::kit::{card, divider, row};
use crate::state::{FastRecUiState, UpdateStatus};
use crate::ui::pages::whats_new::WhatsNew;
use crate::ui::tr_ui;

/// What FastRec is made from. The license asks for this link, see NOTICE.md.
const REWARP: &str = "https://github.com/reqonn/Rewarp";
const REWIND: &str = "https://github.com/BioBuch/Rewind";

pub(super) fn updates(ui: &mut Ui, state: &mut FastRecUiState) {
    card(ui, "Updates", |ui| {
        let status = match &state.settings.update {
            UpdateStatus::Idle => tr_ui("See if a newer version is out.").to_owned(),
            UpdateStatus::Checking => tr_ui("Checking GitHub releases…").to_owned(),
            UpdateStatus::UpToDate => tr_ui("You're up to date.").to_owned(),
            UpdateStatus::Available(info) => format!("{} {}", info.tag, tr_ui("is available.")),
            UpdateStatus::Downloading(info) => match state.update_waits_for() {
                Some(why) => tr_ui(why).to_owned(),
                None => format!("{} {}…", tr_ui("Downloading"), info.tag),
            },
            UpdateStatus::Error(_, err) => format!("{} {err}", tr_ui("Update failed:")),
            UpdateStatus::CheckFailed(err) => err.clone(),
        };
        let busy = matches!(state.settings.update, UpdateStatus::Checking | UpdateStatus::Downloading(_));
        let offer = match &state.settings.update {
            UpdateStatus::Available(info) | UpdateStatus::Error(info, _) => Some(info.clone()),
            _ => None,
        };
        let title = format!("FastRec v{CURRENT_VERSION}");
        row(ui, &title, &status, |ui| {
            let label = if matches!(state.settings.update, UpdateStatus::Checking) { "Checking…" } else { "Check now" };
            let btn = Button::secondary(tr_ui(label));
            if ui.add_enabled(!busy, btn).clicked() {
                state.trigger_update_check(true);
            }
        });
        if let Some(info) = offer {
            divider(ui);
            let label = format!("{} {}", tr_ui("Update to"), info.tag);
            row(ui, &label, tr_ui("Downloads the installer and restarts FastRec."), |ui| {
                if ui.add(Button::primary(tr_ui("Update now"))).clicked() {
                    state.start_update_install(info.clone());
                }
            });
        }
        divider(ui);
        row(ui, "Install updates by itself", tr_ui("When you open FastRec and nothing is under way."), |ui| {
            if ui.add(Toggle::new(&mut state.snapshot.config.app.auto_update, color::ACCENT_DEFAULT)).changed() {
                let now = ui.input(|i| i.time);
                state.push_config_update(now);
            }
        });
        divider(ui);
        row(ui, "What's new", tr_ui("The latest changes."), |ui| {
            if ui.add(Button::secondary(tr_ui("Open"))).clicked() {
                state.pages.whats_new = Some(WhatsNew::all());
            }
        });
    });
}

pub(super) fn links(ui: &mut Ui) {
    card(ui, "Community", |ui| {
        link(ui, "Questions and ideas", "Ask, or say what is missing.", "Open", &format!("{HOME_PAGE_URL}/issues"));
        divider(ui);
        link(ui, "Like FastRec?", "A star helps others find it.", "Star on GitHub", HOME_PAGE_URL);
    });
}

/// With the credit the license asks for, see NOTICE.md.
pub(super) fn credits(ui: &mut Ui) {
    let page = |file: &str| format!("{HOME_PAGE_URL}/blob/main/{file}");
    card(ui, "Credits", |ui| {
        link(ui, "FastRec", "A changed version of Rewarp, with its own look.", "Source code", HOME_PAGE_URL);
        divider(ui);
        link(ui, "Rewarp by reqonn", "FastRec is built from its code.", "Open", REWARP);
        divider(ui);
        link(ui, "Rewind by BioBuch", "Rewarp is inspired by it and has parts of it.", "Open", REWIND);
        divider(ui);
        link(ui, "License", "Free software under the GPL v3, without warranty.", "Open", &page("NOTICE.md"));
        divider(ui);
        link(ui, "Privacy", "Your clips stay on your PC.", "Open", &page("docs/PRIVACY.md"));
    });
}

fn link(ui: &mut Ui, title: &str, about: &str, button: &str, url: &str) {
    row(ui, title, tr_ui(about), |ui| {
        if ui.add(Button::secondary(tr_ui(button))).clicked() {
            open_url(url);
        }
    });
}
