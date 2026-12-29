//! Threads that keep running and work that must finish before shutdown.

use std::any::Any;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fastrec::log;
use windows::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
};

use super::core::{hold, Core};

const FIRST_WAIT: Duration = Duration::from_millis(250);
const LONGEST_WAIT: Duration = Duration::from_secs(5);
/// Something that ran this long is not in a crash loop.
const RAN_WELL: Duration = Duration::from_secs(60);

/// One waiting worker per signal. A change during work is remembered, and
/// several changes need only one fresh look.
pub(super) struct Signal(Mutex<bool>, Condvar);

impl Signal {
    pub(super) const fn new() -> Self {
        Self(Mutex::new(false), Condvar::new())
    }

    pub(super) fn wake(&self) {
        *hold(&self.0) = true;
        self.1.notify_one();
    }

    pub(super) fn wait(&self, timeout: Option<Duration>) {
        let pending = hold(&self.0);
        let mut pending = match timeout {
            Some(limit) => self.1.wait_timeout_while(pending, limit, |p| !*p)
                .unwrap_or_else(|e| e.into_inner()).0,
            None => self.1.wait_while(pending, |p| !*p).unwrap_or_else(|e| e.into_inner()),
        };
        *pending = false;
    }
}

pub(super) static GAME_CHANGE: Signal = Signal::new();
pub(super) static STATUS_CHANGE: Signal = Signal::new();
pub(super) static VIDEO_CHANGE: Signal = Signal::new();
pub(super) static AUDIO_CHANGE: Signal = Signal::new();
pub(super) static FIRST_PACKET: Signal = Signal::new();

pub(super) fn source_changed() {
    STATUS_CHANGE.wake();
    VIDEO_CHANGE.wake();
    AUDIO_CHANGE.wake();
}

static END: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());

pub(super) fn stop_workers(stop: &AtomicBool) {
    {
        let _guard = hold(&END.0);
        stop.store(true, Ordering::Release);
        END.1.notify_all();
    }
    GAME_CHANGE.wake();
    source_changed();
    FIRST_PACKET.wake();
    super::shrink::NEW_WORK.wake();
}

/// A flag that is set for as long as this lives, also when a panic ends it.
pub(super) struct Claim {
    flag: &'static AtomicBool,
    notify: Option<&'static Signal>,
}

impl Claim {
    /// `None` if somebody else has it.
    pub(super) fn take(flag: &'static AtomicBool) -> Option<Self> {
        // Construct only on success. Dropping a rejected claim would release
        // the original one, including a probe that still owns the encoder.
        (!flag.swap(true, Ordering::AcqRel)).then(|| Self { flag, notify: None })
    }

    pub(super) fn wake_on_release(mut self, signal: &'static Signal) -> Self {
        self.notify = Some(signal);
        self
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::Release);
        if let Some(signal) = self.notify {
            signal.wake();
        }
    }
}

/// Counts the work that must not be cut off when the recorder ends.
#[derive(Default)]
pub(super) struct Background {
    running: Mutex<usize>,
    changed: Condvar,
}

pub(super) struct Work(Arc<Background>);

impl Background {
    pub(super) fn begin(self: &Arc<Self>) -> Work {
        *hold(&self.running) += 1;
        Work(self.clone())
    }

    /// Waits until nothing runs. False when that took too long.
    pub(super) fn wait_idle(&self, at_most: Duration) -> bool {
        let waited = self.changed.wait_timeout_while(hold(&self.running), at_most, |n| *n > 0);
        *waited.unwrap_or_else(|poisoned| poisoned.into_inner()).0 == 0
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        *hold(&self.0.running) -= 1;
        self.0.changed.notify_all();
    }
}

/// Runs `job`, turning a panic into an error.
pub(super) fn catching<T>(job: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(job))
        .unwrap_or_else(|_: Box<dyn Any + Send>| Err("The recorder had a problem".to_owned()))
}

/// Runs a save on a thread the shutdown waits for. Whatever goes wrong, also
/// a panic, becomes an event worded by `failed`.
pub(super) fn in_background(
    core: &Core,
    name: &str,
    failed: fn(&str) -> String,
    job: impl FnOnce(&Core) -> Result<(), String> + Send + 'static,
) {
    let work = hold(core).background.begin();
    let shared = core.clone();
    let spawned = thread::Builder::new().name(name.to_owned()).spawn(move || {
        let _work = work;
        // SAFETY: changes only this thread's own priority. The game goes first.
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
        if let Err(e) = catching(|| job(&shared)) {
            hold(&shared).push_event(failed(&e));
        }
    });
    if let Err(e) = spawned {
        hold(core).push_event(failed(&e.to_string()));
    }
}

/// Runs `work` again whenever it ends or panics before the stop. A graphics
/// driver that makes the capture panic must not end the recorder. `tell` is
/// called for the first failure of a series.
pub(super) fn supervise(
    name: &str,
    stop: &AtomicBool,
    mut work: impl FnMut(),
    tell: impl Fn(),
) {
    let mut wait = FIRST_WAIT;
    while !stopped(stop) {
        let began = Instant::now();
        let crashed = catch_unwind(AssertUnwindSafe(&mut work)).is_err();
        if stopped(stop) {
            return;
        }
        if began.elapsed() >= RAN_WELL {
            wait = FIRST_WAIT;
        }
        if wait == FIRST_WAIT {
            tell();
        }
        let how = if crashed { "crashed" } else { "ended" };
        log::error(
            "supervisor",
            &format!("'{name}' {how}; starting it again in {} ms", wait.as_millis()),
        );
        sleep_unless_stopped(stop, wait);
        wait = doubled(wait, LONGEST_WAIT);
    }
}

pub(super) fn stopped(stop: &AtomicBool) -> bool {
    stop.load(Ordering::Acquire)
}

fn doubled(wait: Duration, longest: Duration) -> Duration {
    (wait * 2).min(longest)
}

/// Let a clip include the seconds after the key, unless shutdown needs it now.
pub(super) fn wait_for_more(core: &Core, how_long: Duration) {
    let _waited = END.1.wait_timeout_while(hold(&END.0), how_long, |_| !hold(core).shutting_down);
}

/// Sleeps, but not past a stop. False if there was one.
pub(super) fn sleep_unless_stopped(stop: &AtomicBool, how_long: Duration) -> bool {
    let _waited = END.1.wait_timeout_while(hold(&END.0), how_long, |_| !stopped(stop));
    !stopped(stop)
}

/// Waits for threads, but not for ever: one stuck in a driver must not keep
/// the recorder from closing. False if some still run.
pub(super) fn join_all(threads: Vec<JoinHandle<()>>, at_most: Duration) -> bool {
    let end = Instant::now() + at_most;
    let mut all = true;
    for handle in threads {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
        use windows::Win32::System::Threading::WaitForSingleObject;

        let left = end.saturating_duration_since(Instant::now()).as_millis() as u32;
        // SAFETY: the JoinHandle keeps the thread handle alive during the wait.
        if unsafe { WaitForSingleObject(HANDLE(handle.as_raw_handle()), left) } == WAIT_OBJECT_0 {
            let _ = handle.join();
        } else {
            all = false;
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::super::testing::TestCore;
    use super::*;

    #[test]
    fn waits_double_up_to_a_limit() {
        let mut wait = FIRST_WAIT;
        let mut seen = Vec::new();
        for _ in 0..7 {
            seen.push(wait.as_millis());
            wait = doubled(wait, LONGEST_WAIT);
        }
        assert_eq!(seen, [250, 500, 1000, 2000, 4000, 5000, 5000]);
    }

    #[test]
    fn crashed_work_is_started_again() {
        let stop = AtomicBool::new(false);
        let mut runs = 0;
        let told = std::cell::Cell::new(0);
        let work = || {
            runs += 1;
            if runs < 3 {
                std::panic::resume_unwind(Box::new(()));
            }
            stop.store(true, Ordering::Release);
        };
        supervise("test", &stop, work, || told.set(told.get() + 1));
        assert_eq!((runs, told.get()), (3, 1));
    }

    #[test]
    fn a_claim_is_given_back() {
        static FLAG: AtomicBool = AtomicBool::new(false);
        let first = Claim::take(&FLAG);
        assert!(first.is_some());
        assert!(Claim::take(&FLAG).is_none());
        assert!(Claim::take(&FLAG).is_none(), "a failed claim did not give the first one back");
        drop(first);
        assert!(Claim::take(&FLAG).is_some());
    }

    #[test]
    fn a_change_before_the_wait_is_consumed_once() {
        let signal = Signal::new();
        signal.wake();
        signal.wake();
        assert!(*hold(&signal.0));
        signal.wait(Some(Duration::ZERO));
        assert!(!*hold(&signal.0));
    }

    #[test]
    fn a_stop_ends_a_sleep() {
        let began = Instant::now();
        assert!(!sleep_unless_stopped(&AtomicBool::new(true), Duration::from_secs(60)));
        assert!(began.elapsed() < Duration::from_secs(5));
        assert!(sleep_unless_stopped(&AtomicBool::new(false), Duration::from_millis(1)));
    }

    #[test]
    fn the_end_waits_for_saves() {
        let core = TestCore::new();
        let background = core.hold().background.clone();
        assert!(background.wait_idle(Duration::ZERO));
        let work = background.begin();
        assert!(!background.wait_idle(Duration::from_millis(1)));
        drop(work);
        assert!(background.wait_idle(Duration::ZERO));
    }

    #[test]
    fn a_crashed_save_becomes_an_event() {
        let core = TestCore::new();
        in_background(&core.arc(), "test", |e| format!("Clip save failed: {e}"), |_| {
            std::panic::resume_unwind(Box::new(()))
        });
        core.wait_for_saves();
        assert_eq!(core.events()[0], "Clip save failed: The recorder had a problem");
    }
}
