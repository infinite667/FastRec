//! Inert counterparts to the developer controls for ordinary release builds.

pub use fastrec::scripted::{window_pos, Script};

pub fn boot_mark(_: &str) {}
pub fn frame_mark(_: &egui::Context, _: std::time::Duration) {}
pub fn logging() -> bool { false }
pub fn steady() -> bool { false }
pub fn v_sync() -> bool { true }
pub fn maximized() -> bool { false }
pub fn window_size() -> Option<[f32; 2]> { None }
pub fn strip_hover() -> Option<f32> { None }
pub fn motion_at() -> Option<f32> { None }
pub fn tracks() -> Option<Vec<fastrec::player::AudioTrackInfo>> { None }
pub fn held_secs() -> Option<u32> { None }
pub fn hud_pinned(_: &egui::Context) -> bool { false }
pub fn pictures() -> impl Iterator<Item = std::path::PathBuf> { std::iter::empty() }

pub struct DevOverrides;

impl DevOverrides {
    pub fn from_env() -> Self { Self }
    pub fn apply(&mut self, _: &egui::Context, _: &mut crate::state::FastRecUiState, _: f64) {}
}
