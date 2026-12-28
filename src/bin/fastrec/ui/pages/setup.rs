//! First-run setup: a stopwatch on the left whose hand goes on with each page,
//! and one page at a time on the right. The last one is the real thing: press the
//! key and get the first clip. Nothing scrolls. No account or sign-in. What the
//! pages hold is in `settings::setup_pages`.

use egui::{Align, Align2, CursorIcon, Id, Layout, Order, Pos2, Rect, RichText, Rounding, Sense, Stroke, Ui, UiBuilder, Vec2};
use fastrec::ui_kit::dial::Dial;
use fastrec::ui_kit::theme::{color, space, text};
use fastrec::ui_kit::{paint_tick, Button};

use super::settings::setup_pages as pages;
use crate::state::{FastRecUiState};
use crate::ui::tr_ui;

struct Step {
    /// Under the stopwatch.
    name: &'static str,
    title: &'static str,
    hint: &'static str,
    body: fn(&mut Ui, &mut FastRecUiState, f64),
}

const STEPS: [Step; 4] = [
    Step {
        name: "Your clips",
        title: "What should one key press save?",
        hint: "FastRec always remembers the last moments. You decide how many.",
        body: pages::clips,
    },
    Step {
        name: "Your sound",
        title: "Can they hear you?",
        hint: "Say something, then listen to how a clip would sound.",
        body: pages::sound,
    },
    Step {
        name: "Your PC",
        title: "How sharp, and where to?",
        hint: "The marked one suits this PC.",
        body: pages::computer,
    },
    Step {
        name: "First clip",
        title: "Now try it",
        hint: "FastRec is already recording. Save your first clip right here.",
        body: pages::first_clip,
    },
];

const SIDE_W: f32 = 268.0;
const DIAL_R: f32 = 84.0;
const NAME_H: f32 = 34.0;
/// Widest the pages get, and the height they are centred for.
const COLUMN: Vec2 = Vec2::new(700.0, 560.0);

pub(in crate::ui) fn render(ctx: &egui::Context, state: &mut FastRecUiState, now_secs: f64) {
    let step = state.first_run.step.min(STEPS.len() - 1);
    let screen = ctx.screen_rect();

    // One solid layer over the whole app. It sits below the menu layer, so
    // dropdowns open on top of it. It also covers the title bar, so it moves
    // the window when dragged and has its own window buttons.
    egui::Area::new(Id::new("page_setup"))
        .order(Order::Middle)
        .fixed_pos(screen.left_top())
        .constrain(false)
        .show(ctx, |ui| {
            let bg = ui.allocate_rect(screen, Sense::click_and_drag());
            ui.painter().rect_filled(screen, Rounding::ZERO, color::BG);
            if bg.drag_started() {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            let side = screen.with_max_x(screen.left() + SIDE_W);
            stopwatch(ui, state, side, step);
            top_corners(ui, ctx, screen.with_min_x(side.right()), state, now_secs);

            let avail = screen.with_min_x(side.right()).shrink2(Vec2::new(space::XXL + space::SM, 0.0));
            let h = COLUMN.y.min(avail.height() - 76.0);
            let top = (avail.center().y - h * 0.5).max(avail.top() + 52.0);
            let w = COLUMN.x.min(avail.width());
            let col = Rect::from_min_size(Pos2::new(avail.center().x - w * 0.5, top), Vec2::new(w, h));
            let mut page = ui.new_child(UiBuilder::new().max_rect(col).layout(Layout::top_down(Align::Min)));
            page.spacing_mut().item_spacing = Vec2::ZERO;
            let s = &STEPS[step];
            page.label(RichText::new(tr_ui(s.title)).font(text::reading(28.0)).color(color::TEXT));
            page.add_space(space::XS + 2.0);
            page.label(RichText::new(tr_ui(s.hint)).font(text::body()).color(color::TEXT_MUTED));
            page.add_space(space::XL);
            page.push_id(step, |ui| (s.body)(ui, state, now_secs));

            let foot = Rect::from_min_max(Pos2::new(col.left(), col.bottom() - 36.0), col.max);
            let mut foot = ui.new_child(UiBuilder::new().max_rect(foot).layout(Layout::right_to_left(Align::Center)));
            footer(&mut foot, state, step, now_secs);
        });
}

/// Language on the left, window buttons on the right.
fn top_corners(ui: &mut Ui, ctx: &egui::Context, screen: Rect, state: &mut FastRecUiState, now_secs: f64) {
    let bar = Rect::from_min_size(screen.min, Vec2::new(screen.width(), 48.0)).shrink2(Vec2::new(space::SM, 0.0));
    let mut left = ui.new_child(UiBuilder::new().max_rect(bar).layout(Layout::left_to_right(Align::Center)));
    left.spacing_mut().item_spacing.x = space::SM;
    left.add_space(space::SM);
    left.label(RichText::new(tr_ui("Language")).font(text::body()).color(color::TEXT_MUTED));
    super::settings::language_dropdown(&mut left, "setup_language", 130.0, state, now_secs);
    let mut right = ui.new_child(UiBuilder::new().max_rect(bar).layout(Layout::right_to_left(Align::Center)));
    right.spacing_mut().item_spacing.x = 2.0;
    for (icon, cmd) in [
        (crate::ui::WindowButton::Close, egui::ViewportCommand::Close),
        (crate::ui::WindowButton::Minimize, egui::ViewportCommand::Minimized(true)),
    ] {
        if crate::ui::window_ctrl_button(&mut right, icon).clicked() {
            ctx.send_viewport_cmd(cmd);
        }
    }
}

/// The hand goes a quarter further with each page. Those already seen can be
/// clicked to go back.
fn stopwatch(ui: &mut Ui, state: &mut FastRecUiState, side: Rect, step: usize) {
    ui.painter().rect_filled(side, Rounding::ZERO, color::SIDE);
    ui.painter().vline(side.right(), side.y_range(), Stroke::new(1.0_f32, color::FRAME_LINE));
    let names_h = NAME_H * STEPS.len() as f32;
    let top = side.center().y - (DIAL_R * 2.0 + space::XXL * 1.5 + names_h) / 2.0;
    let center = Pos2::new(side.center().x, top + DIAL_R);
    let done = if state.first_run.has_clip(state.snapshot.library.clips.len()) { STEPS.len() } else { step };
    let at = ui.ctx().animate_value_with_time(Id::new("setup_hand"), done as f32 / STEPS.len() as f32, 0.45);
    ui.painter().circle_filled(center, DIAL_R, color::SURFACE);
    let radius = DIAL_R * 0.95;
    Dial { center, radius, at: at.fract(), lit: at, hand: color::ACCENT_DEFAULT, running: true }.paint(ui.painter());
    let count = format!("{}/{}", step + 1, STEPS.len());
    ui.painter().text(center, Align2::CENTER_CENTER, count, text::reading(34.0), color::TEXT_BRIGHT);

    let left = side.left() + 72.0;
    for (i, s) in STEPS.iter().enumerate() {
        let y = top + DIAL_R * 2.0 + space::XXL * 1.5 + NAME_H * (i as f32 + 0.5);
        let r = Rect::from_center_size(Pos2::new(side.center().x, y), Vec2::new(side.width() - 48.0, NAME_H));
        let resp = ui.interact(r, Id::new(("page_setup_step", i)), Sense::click());
        let back = i < step;
        let mark = Pos2::new(left, y);
        if back {
            paint_tick(ui.painter(), mark, true);
        } else {
            let c = if i == step { color::ACCENT_DEFAULT } else { color::HOVER };
            ui.painter().circle_filled(mark, if i == step { 5.0 } else { 3.5 }, c);
        }
        let fg = if i == step || (back && resp.hovered()) {
            color::TEXT
        } else if back {
            color::TEXT_MUTED
        } else {
            color::TEXT_DIM
        };
        ui.painter().text(Pos2::new(left + 22.0, y), Align2::LEFT_CENTER, tr_ui(s.name), text::label(), fg);
        if back && resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            go_to(state, i);
        }
    }
}

fn footer(ui: &mut Ui, state: &mut FastRecUiState, step: usize, now_secs: f64) {
    ui.spacing_mut().item_spacing.x = space::SM;
    let last = step + 1 == STEPS.len();
    if ui.add(Button::accent(tr_ui(if last { "Open FastRec" } else { "Next" }))).clicked() {
        if last {
            finish(state, now_secs);
        } else {
            go_to(state, step + 1);
        }
    }
    if step > 0 && ui.add(Button::secondary(tr_ui("Back"))).clicked() {
        go_to(state, step - 1);
    }
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        if !last && ui.add(Button::ghost(tr_ui("Skip, the defaults are fine"))).clicked() {
            finish(state, now_secs);
        }
    });
}

fn go_to(state: &mut FastRecUiState, step: usize) {
    state.settings.rebind = None;
    state.pages.sound_check.stop();
    state.first_run.step = step;
    state.first_run.clips_before = None;
}

fn finish(state: &mut FastRecUiState, now_secs: f64) {
    go_to(state, 0);
    state.first_run.again = false;
    state.snapshot.config.app.welcomed = true;
    state.push_config_update(now_secs);
}
