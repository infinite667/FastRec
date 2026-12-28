//! The game watch: which game runs, which one is recorded, and what a game
//! starting or closing changes.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use fastrec::game_detector::{
    choose_capture_game, detect_foreground_game, enumerate_running_games, is_window_alive, window_in_use,
    resolve_pid_exe_name, shown_pid, DetectedGame, InUse,
};
use fastrec::local_game_icons::queue_exe_icon;
use fastrec::log;
use fastrec::win_ffi::is_fastrec_ui_open;

use super::core::{hold, Core, DaemonCore, DESKTOP};
use super::lifecycle::{stopped, GAME_CHANGE};
use super::recording::{end_recording_in_trouble, stop_recording_locked};
use super::requests::finish_recording;
use super::window;

/// The user pinned another game or none.
pub(super) static PREFERRED_GAME_CHANGED: AtomicBool = AtomicBool::new(false);

const LOOK_EVERY: Duration = Duration::from_millis(350);
const LIST_EVERY: Duration = Duration::from_secs(2);
/// Some games close and open their window while starting.
const REOPENS_WITHIN: Duration = Duration::from_secs(2);
/// A recording waits this long for its game to come back.
const RECORDING_WAITS: Duration = Duration::from_secs(15);
/// One miss can be a title that is changing.
const MISSES_TO_UNPIN: u32 = 2;
/// Another window has to be in use for this long before it is recorded instead
/// of the game: a look at a notification is no reason to switch.
const AWAY_AFTER: Duration = Duration::from_millis(1500);

pub(super) fn run_foreground_poll_loop(core: &Core, stop: &AtomicBool) {
    let mut watch = GameWatch::default();
    while !stopped(stop) {
        let pin_changed = PREFERRED_GAME_CHANGED.swap(false, Ordering::AcqRel);
        end_recording_in_trouble(core);
        watch.look(core, pin_changed);
        GAME_CHANGE.wait(Some(LOOK_EVERY));
    }
}

#[derive(Default)]
struct GameWatch {
    running: Vec<DetectedGame>,
    listed_at: Option<Instant>,
    /// Lists in a row without the pinned game.
    misses: u32,
    closed_at: Option<Instant>,
    /// When the game of the running recording closed.
    recording_waits_since: Option<Instant>,
    /// The ignored programs at the last look.
    ignored: Vec<String>,
    looked_before: bool,
    /// We switched from Desktop to a game, not the user.
    left_desktop: bool,
    /// We asked the window to close for the game that runs now.
    closed_window: bool,
    /// Since when a window other than the game is in use.
    away_since: Option<Instant>,
    /// Another screen than the recorded one that is in use, and since when.
    other_screen: Option<(Option<String>, Instant)>,
}

/// What the state says before a look at the windows.
struct Known {
    hwnd: Option<isize>,
    pinned: Option<String>,
    custom: Vec<String>,
    ignored: Vec<String>,
}

impl Known {
    fn read(core: &DaemonCore) -> Self {
        Self {
            hwnd: core.active_hwnd,
            pinned: core.preferred_game.clone(),
            custom: core.config.games.added.clone(),
            ignored: core.config.games.ignored.clone(),
        }
    }
}

/// Whether the program of this window is on the list of ignored ones.
fn is_ignored(hwnd: isize, ignored: &[String]) -> bool {
    let Some(exe) = shown_pid(hwnd).and_then(resolve_pid_exe_name) else { return false };
    // As a game the user added it is found whatever it looks like, so only
    // the ignored list can hide it.
    let added = [exe.clone()];
    let is_found = |ignored: &[String]| {
        enumerate_running_games(&added, ignored).iter().any(|game| game.exe_name.eq_ignore_ascii_case(&exe))
    };
    is_found(&[]) && !is_found(ignored)
}

impl GameWatch {
    /// One round. The windows are looked at without the core lock.
    fn look(&mut self, core: &Core, pin_changed: bool) {
        let mut known = Known::read(&hold(core));

        if known.hwnd.is_some_and(|hwnd| !is_window_alive(hwnd)) {
            let reopen = self.game_closed(&mut hold(core));
            known.hwnd = None;
            if reopen {
                window::open();
            }
        }
        self.drop_ignored(core, &mut known, is_ignored);

        if pin_changed {
            self.misses = 0;
        }
        if pin_changed || self.listed_at.is_none_or(|t| t.elapsed() >= LIST_EVERY) {
            let running = enumerate_running_games(&known.custom, &known.ignored);
            for game in running.iter().filter(|game| !self.running.contains(game)) {
                queue_exe_icon(game);
            }
            self.listed(&mut hold(core), running);
            self.listed_at = Some(Instant::now());
        }

        let front = detect_foreground_game(&known.custom, &known.ignored);
        super::hotkeys::game_in_front(front.is_some());
        let chosen = choose_capture_game(known.pinned.as_deref(), front, &self.running);
        // Without a game in front the tracked one stays: its window is alive.
        if let Some(game) = chosen.filter(|game| known.hwnd != Some(game.hwnd)) {
            let window_open = is_fastrec_ui_open();
            self.game_found(&mut hold(core), &game, pin_changed, window_open);
        }
        let game = hold(core).active_hwnd;
        self.follow_user(&mut hold(core), window_in_use(game), Instant::now());
        self.end_left_recording(core, Instant::now());
        self.looked_before = true;
    }

    /// Records what the user is at: the game while they play, and the screen
    /// with the window they use while they do not. A recording keeps to what it
    /// began with.
    fn follow_user(&mut self, core: &mut DaemonCore, front: InUse, now: Instant) {
        if core.recording_wanted() || core.area.is_some() {
            (self.away_since, self.other_screen) = (None, None);
            return;
        }
        let replay = &core.config.replay;
        // A pinned game was chosen by hand and stays.
        let follows = replay.desktop && replay.follow_games && core.preferred_game.is_none();
        match front {
            _ if !follows => {
                self.away_since = None;
                core.set_game_away(false);
            }
            InUse::Game => {
                self.away_since = None;
                core.set_game_away(false);
            }
            InUse::Other { .. } => {
                let since = *self.away_since.get_or_insert(now);
                if now.duration_since(since) >= AWAY_AFTER {
                    core.set_game_away(true);
                }
            }
            InUse::Unclear => self.away_since = None,
        }
        let InUse::Other { screen } = front else {
            self.other_screen = None;
            return;
        };
        if screen == core.used_screen {
            self.other_screen = None;
            return;
        }
        let since = match &self.other_screen {
            Some((other, since)) if *other == screen => *since,
            _ => now,
        };
        if now.duration_since(since) >= AWAY_AFTER {
            core.used_screen = screen;
            self.other_screen = None;
            super::lifecycle::source_changed();
        } else {
            self.other_screen = Some((screen, since));
        }
    }

    /// A program that was just ignored is let go, although its window is still
    /// there.
    fn drop_ignored(&mut self, core: &Core, known: &mut Known, is_ignored: impl Fn(isize, &[String]) -> bool) {
        if self.ignored == known.ignored {
            return;
        }
        self.ignored.clone_from(&known.ignored);
        // A pinned game is taken from that list, so it has to be a new one.
        self.listed_at = None;
        if known.hwnd.is_some_and(|hwnd| is_ignored(hwnd, &known.ignored)) {
            self.game_closed(&mut hold(core));
            known.hwnd = None;
        }
    }

    /// Ends and saves a recording whose game closed and did not come back.
    fn end_left_recording(&mut self, core: &Core, now: Instant) {
        let spooler = {
            let mut c = hold(core);
            if !c.is_recording() || c.recorded_game().is_some() || c.area.is_some() {
                self.recording_waits_since = None;
            } else if !c.has_capture_source() {
                self.recording_waits_since.get_or_insert(now);
            }
            if self.recording_waits_since.is_none_or(|t| now.duration_since(t) < RECORDING_WAITS) {
                return;
            }
            stop_recording_locked(&mut c)
        };
        self.recording_waits_since = None;
        finish_recording(core, spooler);
    }

    /// True if the FastRec window should come back.
    fn game_closed(&mut self, core: &mut DaemonCore) -> bool {
        if let Some(name) = &core.active_game {
            log::info("game", &format!("closed {name}"));
        }
        // A recording of the desktop goes on without the game.
        let was_recorded = core.recorded_game().is_some() && core.recording_target.as_deref() != Some(DESKTOP);
        core.forget_game();
        let back = std::mem::take(&mut self.left_desktop) || core.config.replay.desktop;
        if back {
            core.return_to_desktop();
        }
        self.closed_at = Some(Instant::now());
        self.recording_waits_since = self.closed_at.filter(|_| was_recorded);
        std::mem::take(&mut self.closed_window)
    }

    fn listed(&mut self, core: &mut DaemonCore, running: Vec<DetectedGame>) {
        core.running_games = running.iter().map(|game| game.display_name.clone()).collect();
        self.running = running;
        let Some(pinned) = &core.preferred_game else {
            self.misses = 0;
            return;
        };
        if core.running_games.iter().any(|name| name.eq_ignore_ascii_case(pinned)) {
            self.misses = 0;
            return;
        }
        self.misses += 1;
        if self.misses >= MISSES_TO_UNPIN {
            log::info("game", &format!("{pinned} is gone, so it is not pinned any more"));
            core.preferred_game = None;
            self.misses = 0;
        }
    }

    fn game_found(
        &mut self,
        core: &mut DaemonCore,
        game: &DetectedGame,
        just_pinned: bool,
        window_open: bool,
    ) {
        let same_game = core.active_game.as_deref() == Some(&game.display_name);
        log::info("game", &format!("found {} ({})", game.display_name, game.exe_name));
        // The desktop comes first when there is a switch, so that the game is
        // remembered as what is recorded.
        if !same_game && core.config.replay.follow_games && core.leave_desktop() {
            self.left_desktop = true;
        }
        core.track_game(game);

        // At the first look the game was there before us: not a launch.
        let launched = !same_game
            && self.looked_before
            && !just_pinned
            && self.closed_at.is_none_or(|t| t.elapsed() >= REOPENS_WITHIN);
        if launched && window_open && core.config.app.close_for_games {
            core.auto_close_ui_counter += 1;
            self.closed_window = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::core::{ScreenArea, DESKTOP};
    use super::super::recording::toggle_recording;
    use super::super::testing::{game, one_at_a_time, TestCore};
    use super::*;

    fn watching() -> GameWatch {
        GameWatch { looked_before: true, ..GameWatch::default() }
    }

    fn area() -> ScreenArea {
        ScreenArea { screen: "A".into(), rect: [0, 0, 64, 64] }
    }

    #[test]
    fn a_game_that_closes_during_an_area_leaves_the_desktop() {
        let core = TestCore::new();
        let mut c = core.hold();
        let mut watch = watching();
        c.manual_source = Some(DESKTOP.into());
        watch.game_found(&mut c, &game(1, "Quake"), false, false);
        c.begin_area(area()).unwrap();
        watch.game_closed(&mut c);
        c.end_area();
        assert_eq!(c.source_name(), Some(DESKTOP));
    }

    #[test]
    fn a_game_that_starts_during_an_area_is_recorded_after_it() {
        let core = TestCore::new();
        let mut c = core.hold();
        let mut watch = watching();
        c.manual_source = Some(DESKTOP.into());
        c.begin_area(area()).unwrap();
        watch.game_found(&mut c, &game(1, "Quake"), false, false);
        assert!(c.records_desktop(), "the area goes on");
        c.end_area();
        assert_eq!(c.source_name(), Some("Quake"));
        watch.game_closed(&mut c);
        assert_eq!(c.source_name(), Some(DESKTOP));
    }

    #[test]
    fn an_ignored_program_is_let_go_at_once() {
        let core = TestCore::new();
        let mut watch = watching();
        core.hold().track_game(&game(1, "Player"));
        core.hold().config.games.ignored = vec!["other.exe".into()];
        let mut known = Known::read(&core.hold());
        watch.drop_ignored(&core.arc(), &mut known, |_, _| false);
        assert_eq!(known.hwnd, Some(1));
        watch.drop_ignored(&core.arc(), &mut known, |_, _| panic!("nothing changed"));

        core.hold().config.games.ignored.push("player.exe".into());
        let mut known = Known::read(&core.hold());
        watch.listed_at = Some(Instant::now());
        watch.drop_ignored(&core.arc(), &mut known, |hwnd, list| hwnd == 1 && list.len() == 2);
        assert!(known.hwnd.is_none() && watch.listed_at.is_none());
        assert_eq!(core.hold().active_game, None);
    }

    #[test]
    fn a_recording_ends_some_time_after_its_game() {
        let _turn = one_at_a_time();
        let core = TestCore::new();
        let mut watch = watching();
        core.hold().track_game(&game(1, "Quake"));
        toggle_recording(&core.arc()).unwrap();
        watch.game_closed(&mut core.hold());
        watch.end_left_recording(&core.arc(), Instant::now());
        assert!(core.hold().is_recording(), "it may come back");

        watch.game_found(&mut core.hold(), &game(2, "Quake"), false, false);
        watch.end_left_recording(&core.arc(), Instant::now() + RECORDING_WAITS);
        assert!(core.hold().is_recording(), "it did");

        watch.game_closed(&mut core.hold());
        watch.end_left_recording(&core.arc(), Instant::now() + RECORDING_WAITS);
        assert!(!core.hold().is_recording());
        core.wait_for_saves();
    }

    #[test]
    fn a_recording_of_a_game_does_not_go_on_with_the_desktop() {
        let _turn = one_at_a_time();
        let core = TestCore::new();
        let mut watch = watching();
        core.hold().config.replay.desktop = true;
        core.hold().track_game(&game(1, "Quake"));
        toggle_recording(&core.arc()).unwrap();
        watch.game_closed(&mut core.hold());
        assert!(core.hold().records_desktop());
        watch.end_left_recording(&core.arc(), Instant::now() + RECORDING_WAITS);
        assert!(!core.hold().is_recording());
        core.wait_for_saves();
    }

    #[test]
    fn a_recording_of_the_desktop_goes_on_after_a_game_came_between() {
        let _turn = one_at_a_time();
        let core = TestCore::new();
        let mut watch = watching();
        core.hold().manual_source = Some(DESKTOP.into());
        toggle_recording(&core.arc()).unwrap();
        watch.game_found(&mut core.hold(), &game(1, "Quake"), false, false);
        watch.game_closed(&mut core.hold());
        watch.end_left_recording(&core.arc(), Instant::now() + RECORDING_WAITS);
        assert!(core.hold().is_recording());
        toggle_recording(&core.arc()).unwrap();
        core.wait_for_saves();
    }

    #[test]
    fn a_recording_of_the_desktop_does_not_end_with_a_game() {
        let _turn = one_at_a_time();
        let core = TestCore::new();
        let mut watch = watching();
        core.hold().track_game(&game(1, "Quake"));
        core.hold().manual_source = Some(DESKTOP.into());
        toggle_recording(&core.arc()).unwrap();
        watch.game_closed(&mut core.hold());
        watch.end_left_recording(&core.arc(), Instant::now() + RECORDING_WAITS);
        assert!(core.hold().is_recording());
        toggle_recording(&core.arc()).unwrap();
        core.wait_for_saves();
    }

    #[test]
    fn a_game_interrupts_the_desktop() {
        let core = TestCore::new();
        let mut c = core.hold();
        let mut watch = watching();
        c.manual_source = Some(DESKTOP.into());
        watch.game_found(&mut c, &game(1, "Quake"), false, false);
        assert_eq!(c.source_name(), Some("Quake"));
        watch.game_closed(&mut c);
        assert_eq!(c.source_name(), Some(DESKTOP));
        assert_eq!((c.active_hwnd, c.last_recorded.as_deref()), (None, Some("Quake")));
    }

    fn at_discord(screen: &str) -> InUse {
        InUse::Other { screen: Some(screen.into()) }
    }

    #[test]
    fn a_call_beside_the_game_is_recorded_until_the_user_is_back() {
        let core = TestCore::new();
        let mut c = core.hold();
        let mut watch = watching();
        c.config.replay.desktop = true;
        let start = Instant::now();
        watch.game_found(&mut c, &game(1, "Quake"), false, false);
        watch.follow_user(&mut c, InUse::Game, start);
        assert_eq!(c.source_name(), Some("Quake"));

        watch.follow_user(&mut c, at_discord("A"), start);
        assert_eq!(c.source_name(), Some("Quake"), "a short look is no reason");
        watch.follow_user(&mut c, at_discord("A"), start + AWAY_AFTER);
        assert!(c.records_desktop() && c.recorded_game().is_none());
        assert_eq!((c.source_name(), c.active_game.as_deref()), (Some(DESKTOP), Some("Quake")));
        assert_eq!(c.snapshot().capture.source.as_deref(), Some(DESKTOP));

        // The app itself in front changes nothing.
        watch.follow_user(&mut c, InUse::Unclear, start + AWAY_AFTER * 2);
        assert!(c.records_desktop());
        watch.follow_user(&mut c, InUse::Game, start + AWAY_AFTER * 3);
        assert_eq!(c.source_name(), Some("Quake"));
        assert_eq!(c.manual_source, None);
    }

    #[test]
    fn a_game_that_closes_while_the_user_is_away_leaves_the_desktop() {
        let core = TestCore::new();
        let mut c = core.hold();
        let mut watch = watching();
        c.config.replay.desktop = true;
        watch.game_found(&mut c, &game(1, "Quake"), false, false);
        let start = Instant::now();
        watch.follow_user(&mut c, at_discord("A"), start);
        watch.follow_user(&mut c, at_discord("A"), start + AWAY_AFTER);
        watch.game_closed(&mut c);
        assert!(c.records_desktop() && !c.game_is_away());
        watch.game_found(&mut c, &game(2, "Doom"), false, false);
        assert_eq!(c.source_name(), Some("Doom"));
    }

    #[test]
    fn only_games_means_only_games() {
        let core = TestCore::new();
        let mut c = core.hold();
        let mut watch = watching();
        watch.game_found(&mut c, &game(1, "Quake"), false, false);
        let start = Instant::now();
        let away_for_long = |watch: &mut GameWatch, c: &mut DaemonCore| {
            watch.follow_user(c, at_discord("A"), start);
            watch.follow_user(c, at_discord("A"), start + AWAY_AFTER * 9);
            c.source_name().map(str::to_owned)
        };
        c.config.replay.desktop = false;
        assert_eq!(away_for_long(&mut watch, &mut c).as_deref(), Some("Quake"));
        // Neither is a pinned one left.
        c.config.replay.desktop = true;
        c.preferred_game = Some("Quake".into());
        assert_eq!(away_for_long(&mut watch, &mut c).as_deref(), Some("Quake"));
        // And a recording stays with its game.
        c.preferred_game = None;
        c.recording_active.store(true, Ordering::Release);
        assert_eq!(away_for_long(&mut watch, &mut c).as_deref(), Some("Quake"));
        c.recording_active.store(false, Ordering::Release);
        assert_eq!(away_for_long(&mut watch, &mut c).as_deref(), Some(DESKTOP));
    }

    #[test]
    fn the_screen_in_use_is_the_one_recorded() {
        let core = TestCore::new();
        let mut c = core.hold();
        let mut watch = watching();
        let start = Instant::now();
        watch.follow_user(&mut c, at_discord("B"), start);
        assert_eq!(c.used_screen, None);
        watch.follow_user(&mut c, at_discord("C"), start + AWAY_AFTER);
        assert_eq!(c.used_screen, None, "each screen has to be used for a while");
        watch.follow_user(&mut c, at_discord("C"), start + AWAY_AFTER * 2);
        assert_eq!(c.used_screen.as_deref(), Some("C"));
        watch.follow_user(&mut c, InUse::Unclear, start + AWAY_AFTER * 3);
        assert_eq!(c.used_screen.as_deref(), Some("C"));
    }

    #[test]
    fn the_desktop_stays_when_it_should() {
        let core = TestCore::new();
        let mut c = core.hold();
        let mut watch = watching();
        c.manual_source = Some(DESKTOP.into());
        c.desktop_for_recording = true;
        watch.game_found(&mut c, &game(1, "Quake"), false, false);
        assert!(c.records_desktop());

        // The user went back to Desktop; a new window of the same game is no
        // reason to leave it again.
        c.desktop_for_recording = false;
        watch.game_found(&mut c, &game(2, "Quake"), false, false);
        assert!(c.records_desktop());
        assert_eq!(c.active_hwnd, Some(2));

        c.config.replay.follow_games = false;
        watch.game_found(&mut c, &game(3, "Doom"), false, false);
        assert!(c.records_desktop());
    }

    #[test]
    fn a_launch_closes_the_window_once() {
        let core = TestCore::new();
        let mut c = core.hold();
        c.config.app.close_for_games = true;
        let mut watch = watching();
        watch.game_found(&mut c, &game(1, "Quake"), false, true);
        watch.game_found(&mut c, &game(2, "Quake"), false, true);
        assert_eq!(c.auto_close_ui_counter, 1);
        assert!(watch.game_closed(&mut c), "the window comes back");

        // Reopened at once: still the same launch.
        watch.game_found(&mut c, &game(3, "Quake"), false, true);
        assert_eq!(c.auto_close_ui_counter, 1);
        assert!(!watch.game_closed(&mut c));
    }

    #[test]
    fn the_window_stays_open_without_a_launch() {
        let core = TestCore::new();
        let mut c = core.hold();
        c.config.app.close_for_games = true;
        watching().game_found(&mut c, &game(1, "Quake"), true, true);
        watching().game_found(&mut c, &game(2, "Doom"), false, false);
        GameWatch::default().game_found(&mut c, &game(3, "Hexen"), false, true);
        assert_eq!(c.auto_close_ui_counter, 0);
    }

    #[test]
    fn a_pin_survives_one_miss() {
        let core = TestCore::new();
        let mut c = core.hold();
        let mut watch = watching();
        c.preferred_game = Some("quake".into());
        watch.listed(&mut c, vec![]);
        watch.listed(&mut c, vec![game(1, "Quake")]);
        watch.listed(&mut c, vec![]);
        assert!(c.preferred_game.is_some());
        watch.listed(&mut c, vec![game(2, "Doom")]);
        assert!(c.preferred_game.is_none());
        assert_eq!(c.running_games, ["Doom"]);
    }
}
