//! Covers the app until the recorder has answered for the first time.

use super::tr_ui;
use crate::art::paint_rounded_image;
use crate::state::FastRecUiState;
use eframe::egui::{
    self, pos2, text::LayoutJob, vec2, Align, Align2, Area, Color32, Id, Order, Painter, Pos2,
    Rect, Rounding, Sense, TextureHandle,
};
use fastrec::ui_kit::dial;
use fastrec::ui_kit::theme::{color, space, text};
use std::time::Duration;

const FADE_SECS: f32 = 0.16;
const COLUMN: egui::Vec2 = vec2(260.0, 164.0);
/// The dial around the logo.
const DIAL_R: f32 = 44.0;
const SLOW_AFTER: f64 = 15.0;
const GIVE_UP_AFTER: f64 = 30.0;

pub fn render(ctx: &egui::Context, state: &mut FastRecUiState, now: f64) {
    let id = Id::new("start_overlay");
    let waiting = !state.link.answered;
    let shown = ctx.animate_bool_with_time(id, waiting, FADE_SECS);
    if shown <= 0.0 {
        state.link.waiting_since = None;
        return;
    }
    let since = *state.link.waiting_since.get_or_insert(now);
    let waited = (now - since).max(0.0);
    // The first animation value is the target itself, so the way in is ours.
    let alpha = shown * (waited as f32 / FADE_SECS).min(1.0);

    let screen = ctx.screen_rect();
    Area::new(id).order(Order::Foreground).fixed_pos(screen.min).fade_in(false).show(ctx, |ui| {
        ui.allocate_rect(screen, Sense::click_and_drag());
        ui.set_opacity(alpha);
        ui.painter().rect_filled(screen, 0.0, color::BG);
        let column = Rect::from_center_size(screen.center(), COLUMN);
        paint_column(ui.painter(), column, state.pictures.app_icon.as_ref(), waited);
    });
    ctx.request_repaint_after(Duration::from_millis(16));
}

fn paint_column(painter: &Painter, column: Rect, logo: Option<&TextureHandle>, waited: f64) {
    let middle = column.center().x;
    let mut y = column.top();
    let center = pos2(middle, y + DIAL_R);
    let at = turn(waited);
    dial::Dial { center, radius: DIAL_R, at, lit: 0.35, hand: color::ACCENT_DEFAULT, running: true }.paint(painter);
    if let Some(logo) = logo {
        let place = Rect::from_center_size(center, vec2(30.0, 30.0));
        let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        paint_rounded_image(painter, logo.id(), place, Rounding::same(6.6), whole, Color32::WHITE);
    }
    y += DIAL_R * 2.0 + space::LG;
    let title = tr_ui("Starting FastRec");
    let drawn =
        painter.text(pos2(middle, y), Align2::CENTER_TOP, title, text::label(), color::TEXT);
    y = drawn.bottom() + space::XS;

    let mut job = LayoutJob::simple(
        status_line(waited).to_owned(),
        text::caption(),
        color::TEXT_MUTED,
        COLUMN.x,
    );
    job.halign = Align::Center;
    let line = painter.layout_job(job);
    painter.galley(pos2(middle, y), line, color::TEXT_MUTED);
}

fn status_line(waited: f64) -> &'static str {
    if waited <= SLOW_AFTER {
        tr_ui("Getting the recorder ready…")
    } else if waited <= GIVE_UP_AFTER {
        tr_ui("This takes longer than usual…")
    } else {
        tr_ui("The recorder does not start. Restarting the PC may help.")
    }
}

/// Where the hand is, as a share of a turn. Slower once it takes long.
fn turn(waited: f64) -> f32 {
    // Added up in two parts, so that nothing jumps when it slows down.
    let turns = waited.min(SLOW_AFTER) * 0.8 + (waited - SLOW_AFTER).max(0.0) * 0.4;
    turns.fract() as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_by_waiting_time() {
        assert!(status_line(0.0).starts_with("Getting"));
        assert!(status_line(15.0).starts_with("Getting"));
        assert!(status_line(15.1).starts_with("This takes"));
        assert!(status_line(30.1).starts_with("The recorder"));
    }

    #[test]
    fn the_hand_does_not_jump_when_it_slows_down() {
        // It passes the top right then, where a turn starts over at 0.
        let step = (turn(15.01) - turn(14.99)).rem_euclid(1.0);
        assert!((0.0..0.05).contains(&step), "{step}");
        assert_eq!(turn(0.0), 0.0);
    }
}
