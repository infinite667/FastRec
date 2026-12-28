//! Design tokens. The only place colours, radii, spacing and type sizes are defined.
//!
//! The look is that of a stopwatch: petrol dials, bone-white marks, and one orange
//! hand that always points at what counts now. See `DESIGN.md` and `ui_kit::dial`.
//!
//! Style rules:
//! - Surfaces are separated by tone, not borders. Borders only on floating
//!   layers (dialogs, menus, popovers).
//! - Navigation and buttons are petrol and bone. The main button is bone.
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
    pub const BG: Color32 = Color32::from_rgb(12, 27, 30);
    /// Window background: behind the rail, library panel and frame.
    pub const SIDE: Color32 = Color32::from_rgb(6, 17, 20);
    /// The line around the picture in the editor: shows where it ends on black.
    pub const PICTURE_EDGE: Color32 = Color32::from_rgb(62, 88, 92);
    /// Cards, inputs, grouped setting blocks.
    pub const SURFACE: Color32 = Color32::from_rgb(18, 37, 41);
    /// Secondary buttons, selected rows, dropdowns.
    pub const RAISED: Color32 = Color32::from_rgb(26, 49, 54);
    /// Hover state for anything on `RAISED` or `SURFACE`.
    pub const HOVER: Color32 = Color32::from_rgb(35, 62, 67);
    /// Back of a button without one of its own (icon buttons, Cancel) under the
    /// pointer. Let through, so it is lighter than whatever it lies on.
    pub const HOVER_VEIL: Color32 = Color32::from_rgba_premultiplied(16, 26, 28, 24);
    /// Dialogs, menus, popovers.
    pub const POPOVER: Color32 = Color32::from_rgb(23, 44, 49);
    /// Right-click menus and dropdown lists: darker than pop-outs, with a
    /// visible edge and dividers, and brighter text.
    pub const MENU: Color32 = Color32::from_rgb(11, 25, 28);
    pub const MENU_EDGE: Color32 = Color32::from_rgb(41, 68, 73);
    pub const MENU_DIVIDER: Color32 = Color32::from_rgb(40, 64, 69);
    pub const MENU_HOVER: Color32 = Color32::from_rgb(28, 52, 57);
    pub const TEXT_BRIGHT: Color32 = Color32::from_rgb(255, 252, 243);
    /// Inset box inside a pop-out (status area, hotkey field).
    pub const INSET: Color32 = Color32::from_rgb(5, 14, 17);
    /// Border for floating layers only.
    pub const LINE: Color32 = Color32::from_rgb(41, 66, 71);
    /// Edge of the content frame and of cards: dark, never white.
    pub const FRAME_LINE: Color32 = Color32::from_rgb(28, 49, 54);
    /// Hairline divider inside a surface (e.g. between setting rows).
    pub const LINE_SOFT: Color32 = Color32::from_rgb(27, 48, 53);
    /// Thin edge around a hovered clip card.
    pub const CARD_EDGE_HOVER: Color32 = Color32::from_rgb(74, 104, 108);
    /// Grey buttons on dialogs and pop-outs, where `RAISED` would not be seen,
    /// and their hover.
    pub const GREY_BUTTON: Color32 = Color32::from_rgb(42, 69, 75);
    pub const GREY_BUTTON_HOVER: Color32 = Color32::from_rgb(54, 84, 90);
    /// Key caps in the top bar and settings.
    pub const KEYCAP: Color32 = Color32::from_rgb(38, 64, 69);
    /// Full-screen dimming behind a dialog.
    pub const SCRIM: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 150);

    pub const TEXT: Color32 = Color32::from_rgb(240, 236, 224);
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(160, 178, 177);
    pub const TEXT_DIM: Color32 = Color32::from_rgb(104, 128, 129);
    /// Text drawn on a white (primary) button.
    pub const ON_PRIMARY: Color32 = Color32::from_rgb(20, 14, 8);
    /// Primary (white) button and its hover.
    pub const PRIMARY: Color32 = Color32::from_rgb(240, 236, 224);
    pub const PRIMARY_HOVER: Color32 = Color32::from_rgb(255, 252, 243);

    pub const DANGER: Color32 = Color32::from_rgb(255, 77, 77);
    pub const DANGER_BG: Color32 = Color32::from_rgba_premultiplied(41, 8, 8, 41);
    pub const DANGER_BG_HOVER: Color32 = Color32::from_rgba_premultiplied(61, 12, 12, 61);
    /// Fill of the "Start recording" button and its hover.
    pub const RECORD: Color32 = Color32::from_rgb(226, 52, 60);
    pub const RECORD_HOVER: Color32 = Color32::from_rgb(240, 68, 76);
    pub const WARNING: Color32 = Color32::from_rgb(245, 166, 35);
    pub const SUCCESS: Color32 = Color32::from_rgb(62, 207, 142);
    pub const FAVORITE: Color32 = Color32::from_rgb(255, 209, 102);

    /// Accent, used sparingly: switches that are on, ticks, small dots, the
    /// playhead and the button that saves your work. Selections and sliders
    /// are white or grey.
    pub const ACCENT_DEFAULT: Color32 = Color32::from_rgb(255, 128, 56);
    /// The orange main button (saving your work) under the pointer.
    pub const ACCENT_HOVER: Color32 = Color32::from_rgb(255, 152, 92);
    /// Soft accent tint behind a tick in a notification (premultiplied, ~15%).
    pub const ACCENT_SOFT: Color32 = Color32::from_rgba_premultiplied(38, 19, 8, 38);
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

    pub const VIDEO: Tint = tint((36, 42, 56), (178, 196, 232));
    pub const GAME: Tint = tint((14, 62, 56), (94, 214, 188));
    pub const MIC: Tint = tint((58, 40, 98), (182, 158, 255));
    pub const CHAT: Tint = tint((28, 54, 100), (128, 176, 255));
    pub const MUSIC: Tint = tint((86, 32, 68), (246, 150, 204));
    pub const TEXT: Tint = tint((92, 64, 18), (250, 206, 110));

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
    /// Top navigation bar labels (a touch larger, like Medal's).
    pub fn nav() -> FontId {
        FontId::new(14.5, semibold())
    }
    /// Right-click and dropdown menu rows (larger than body, like Medal).
    pub fn menu() -> FontId {
        FontId::new(14.5, FontFamily::Proportional)
    }
    /// Uppercase section label in side panels (FOLDERS, GAMES).
    pub fn section() -> FontId {
        FontId::new(11.0, semibold())
    }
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
        assert_eq!(contrasting_text(color::ACCENT_DEFAULT), color::ON_PRIMARY);
    }
}
