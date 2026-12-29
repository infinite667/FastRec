//! Design tokens. The only place colours, radii, spacing and type sizes are defined.
//!
//! Three colours: black dials, white marks, and one purple hand that always points
//! at what counts now, like a stopwatch. See `DESIGN.md` and `ui_kit::dial`.
//!
//! Style rules:
//! - Surfaces are separated by tone, not borders. Borders only on floating
//!   layers (dialogs, menus, popovers).
//! - Navigation and buttons are black and white. The main button is white.
//! - The accent colour is reserved for "live" state: toggles, tick-boxes,
//!   the playhead, recording indicators.

use egui::{Color32, FontFamily, FontId};

/// Tells the buttons in `ui` that they lie on `color::POPOVER`.
pub fn on_popover(ui: &mut egui::Ui) {
    ui.visuals_mut().widgets.inactive.weak_bg_fill = color::GREY_BUTTON;
}

/// What grey buttons are filled with here: at rest and under the pointer.
pub fn grey_button(ui: &egui::Ui) -> (Color32, Color32) {
    if ui.visuals().widgets.inactive.weak_bg_fill == color::GREY_BUTTON {
        (color::GREY_BUTTON, color::GREY_BUTTON_HOVER)
    } else {
        (color::RAISED, color::HOVER)
    }
}

/// Surface and text colours, darkest to lightest.
pub mod color {
    use egui::Color32;

    /// Content frame (the rounded panel inset in the window).
    pub const BG: Color32 = Color32::from_rgb(16, 15, 21);
    /// Window background: behind the rail, library panel and frame.
    pub const SIDE: Color32 = Color32::from_rgb(8, 7, 11);
    /// The line around the picture in the editor: shows where it ends on black.
    pub const PICTURE_EDGE: Color32 = Color32::from_rgb(78, 72, 98);
    /// Cards, inputs, grouped setting blocks.
    pub const SURFACE: Color32 = Color32::from_rgb(25, 23, 32);
    /// Secondary buttons, selected rows, dropdowns.
    pub const RAISED: Color32 = Color32::from_rgb(36, 33, 47);
    /// Hover state for anything on `RAISED` or `SURFACE`.
    pub const HOVER: Color32 = Color32::from_rgb(48, 44, 62);
    /// Back of a button without one of its own (icon buttons, Cancel) under the
    /// pointer. Let through, so it is lighter than whatever it lies on.
    pub const HOVER_VEIL: Color32 = Color32::from_rgba_premultiplied(24, 22, 31, 24);
    /// Dialogs, menus, popovers.
    pub const POPOVER: Color32 = Color32::from_rgb(29, 27, 38);
    /// Right-click menus and dropdown lists: darker than pop-outs, with a
    /// visible edge and dividers, and brighter text.
    pub const MENU: Color32 = Color32::from_rgb(17, 16, 22);
    pub const MENU_EDGE: Color32 = Color32::from_rgb(58, 53, 74);
    pub const MENU_DIVIDER: Color32 = Color32::from_rgb(50, 46, 64);
    pub const MENU_HOVER: Color32 = Color32::from_rgb(42, 38, 55);
    pub const TEXT_BRIGHT: Color32 = Color32::from_rgb(255, 255, 255);
    /// Inset box inside a pop-out (status area, hotkey field).
    pub const INSET: Color32 = Color32::from_rgb(10, 9, 14);
    /// Border for floating layers only.
    pub const LINE: Color32 = Color32::from_rgb(58, 53, 74);
    /// Edge of the content frame and of cards: dark, never white.
    pub const FRAME_LINE: Color32 = Color32::from_rgb(36, 33, 46);
    /// Hairline divider inside a surface (e.g. between setting rows).
    pub const LINE_SOFT: Color32 = Color32::from_rgb(36, 33, 46);
    /// Thin edge around a hovered clip card.
    pub const CARD_EDGE_HOVER: Color32 = Color32::from_rgb(98, 90, 126);
    /// Grey buttons on dialogs and pop-outs, where `RAISED` would not be seen,
    /// and their hover.
    pub const GREY_BUTTON: Color32 = Color32::from_rgb(52, 47, 67);
    pub const GREY_BUTTON_HOVER: Color32 = Color32::from_rgb(66, 60, 86);
    /// Key caps in the top bar and settings.
    pub const KEYCAP: Color32 = Color32::from_rgb(52, 47, 67);
    /// Full-screen dimming behind a dialog.
    pub const SCRIM: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 150);

    pub const TEXT: Color32 = Color32::from_rgb(247, 245, 255);
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(186, 181, 201);
    pub const TEXT_DIM: Color32 = Color32::from_rgb(130, 124, 150);
    /// Text drawn on a white (primary) button.
    pub const ON_PRIMARY: Color32 = Color32::from_rgb(16, 13, 24);
    /// Primary (white) button and its hover.
    pub const PRIMARY: Color32 = Color32::from_rgb(247, 245, 255);
    pub const PRIMARY_HOVER: Color32 = Color32::from_rgb(255, 255, 255);

    pub const DANGER: Color32 = Color32::from_rgb(255, 77, 77);
    pub const DANGER_BG: Color32 = Color32::from_rgba_premultiplied(41, 8, 8, 41);
    pub const DANGER_BG_HOVER: Color32 = Color32::from_rgba_premultiplied(61, 12, 12, 61);
    /// Fill of the "Start recording" button and its hover.
    pub const RECORD: Color32 = Color32::from_rgb(226, 52, 60);
    pub const RECORD_HOVER: Color32 = Color32::from_rgb(240, 68, 76);
    pub const WARNING: Color32 = Color32::from_rgb(245, 166, 35);
    pub const FAVORITE: Color32 = Color32::from_rgb(196, 166, 255);

    /// Accent, used sparingly: switches that are on, ticks, small dots, the
    /// playhead and the button that saves your work. Selections and sliders
    /// are white or grey.
    pub const ACCENT_DEFAULT: Color32 = Color32::from_rgb(155, 112, 255);
    /// The purple main button (saving your work), deep enough for white
    /// letters, and under the pointer.
    pub const ACCENT_BUTTON: Color32 = Color32::from_rgb(128, 82, 239);
    pub const ACCENT_HOVER: Color32 = Color32::from_rgb(145, 102, 250);
    /// Soft accent tint behind a tick in a notification (premultiplied, ~15%).
    pub const ACCENT_SOFT: Color32 = Color32::from_rgba_premultiplied(23, 17, 38, 38);
}

/// Colours of the editor's tracks, so every kind is known at a glance: a deep
/// fill and a light ink of the same hue.
pub mod track {
    use egui::Color32;

    #[derive(Clone, Copy, PartialEq, Debug)]
    pub struct Tint {
        pub fill: Color32,
        pub ink: Color32,
    }

    const fn tint(fill: (u8, u8, u8), ink: (u8, u8, u8)) -> Tint {
        Tint { fill: Color32::from_rgb(fill.0, fill.1, fill.2), ink: Color32::from_rgb(ink.0, ink.1, ink.2) }
    }

    pub const VIDEO: Tint = tint((38, 36, 50), (196, 192, 214));
    pub const GAME: Tint = tint((60, 40, 110), (192, 164, 255));
    pub const MIC: Tint = tint((66, 63, 78), (246, 244, 255));
    pub const CHAT: Tint = tint((36, 44, 104), (150, 168, 255));
    pub const MUSIC: Tint = tint((86, 34, 92), (240, 162, 246));
    pub const TEXT: Tint = tint((26, 24, 34), (226, 214, 255));

    /// By the name of a clip's sound track.
    pub fn of_sound(name: &str) -> Tint {
        let n = name.to_ascii_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
        if has(&["mic"]) {
            MIC
        } else if has(&["voice", "chat", "comm", "discord"]) {
            CHAT
        } else if has(&["music", "spotify"]) {
            MUSIC
        } else {
            GAME
        }
    }
}

/// Spacing scale in points. Use these instead of literal numbers.
pub mod space {
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 8.0;
    pub const MD: f32 = 12.0;
    pub const LG: f32 = 16.0;
    pub const XL: f32 = 20.0;
    pub const XXL: f32 = 24.0;
}

/// Corner radii.
pub mod radius {
    pub const SM: f32 = 6.0;
    pub const MD: f32 = 9.0;
    pub const LG: f32 = 16.0;
}

/// Fixed component sizes.
pub mod size {
    pub const BUTTON_H: f32 = 34.0;
    pub const BUTTON_H_SMALL: f32 = 28.0;
    pub const ICON: f32 = 18.0;
    pub const DIALOG_W: f32 = 360.0;
    pub const TOGGLE_W: f32 = 34.0;
    pub const TOGGLE_H: f32 = 20.0;
}

/// Font family names registered by [`super::fonts::install`].
pub const SEMIBOLD: &str = "fastrec-semibold";

pub fn semibold() -> FontFamily {
    FontFamily::Name(SEMIBOLD.into())
}

/// The letters of gauges and road signs (Bahnschrift, part of Windows): for
/// titles, times and other numbers that are read at a glance.
pub const GAUGE: &str = "fastrec-gauge";

pub fn gauge() -> FontFamily {
    FontFamily::Name(GAUGE.into())
}

/// Type scale.
pub mod text {
    use super::{gauge, semibold, FontFamily, FontId};

    /// Large numbers on a dial.
    pub fn reading(size: f32) -> FontId {
        FontId::new(size, gauge())
    }

    pub fn caption() -> FontId {
        FontId::new(12.0, FontFamily::Proportional)
    }
    pub fn body() -> FontId {
        FontId::new(13.0, FontFamily::Proportional)
    }
    pub fn label() -> FontId {
        FontId::new(13.0, semibold())
    }
    pub fn title() -> FontId {
        FontId::new(16.0, gauge())
    }
    pub fn heading() -> FontId {
        FontId::new(22.0, gauge())
    }
    /// Top navigation bar labels.
    pub fn nav() -> FontId {
        FontId::new(14.5, semibold())
    }
    /// Right-click and dropdown menu rows (larger than body).
    pub fn menu() -> FontId {
        FontId::new(14.5, FontFamily::Proportional)
    }
    /// Uppercase section label in side panels (FOLDERS, GAMES).
    pub fn section() -> FontId {
        FontId::new(11.0, semibold())
    }
}

/// For what draws without egui, such as the bar of a screenshot.
pub const fn rgb(of: Color32) -> [u8; 3] {
    [of.r(), of.g(), of.b()]
}

/// Picks dark or light text so it stays readable on `bg`.
pub fn contrasting_text(bg: Color32) -> Color32 {
    let lum = 0.299 * bg.r() as f32 + 0.587 * bg.g() as f32 + 0.114 * bg.b() as f32;
    if lum > 145.0 {
        color::ON_PRIMARY
    } else {
        Color32::WHITE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contrast_picks_dark_ink_on_light_backgrounds() {
        assert_eq!(contrasting_text(color::PRIMARY), color::ON_PRIMARY);
        assert_eq!(contrasting_text(color::BG), Color32::WHITE);
        assert_eq!(contrasting_text(color::ACCENT_BUTTON), Color32::WHITE);
    }
}
