//! The marks of a stopwatch: rings and rulers of fine lines, and the hand that
//! points at one of them. They are what makes a FastRec window look like one.

use egui::{Color32, Painter, Pos2, Shape, Stroke, Vec2};

use super::theme::color;

/// Every how many marks one is longer.
const LONG_EVERY: usize = 5;

/// `share` of a turn, from the top, clockwise.
pub fn direction(share: f32) -> Vec2 {
    Vec2::angled((share - 0.25) * std::f32::consts::TAU)
}

pub fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgba_premultiplied(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()), mix(a.a(), b.a()))
}

/// The colour of a mark that the hand passed `age` ago, from 0 (just now) to 1
/// (the oldest that is kept).
fn trail(age: f32, hand: Color32) -> Color32 {
    const GLOW: f32 = 0.10;
    if age < GLOW {
        return blend(hand, color::TEXT, age / GLOW);
    }
    blend(color::TEXT, color::TEXT_DIM, (age - GLOW) / (1.0 - GLOW))
}

/// What a round dial shows.
#[derive(Clone, Copy)]
pub struct Dial {
    pub center: Pos2,
    /// To the outer end of the marks.
    pub radius: f32,
    /// Where the hand is, as a share of a turn.
    pub at: f32,
    /// How much of the turn behind the hand is lit.
    pub lit: f32,
    pub hand: Color32,
    /// Without a hand it is at rest.
    pub running: bool,
}

impl Dial {
    /// Marks around the edge: as many as there is room for, in whole minutes.
    fn marks(self) -> usize {
        if self.radius < 26.0 { 20 } else if self.radius < 84.0 { 60 } else { 120 }
    }

    pub fn paint(self, p: &Painter) {
        let n = self.marks();
        let long = (self.radius * 0.115).max(3.0);
        let width = (self.radius / 75.0).clamp(1.2, 2.0);
        for i in 0..n {
            let share = i as f32 / n as f32;
            // Rounding must not make the mark under the hand the oldest one.
            let behind = (self.at - share + 0.5 / n as f32).rem_euclid(1.0);
            let ink = if behind < self.lit { trail(behind / self.lit.max(0.05), self.hand) } else { color::LINE };
            let len = if i % LONG_EVERY == 0 { long } else { long * 0.6 };
            let to = direction(share);
            p.line_segment([self.center + to * (self.radius - len), self.center + to * self.radius], Stroke::new(width, ink));
        }
        if self.running {
            let from = self.radius - long * 2.3;
            hand(p, self.center + direction(self.at) * from, self.center + direction(self.at) * (self.radius + long * 0.25), width * 2.2, self.hand);
        }
    }
}

/// A hand: wide where it starts, a fine point where it ends.
pub fn hand(p: &Painter, from: Pos2, tip: Pos2, width: f32, ink: Color32) {
    let across = (tip - from).normalized().rot90() * width / 2.0;
    p.add(Shape::convex_polygon(vec![from + across, tip + across * 0.35, tip - across * 0.35, from - across], ink, Stroke::NONE));
}

/// Marks from `from` to `to`, growing towards `side`. The first `lit` of them
/// (a share) are lit in `ink`.
pub fn ruler(p: &Painter, from: Pos2, to: Pos2, side: Vec2, lit: f32, ink: Color32) {
    const STEP: f32 = 7.0;
    let whole = to - from;
    let n = (whole.length() / STEP).floor().max(1.0) as usize;
    let lit = if lit <= 0.0 { 0 } else { ((lit.min(1.0) * n as f32).round() as usize).max(1) };
    let snap = |v: Pos2| {
        let px = p.ctx().pixels_per_point();
        Pos2::new(((v.x * px).floor() + 0.5) / px, ((v.y * px).floor() + 0.5) / px)
    };
    for i in 0..=n {
        let at = snap(from + whole * (i as f32 / n as f32));
        let len = if i % LONG_EVERY == 0 { 1.0 } else { 0.55 };
        p.line_segment([at, at + side * len], Stroke::new(1.2_f32, if i < lit { ink } else { color::LINE }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_starts_at_the_top_and_goes_right() {
        assert!((direction(0.0) - Vec2::new(0.0, -1.0)).length() < 1e-5);
        assert!((direction(0.25) - Vec2::new(1.0, 0.0)).length() < 1e-5);
    }

    #[test]
    fn the_trail_goes_from_the_hand_to_dim() {
        assert_eq!(trail(0.0, color::ACCENT_DEFAULT), color::ACCENT_DEFAULT);
        assert_eq!(trail(1.0, color::ACCENT_DEFAULT), color::TEXT_DIM);
    }
}
