//! Makes new clips small enough for a chat, one after the other. The app does
//! the work in a process of its own; here is only what waits and what to do with
//! the result. A clip stays as it was recorded until the small one is complete.

use fastrec::config::SharingSettings;
use fastrec::ipc::Shrinking;
use fastrec::library::ClipRecord;
use fastrec::remuxer::{content_mark, probe_mp4_metadata, replace_clip};
use fastrec::transcoder::{by_app, is_lean, CompressSource};

use super::*;

const LIST_FILE: &str = "to_shrink.json";
const LOOK_EVERY: Duration = Duration::from_secs(5);
/// Megabytes per second of a long clip that it may have in any case: about
/// three minutes fit into 20 MB, and an hour in there would be a blur.
const LEAST_MB_PER_SEC: f32 = 0.1;
/// Not worth it for less than this.
const CLOSE_ENOUGH: f64 = 0.985;

pub(super) static NEW_WORK: Signal = Signal::new();

/// The clips that are still as big as they were recorded.
#[derive(Default)]
pub(super) struct ToShrink {
    file: Option<PathBuf>,
    waiting: Vec<i64>,
    now: Option<Shrinking>,
}

impl ToShrink {
    /// Those left over when FastRec was closed are done after the next start.
    pub(super) fn load(data_dir: &Path) -> Self {
        let file = data_dir.join(LIST_FILE);
        let waiting = std::fs::read(&file).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
        Self { file: Some(file), waiting, now: None }
    }

    pub(super) fn add(&mut self, id: i64) {
        if !self.waiting.contains(&id) {
            self.waiting.push(id);
            self.save();
        }
        NEW_WORK.wake();
    }

    fn done(&mut self, id: i64) {
        self.now = None;
        self.waiting.retain(|waiting| *waiting != id);
        self.save();
    }

    fn save(&self) {
        let Some(file) = &self.file else { return };
        let saved = if self.waiting.is_empty() {
            std::fs::remove_file(file)
        } else {
            std::fs::write(file, serde_json::to_vec(&self.waiting).unwrap_or_default())
        };
        if let Err(e) = saved.or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }) {
            fastrec::log::warn_once("shrink", &format!("the list cannot be saved: {e}"));
        }
    }

    pub(super) fn state(&self) -> Vec<Shrinking> {
        let percent = |id| self.now.filter(|now| now.id == id).map_or(0, |now| now.percent);
        self.waiting.iter().map(|&id| Shrinking { id, percent: percent(id) }).collect()
    }
}

/// How big a clip of this length may be. It gets bigger where the picture would
/// have to be made smaller.
fn limit_mb(sharing: &SharingSettings, secs: f32) -> u32 {
    sharing.mb.max((secs * LEAST_MB_PER_SEC).ceil() as u32)
}

fn is_small(clip: &ClipRecord, mb: u32) -> bool {
    let (secs, bytes) = (clip.secs, clip.bytes);
    // A long one that was compressed can be over the limit, see `shrink` there.
    bytes as f64 <= f64::from(mb) * 1_048_576.0 * CLOSE_ENOUGH
        || is_lean(CompressSource { width: clip.width, height: clip.height, fps: clip.fps, secs, bytes, full_secs: secs })
}

/// A small one that is complete, for a clip that somebody has open.
struct Ready {
    id: i64,
    small: PathBuf,
    /// What the clip looked like when it was read.
    mark: Option<u64>,
}

pub(super) fn run_shrink_loop(core: &Core, stop: &AtomicBool) {
    let Some(app) = std::env::current_exe().ok().map(|me| me.with_file_name("fastrec.exe")) else { return };
    let dir = AppConfig::app_data_dir().join("shrinking");
    // What an earlier run left behind.
    let _ = std::fs::remove_dir_all(&dir);
    let mut ready: Vec<Ready> = Vec::new();
    while !stopped(stop) {
        ready.retain(|done| !put_in_place(core, done));
        let next = next(core, |id| ready.iter().any(|done| done.id == id));
        let Some((clip, mb)) = next else {
            NEW_WORK.wait(Some(LOOK_EVERY));
            continue;
        };
        match shrink(core, stop, &app, &dir, &clip, mb) {
            Ok(Some(done)) => ready.push(done),
            // A game began. The clip keeps its place and is next after it.
            Ok(None) => {}
            Err(_) if stopped(stop) => return,
            Err(e) => {
                fastrec::log::warn("shrink", &format!("clip {} stays as it is: {e}", clip.id));
                let mut c = hold(core);
                c.to_shrink.done(clip.id);
                c.push_event(format!("{} could not be made smaller and stays as it is", clip.title));
            }
        }
    }
}

/// The next clip there is something to do for, and its limit.
fn next(core: &Core, is_ready: impl Fn(i64) -> bool) -> Option<(ClipRecord, u32)> {
    let mut c = hold(core);
    if waits_for_game(&c) {
        return None;
    }
    for id in c.to_shrink.waiting.clone().into_iter().filter(|id| !is_ready(*id)) {
        let sharing = c.config.sharing.clone();
        let clip = c.library.get_by_id(id).ok().flatten().filter(|clip| Path::new(&clip.file).is_file());
        match clip.map(|clip| (limit_mb(&sharing, clip.secs), clip)) {
            Some((mb, clip)) if !is_small(&clip, mb) => return Some((clip, mb)),
            _ => c.to_shrink.done(id),
        }
    }
    None
}

/// A game that is only minimized counts too: the match may go on.
fn waits_for_game(c: &DaemonCore) -> bool {
    // Without an encoder on the card the processor does it, which a game needs.
    c.game_is_open() && !c.config.sharing.fit_in_games || c.game_in_front() && !c.hardware.has_encoder()
}

/// `None` if a game came in between.
fn shrink(core: &Core, stop: &AtomicBool, app: &Path, dir: &Path, clip: &ClipRecord, mb: u32) -> Result<Option<Ready>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("create folder: {e}"))?;
    let (small, file) = (dir.join(format!("{}.mp4", clip.id)), Path::new(&clip.file));
    let (began, mark) = (Instant::now(), content_mark(file));
    let mut waits = false;
    let made = by_app::ask(app, file, &small, mb, |percent| {
        let mut c = hold(core);
        waits = waits_for_game(&c);
        c.to_shrink.now = (!waits).then_some(Shrinking { id: clip.id, percent });
        (!stopped(stop) && !waits).then(|| c.game_is_open())
    });
    if waits {
        let _ = std::fs::remove_file(&small);
        return Ok(None);
    }
    made?;
    let now = std::fs::metadata(&small).map_err(|e| format!("read result: {e}"))?.len();
    fastrec::log::info(
        "shrink",
        &format!("clip {} of {:.0} s in {:.1} s: {:.1} to {:.1} MB", clip.id, clip.secs, began.elapsed().as_secs_f32(), clip.bytes as f64 / 1_048_576.0, now as f64 / 1_048_576.0),
    );
    if now >= clip.bytes {
        return Err("it did not get smaller".to_owned());
    }
    Ok(Some(Ready { id: clip.id, small, mark }))
}

/// Puts the small clip where the big one was. False if that has to wait, as
/// somebody is watching the clip.
fn put_in_place(core: &Core, done: &Ready) -> bool {
    let clip = hold(core).library.get_by_id(done.id).ok().flatten();
    let result = match &clip {
        Some(clip) if fastrec::library::rights::is_in_use(Path::new(&clip.file)) => return false,
        Some(clip) if content_mark(Path::new(&clip.file)) == done.mark => replace(core, done, clip),
        // It was cut meanwhile, so its new version is next. Or it is gone.
        Some(_) => {
            let _ = std::fs::remove_file(&done.small);
            return true;
        }
        None => Ok(()),
    };
    let _ = std::fs::remove_file(&done.small);
    let mut c = hold(core);
    c.to_shrink.done(done.id);
    c.clips_dirty = true;
    if let Err(e) = result {
        fastrec::log::warn("shrink", &format!("clip {} stays as it is: {e}", done.id));
    }
    true
}

fn replace(core: &Core, done: &Ready, clip: &ClipRecord) -> Result<(), String> {
    let meta = probe_mp4_metadata(&done.small)?;
    if (meta.duration_secs - clip.secs).abs() > 0.5 {
        return Err(format!("the small one has {:.1} instead of {:.1} s", meta.duration_secs, clip.secs));
    }
    let file = Path::new(&clip.file);
    replace_clip(&done.small, file)?;
    let size = std::fs::metadata(file).map_or(0, |m| m.len());
    hold(core).library.update_clip_after_edit(done.id, &meta, size)?;
    if with_library(core, |library| library.write_tag(done.id)).is_err() {
        hold(core).tag_later(done.id);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::testing::{game, TestCore};
    use super::*;

    #[test]
    fn long_clips_may_be_bigger() {
        let sharing = SharingSettings::default();
        assert_eq!([15.0, 30.0, 120.0, 200.0].map(|secs| limit_mb(&sharing, secs)), [20; 4]);
        assert_eq!(limit_mb(&sharing, 600.0), 60);
        assert_eq!(limit_mb(&SharingSettings { mb: 100, ..sharing }, 600.0), 100);
    }

    #[test]
    fn only_big_clips_are_next_and_games_can_come_first() {
        let core = TestCore::new();
        let (small, big, gone) = (core.add_clip("small", 1000), core.add_clip("big", 21 << 20), core.add_clip("gone", 21 << 20));
        std::fs::remove_file(core.clips_folder().join("gone.mp4")).unwrap();
        for id in [small, gone, big] {
            core.hold().to_shrink.add(id);
        }
        let is_next = |ready: i64| next(&core.arc(), |id| id == ready).map(|(clip, mb)| (clip.id, mb));
        assert_eq!(is_next(0), Some((big, 20)));
        assert_eq!(core.hold().snapshot().library.shrinking, [Shrinking { id: big, percent: 0 }], "nothing to do for the others");
        assert_eq!(is_next(big), None, "it waits for its place");
        core.hold().track_game(&game(1, "Quake"));
        assert_eq!(is_next(0), Some((big, 20)), "slowly");
        core.hold().config.sharing.fit_in_games = false;
        assert_eq!(is_next(0), None);
        core.hold().set_game_away(true);
        assert_eq!(is_next(0), None, "minimized in the middle of a match");
        core.hold().active_game = None;
        assert_eq!(is_next(0), Some((big, 20)), "closed");
        core.hold().running_games = vec!["Doom".into()];
        assert_eq!(is_next(0), None, "another one is still open");
    }

    #[test]
    fn a_clip_a_game_interrupts_is_next_after_it() {
        let core = TestCore::new();
        let id = core.add_clip("big", 21 << 20);
        core.hold().to_shrink.add(id);
        core.hold().config.sharing.fit_in_games = false;
        let (clip, mb) = next(&core.arc(), |_| false).unwrap();
        core.hold().track_game(&game(1, "Quake"));
        // Stopped before the program has done anything.
        let app = Path::new(r"C:\Windows\System32\cmd.exe");
        let made = shrink(&core.arc(), &AtomicBool::new(false), app, &core.clips_folder().join("shrinking"), &clip, mb);
        assert!(matches!(made, Ok(None)));
        core.hold().active_game = None;
        assert_eq!(next(&core.arc(), |_| false).map(|(clip, _)| clip.id), Some(id));
    }

    #[test]
    fn what_is_left_is_done_after_the_next_start() {
        let core = TestCore::new();
        let dir = core.clips_folder();
        std::fs::create_dir_all(&dir).unwrap();
        let mut list = ToShrink::load(&dir);
        list.add(4);
        list.add(9);
        list.add(4);
        list.done(9);
        let mut again = ToShrink::load(&dir);
        assert_eq!(again.state(), [Shrinking { id: 4, percent: 0 }]);
        again.done(4);
        assert!(!dir.join(LIST_FILE).exists() && ToShrink::load(&dir).state().is_empty());
    }

    #[test]
    fn a_clip_that_was_changed_or_deleted_meanwhile_is_left_alone() {
        let core = TestCore::new();
        let id = core.add_clip("a", 5000);
        let small = core.clips_folder().join("small.bin");
        let ready = |id| {
            std::fs::write(&small, "small").unwrap();
            Ready { id, small: small.clone(), mark: Some(1) }
        };
        core.hold().to_shrink.add(id);
        assert!(put_in_place(&core.arc(), &ready(id)));
        assert!(!small.exists() && core.hold().to_shrink.state().len() == 1, "its new version is next");
        assert_eq!(std::fs::metadata(core.clips_folder().join("a.mp4")).unwrap().len(), 5000);
        core.hold().to_shrink.add(77);
        assert!(put_in_place(&core.arc(), &ready(77)));
        assert_eq!(core.hold().to_shrink.state().len(), 1);
        let open = std::fs::File::open(core.clips_folder().join("a.mp4")).unwrap();
        assert!(!put_in_place(&core.arc(), &ready(id)), "somebody is watching it");
        drop(open);
    }
}
