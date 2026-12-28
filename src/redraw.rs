//! How a video gets its next picture onto the screen.

use std::time::Duration;

/// Has the window drawn once, right away. After `request_repaint` egui draws it
/// twice, to give a layout time to settle. A video would do that for each of its
/// pictures.
pub fn once(ctx: &egui::Context) {
    ctx.request_repaint_after(Duration::from_nanos(1));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Draws, and says whether the window has to be drawn again at once.
    fn draw(ctx: &egui::Context, ui: impl FnMut(&egui::Context)) -> bool {
        let drawn = ctx.run(egui::RawInput::default(), ui);
        drawn.viewport_output[&egui::ViewportId::ROOT].repaint_delay.is_zero()
    }

    fn at_rest() -> egui::Context {
        let ctx = egui::Context::default();
        while draw(&ctx, |_| {}) {}
        ctx
    }

    fn draws_after(ask: impl Fn(&egui::Context)) -> usize {
        let ctx = at_rest();
        ask(&ctx);
        assert!(ctx.has_requested_repaint());
        1 + std::iter::from_fn(|| draw(&ctx, |_| {}).then_some(())).count()
    }

    #[test]
    fn a_picture_is_drawn_once() {
        assert_eq!(draws_after(once), 1);
        // Once egui no longer does this, `once` has no use any more.
        assert_eq!(draws_after(egui::Context::request_repaint), 2);
    }

    #[test]
    fn one_that_comes_while_the_window_is_drawn_is_not_lost() {
        let ctx = at_rest();
        assert!(draw(&ctx, once));
        assert!(!draw(&ctx, |_| {}));
    }
}
