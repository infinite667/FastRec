//! When the window may close.

use super::editor;
use crate::state::FastRecUiState;
use eframe::egui::{self, ViewportCommand};
use std::sync::atomic::Ordering;

/// Whether the rest of the frame is drawn.
#[derive(Debug, PartialEq)]
pub enum Frame {
    Draw,
    Skip,
}

struct Facts {
    /// "Quit" in the tray, or the recorder wants the window gone.
    told_to_close: bool,
    /// The x of the window, Alt+F4 and so on.
    close_clicked: bool,
    saving_edit: bool,
    allowed: bool,
    /// Something goes on without the window that the user should know about.
    worth_a_notice: bool,
}

#[derive(Debug, PartialEq)]
enum Step {
    Nothing,
    CloseNow,
    AskAboutEdit,
    ShowNotice,
}

fn next_step(f: &Facts) -> Step {
    if f.told_to_close && !f.saving_edit {
        Step::CloseNow
    } else if f.close_clicked && f.saving_edit {
        Step::AskAboutEdit
    } else if f.close_clicked && !f.allowed && f.worth_a_notice {
        Step::ShowNotice
    } else {
        Step::Nothing
    }
}

/// Being told to close goes on until it happens, but whoever chose to keep
/// editing is not asked again in every frame.
fn asks_about_photo(told: bool, clicked: bool, asked: bool) -> bool {
    clicked || told && !asked
}

pub fn handle(ctx: &egui::Context, state: &mut FastRecUiState) -> Frame {
    let told = state.frame.quit.load(Ordering::Relaxed) || state.frame.close_now;
    let clicked = ctx.input(|i| i.viewport().close_requested());
    if told || clicked {
        if let Some(photo) = state.photo.as_mut().filter(|p| p.is_changed()) {
            if clicked {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                come_to_front(ctx, &mut state.frame);
            }
            if asks_about_photo(told, clicked, state.frame.photo_asked) {
                photo.ask_to_close();
            }
            state.frame.photo_asked = told;
            return Frame::Draw;
        }
    }
    match next_step(&facts(ctx, state)) {
        Step::Nothing => {}
        Step::CloseNow => {
            close_window(ctx, state);
            return Frame::Skip;
        }
        Step::AskAboutEdit => {
            editor::hold_close(ctx, state);
            come_to_front(ctx, &mut state.frame);
        }
        Step::ShowNotice => {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            state.frame.close_notice = true;
            come_to_front(ctx, &mut state.frame);
        }
    }
    Frame::Draw
}

/// "Close all windows" in the taskbar also closes windows that are behind others,
/// where nobody would see the question. Only for a click: a game that starts must
/// not lose the front.
fn come_to_front(ctx: &egui::Context, frame: &mut crate::state::Frame) {
    let (minimized, focused) = ctx.input(|i| (i.viewport().minimized, i.viewport().focused));
    if minimized == Some(true) {
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
    }
    if focused == Some(false) {
        // Not `ViewportCommand::Focus`: that presses Alt for it, which goes to
        // the program in front.
        frame.want_front = true;
        ctx.request_repaint();
    }
}

fn facts(ctx: &egui::Context, state: &FastRecUiState) -> Facts {
    let snapshot = &state.snapshot;
    Facts {
        told_to_close: state.frame.quit.load(Ordering::Relaxed) || state.frame.close_now,
        close_clicked: ctx.input(|i| i.viewport().close_requested()),
        saving_edit: state.editor_save.is_some(),
        allowed: state.frame.may_close,
        worth_a_notice: state.link.up
            && (snapshot.capture.wanted || snapshot.recording.on)
            && !snapshot.config.app.close_without_notice,
    }
}

pub fn close_window(ctx: &egui::Context, state: &mut FastRecUiState) {
    state.frame.may_close = true;
    ctx.send_viewport_cmd(ViewportCommand::Close);
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUIET: Facts = Facts {
        told_to_close: false,
        close_clicked: false,
        saving_edit: false,
        allowed: false,
        worth_a_notice: true,
    };

    #[test]
    fn stays_open_by_itself() {
        assert_eq!(next_step(&QUIET), Step::Nothing);
        assert_eq!(next_step(&Facts { saving_edit: true, ..QUIET }), Step::Nothing);
    }

    #[test]
    fn told_to_close_waits_for_the_edit() {
        let told = Facts { told_to_close: true, ..QUIET };
        assert_eq!(next_step(&told), Step::CloseNow);
        assert_eq!(next_step(&Facts { saving_edit: true, ..told }), Step::Nothing);
    }

    #[test]
    fn a_changed_picture_is_asked_about_once() {
        assert!(asks_about_photo(true, false, false), "a game starts, or Quit in the tray");
        assert!(!asks_about_photo(true, false, true), "the answer was to keep editing");
        assert!(asks_about_photo(true, true, true) && asks_about_photo(false, true, false));
        assert!(!asks_about_photo(false, false, false));
    }

    #[test]
    fn close_button() {
        let clicked = Facts { close_clicked: true, ..QUIET };
        assert_eq!(next_step(&clicked), Step::ShowNotice);
        assert_eq!(next_step(&Facts { allowed: true, ..clicked }), Step::Nothing);
        assert_eq!(next_step(&Facts { worth_a_notice: false, ..clicked }), Step::Nothing);
        // An edit being saved comes first, even when closing was allowed.
        let saving = Facts { saving_edit: true, allowed: true, told_to_close: true, ..clicked };
        assert_eq!(next_step(&saving), Step::AskAboutEdit);
    }
}
