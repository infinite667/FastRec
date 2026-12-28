//! "Test your sound": some seconds of the microphone and the PC are recorded
//! and played as a clip would sound, while the volumes can be moved.

use egui::{Align2, Pos2, Rect, Rounding, Sense, Ui, Vec2};
use fastrec::audio::loudness;
use fastrec::audio::sound_check::{Hear, Levels, Loudness, Phase, SoundCheck, Wishes};
use fastrec::ui_kit::theme::{color, text};
use fastrec::ui_kit::Button;

use super::kit::{self, divider, row};
use super::{commit, commit_soon};
use crate::state::FastRecUiState;
use crate::ui::tr_ui;

/// A voice is easy to follow this much above the game.
const VOICE_OVER_GAME: f32 = 3.0;
/// Closer than this counts as even.
const EVEN: f32 = 2.5;

/// The test, while it runs.
#[derive(Default)]
pub struct Check {
    running: Option<SoundCheck>,
    phase: Phase,
    levels: Levels,
    hear: Hear,
    /// Of the last test that got to its end.
    heard: Option<Loudness>,
}

impl Check {
    pub fn stop(&mut self) {
        *self = Self { hear: self.hear, ..Self::default() };
    }

    /// Of the microphone and the PC, while there are any.
    pub(super) fn levels(&self) -> (Option<f32>, Option<f32>) {
        let on = self.running.is_some().then_some(self.levels);
        (on.map(|l| l.mic), on.map(|l| l.pc))
    }

    fn look(&mut self, wishes: Wishes) {
        let Some(check) = &self.running else { return };
        (self.phase, self.levels) = check.look(wishes);
        self.heard = check.loudness().or(self.heard);
        if matches!(self.phase, Phase::Ended | Phase::Failed) {
            self.running = None;
        }
    }
}

fn wishes(state: &FastRecUiState) -> Wishes {
    let sound = &state.snapshot.config.sound;
    let factor = |percent: u32| percent as f32 / 100.0;
    Wishes {
        mic: factor(sound.mic.volume),
        pc: factor(sound.output_volume),
        reduce_noise: sound.mic.noise_reduction,
        hear: state.pages.sound_check.hear,
    }
}

pub(super) fn mic_volume_row(ui: &mut Ui, state: &mut FastRecUiState, now: f64) {
    let (level, _) = state.pages.sound_check.levels();
    row(ui, "Microphone volume", tr_ui("Plus makes you louder, minus quieter."), |ui| {
        ui.spacing_mut().item_spacing.x = fastrec::ui_kit::theme::space::SM;
        if super::sources::volume_fader(ui, "mic", &mut state.snapshot.config.sound.mic.volume, level) {
            commit_soon(ui, state, now);
        }
    });
}

pub(super) fn test_row(ui: &mut Ui, state: &mut FastRecUiState, now: f64) {
    let wishes = wishes(state);
    state.pages.sound_check.look(wishes);
    let phase = state.pages.sound_check.phase;
    let running = state.pages.sound_check.running.is_some();
    if running {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
    }
    let about = match phase {
        Phase::Failed => tr_ui("This microphone could not be opened.").to_owned(),
        Phase::Recording(left) => format!("{} {}", tr_ui("Talk while something plays. Seconds left:"), left.ceil()),
        Phase::Playing(_) => tr_ui("This is how a clip sounds. Move the volumes while you listen.").to_owned(),
        _ => tr_ui("Records you and your PC for 6 seconds, then plays it back.").to_owned(),
    };
    row(ui, "Test your sound", &about, |ui| {
        let label = if running { "Stop" } else { "Start test" };
        let button = if running { Button::secondary(tr_ui(label)) } else { Button::accent(tr_ui(label)) };
        if ui.add(button).clicked() {
            let check = &mut state.pages.sound_check;
            if running {
                let heard = check.heard;
                check.stop();
                check.heard = heard;
            } else {
                let sound = &state.snapshot.config.sound;
                check.heard = None;
                check.running = Some(SoundCheck::start(&sound.mic.device, &sound.output, wishes));
            }
        }
        match phase {
            Phase::Playing(_) if running => {
                let choices = [(Hear::Both, "Both"), (Hear::Mic, "Microphone"), (Hear::Pc, "PC")];
                if let Some(hear) = kit::segmented(ui, "sound_check_hear", &choices, wishes.hear) {
                    state.pages.sound_check.hear = hear;
                }
            }
            Phase::Recording(left) if running => progress(ui, 1.0 - left / fastrec::audio::sound_check::SECS),
            _ => {}
        }
    });
    result_row(ui, state, now);
}

fn progress(ui: &mut Ui, done: f32) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(120.0, 6.0), Sense::hover());
    ui.painter().rect_filled(r, Rounding::same(3.0), color::INSET);
    let done = Rect::from_min_size(r.min, Vec2::new(r.width() * done.clamp(0.0, 1.0), r.height()));
    ui.painter().rect_filled(done, Rounding::same(3.0), color::RECORD);
}

/// How the two compare, and a way to even them out.
fn result_row(ui: &mut Ui, state: &mut FastRecUiState, now: f64) {
    let Some(heard) = state.pages.sound_check.heard else { return };
    divider(ui);
    let sound = &state.snapshot.config.sound;
    let (mic_db, pc_db) = (loudness::percent_to_db(sound.mic.volume), loudness::percent_to_db(sound.output_volume));
    let (Some(mic), Some(pc)) = (heard.mic, heard.pc) else {
        let what = if heard.mic.is_none() { "Your microphone was silent. Is it the right one?" } else { "Nothing was playing on your PC, so there is nothing to compare." };
        row(ui, "Compared", tr_ui(what), |_| ());
        return;
    };
    let apart = (mic + mic_db) - (pc + pc_db);
    let words = if (apart - VOICE_OVER_GAME).abs() <= EVEN {
        tr_ui("Your voice is easy to hear over your PC.").to_owned()
    } else {
        let words = if apart < 0.0 { "Your microphone is quieter than your PC by" } else { "Your microphone is louder than your PC by" };
        format!("{} {:.0} dB.", tr_ui(words), apart.abs())
    };
    let better = even_out(mic, pc + pc_db);
    row(ui, "Compared", &words, |ui| {
        if (better - mic_db).abs() > 1.0 && (apart - VOICE_OVER_GAME).abs() > EVEN {
            let label = format!("{} {}", tr_ui("Set microphone to"), loudness::words(better));
            if ui.add(Button::secondary(&label)).clicked() {
                state.snapshot.config.sound.mic.volume = loudness::percent_from_db(better);
                commit(state, now);
            }
        } else {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
            if (apart - VOICE_OVER_GAME).abs() <= EVEN {
                fastrec::ui_kit::paint_tick(ui.painter(), r.center(), true);
            } else {
                // As far as it goes.
                let at = Pos2::new(r.right(), r.center().y);
                ui.painter().text(at, Align2::RIGHT_CENTER, loudness::words(mic_db), text::label(), color::TEXT_DIM);
            }
        }
    });
}

/// The volume that puts a voice of `mic` dB a little over `pc`.
fn even_out(mic: f32, pc: f32) -> f32 {
    (pc + VOICE_OVER_GAME - mic).round().clamp(*loudness::DB_RANGE.start(), *loudness::DB_RANGE.end())
}

#[cfg(test)]
mod tests {
    use super::even_out;

    #[test]
    fn a_quiet_microphone_is_turned_up_as_far_as_it_goes() {
        assert_eq!(even_out(-30.0, -20.0), 13.0);
        assert_eq!(even_out(-10.0, -20.0), -7.0);
        assert_eq!(even_out(-50.0, -10.0), 20.0);
    }
}
