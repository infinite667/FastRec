//! How loud a sound is made: decibels for people, factors for the sound itself
//! and percent in the settings.

use std::ops::RangeInclusive;

/// What the sliders go through. 0 is as it was recorded.
pub const DB_RANGE: RangeInclusive<f32> = -30.0..=20.0;
/// The most that is made of a sound: +20 dB.
pub const MOST: f32 = 10.0;
pub const MOST_PERCENT: u32 = 1000;

pub fn from_db(db: f32) -> f32 {
    10_f32.powf(db / 20.0)
}

/// Silence is far below the sliders, not endless.
pub fn to_db(factor: f32) -> f32 {
    20.0 * factor.max(1e-5).log10()
}

pub fn percent_from_db(db: f32) -> u32 {
    (from_db(db) * 100.0).round() as u32
}

pub fn percent_to_db(percent: u32) -> f32 {
    to_db(percent as f32 / 100.0)
}

/// "+6 dB", "0 dB", "-12 dB".
pub fn words(db: f32) -> String {
    if db < -80.0 {
        return "-\u{221e} dB".to_owned();
    }
    let db = db.round() as i32;
    if db > 0 { format!("+{db} dB") } else { format!("{db} dB") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decibels_and_back() {
        assert!((from_db(20.0) - MOST).abs() < 1e-4 && from_db(0.0) == 1.0);
        assert_eq!((percent_from_db(20.0), percent_from_db(-6.0), percent_from_db(-30.0)), (MOST_PERCENT, 50, 3));
        for db in -20..=20 {
            assert_eq!(percent_to_db(percent_from_db(db as f32)).round() as i32, db);
        }
        assert_eq!([words(5.6), words(-0.2), words(-12.0)], ["+6 dB", "0 dB", "-12 dB"]);
        assert_eq!(words(to_db(0.0)), "-\u{221e} dB");
        assert!(to_db(0.0) < -90.0);
    }
}
