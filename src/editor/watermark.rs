//! The FastRec watermark: a small tag at the bottom left of a video. That corner
//! is the one games use least.

use std::sync::OnceLock;

use image::RgbaImage;

/// Its height and its distance from the edges, as shares of the short side.
const HIGH: f32 = 0.05;
const AWAY: f32 = 0.0315;

/// The tag, larger than it shows in most videos.
pub fn picture() -> &'static RgbaImage {
    static PICTURE: OnceLock<RgbaImage> = OnceLock::new();
    PICTURE.get_or_init(|| {
        let png = include_bytes!("../../assets/outro/watermark.png");
        image::load_from_memory(png).map(|p| p.into_rgba8()).unwrap_or_else(|_| RgbaImage::new(2, 2))
    })
}

/// Its place in a video of a size: left, top, width, height.
pub fn place(w: f32, h: f32) -> [f32; 4] {
    let (short, (pw, ph)) = (w.min(h), picture().dimensions());
    let (high, away) = (short * HIGH, short * AWAY);
    [away, h - away - high, high * pw as f32 / ph as f32, high]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_at_the_bottom_left_and_as_large_in_tall_videos() {
        assert_eq!(picture().dimensions(), (400, 108));
        let (wide, tall) = (place(1920.0, 1080.0), place(1080.0, 1920.0));
        assert_eq!((wide[2], wide[3], wide[0]), (tall[2], tall[3], tall[0]));
        assert_eq!(wide[3].round(), 54.0);
        assert!(wide[0] > 0.0 && (1080.0 - wide[1] - wide[3] - wide[0]).abs() < 0.01);
    }
}
