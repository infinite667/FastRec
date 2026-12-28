//! A volume in decibels: a scale like the edge of a stopwatch with a hand to
//! drag, and over it how loud the sound is right now.

use egui::{Align2, Color32, CursorIcon, FontId, Id, Pos2, Rect, Rounding, Sense, Ui, Vec2};
use fastrec::audio::loudness::{self, DB_RANGE};
use fastrec::ui_kit::theme::color;

use crate::ui::tr_ui;

pub(in crate::ui) const FADER_H: f32 = 34.0;
/// Room for "+20 dB".
pub(in crate::ui) const DB_W: f32 = 52.0;
/// So close to it, the hand jumps to 0.
const SNAP: f32 = 0.7;
/// The meter goes from here to 0 dB.
const QUIETEST: f32 = -60.0;
const LOUD: f32 = -9.0;
const TOO_LOUD: f32 = -1.0;
const HAND: Vec2 = Vec2::new(4.0, 16.0);

/// `level` is the loudest moment of now, with 1.0 as the most a clip can hold;
/// the volume isn't in it yet. True if the value changed.
pub(in crate::ui) fn fader(ui: &mut Ui, id: impl std::hash::Hash, db: &mut f32, level: Option<f32>, width: f32) -> bool {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width.min(ui.available_width()).max(90.0), FADER_H), Sense::hover());
    let resp = ui.interact(rect, Id::new(("fader", id)), Sense::click_and_drag());
    let line = rect.shrink2(Vec2::new(HAND.x, 0.0));
    let (min, max) = (*DB_RANGE.start(), *DB_RANGE.end());
    let x_at = |db: f32| line.left() + (db.clamp(min, max) - min) / (max - min) * line.width();
    let before = *db;
    if resp.double_clicked() {
        *db = 0.0;
    } else if resp.dragged() || resp.clicked() {
        if let Some(p) = resp.interact_pointer_pos() {
            let at = min + ((p.x - line.left()) / line.width()).clamp(0.0, 1.0) * (max - min);
            *db = if at.abs() < SNAP { 0.0 } else { at.round() };
        }
    }

    let p = ui.painter();
    let meter = Rect::from_min_size(Pos2::new(line.left(), rect.top() + 4.0), Vec2::new(line.width(), 5.0));
    if let Some(level) = level {
        p.rect_filled(meter, Rounding::same(2.5), color::INSET);
        let now = loudness::to_db(level) + *db;
        let part = |db: f32| ((db - QUIETEST) / -QUIETEST).clamp(0.0, 1.0) * meter.width();
        for (from, to, fill) in [
            (QUIETEST, LOUD, color::TEXT_MUTED),
            (LOUD, TOO_LOUD, color::ACCENT_DEFAULT),
            (TOO_LOUD, 0.0, color::RECORD),
        ] {
            if now > from {
                let (a, b) = (part(from), part(now.min(to)));
                p.rect_filled(Rect::from_x_y_ranges(meter.left() + a..=meter.left() + b, meter.y_range()), Rounding::same(1.0), fill);
            }
        }
    }

    let y = if level.is_some() { rect.bottom() - 11.0 } else { rect.center().y };
    let mark = |x: f32, h: f32, c: Color32| {
        p.rect_filled(Rect::from_center_size(Pos2::new(x, y), Vec2::new(1.0, h)), Rounding::ZERO, c);
    };
    let mut at = min;
    while at <= max {
        mark(x_at(at), if at % 10.0 == 0.0 { 9.0 } else { 5.0 }, color::MENU_EDGE);
        at += 2.5;
    }
    let (zero, x) = (x_at(0.0), x_at(*db));
    mark(zero, 14.0, color::TEXT_MUTED);
    let filled = Rect::from_x_y_ranges(zero.min(x)..=zero.max(x), y - 1.5..=y + 1.5);
    p.rect_filled(filled, Rounding::ZERO, if *db > 0.0 { color::ACCENT_DEFAULT } else { color::TEXT_MUTED });
    let grown = if resp.hovered() || resp.dragged() { 2.0 } else { 0.0 };
    p.rect_filled(Rect::from_center_size(Pos2::new(x, y), HAND + Vec2::splat(grown)), Rounding::same(2.0), color::PRIMARY_HOVER);
    let tip = tr_ui("Double-click for 0 dB");
    if !resp.dragged() {
        resp.on_hover_cursor(CursorIcon::ResizeHorizontal).on_hover_text(tip);
    }
    (*db - before).abs() > f32::EPSILON
}

/// "+6 dB" at the right of `width`.
pub(in crate::ui) fn db_label(ui: &mut Ui, db: f32, font: FontId) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(DB_W, FADER_H), Sense::hover());
    let c = if db.round() == 0.0 { color::TEXT_MUTED } else { color::TEXT };
    ui.painter().text(r.right_center(), Align2::RIGHT_CENTER, loudness::words(db), font, c);
}
