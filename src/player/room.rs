//! Keeps open videos from piling up. Each one takes 50 to 300 MB on the
//! graphics card, and one that was told to end still holds that until its
//! thread is done, which takes long on a slow drive.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Videos open on the graphics card.
static OPEN: AtomicUsize = AtomicUsize::new(0);
/// Those that were told to end and have not yet.
static LEAVING: Mutex<usize> = Mutex::new(0);
/// One of them ended, or somebody who waits was called off.
static NEWS: Condvar = Condvar::new();

/// With more than this leaving, a new one waits for a while.
const FEW: usize = 1;
const FOR_A_FEW: Duration = Duration::from_secs(2);
/// From this many on, it waits longer.
const MANY: usize = 4;
const FOR_MANY: Duration = Duration::from_secs(10);

fn leaving() -> MutexGuard<'static, usize> {
    LEAVING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Counts one video for as long as it exists.
pub(super) struct Place(());

impl Place {
    pub(super) fn take() -> Self {
        OPEN.fetch_add(1, Ordering::AcqRel);
        Self(())
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        OPEN.fetch_sub(1, Ordering::AcqRel);
    }
}

/// How many videos are open on the graphics card right now.
pub fn open_videos() -> usize {
    OPEN.load(Ordering::Acquire)
}

/// Shared by the owner of a video and its thread. From `leave` until both have
/// let go of it, it counts as leaving.
#[derive(Default)]
pub(super) struct Guest(AtomicBool);

impl Guest {
    pub(super) fn leave(&self) {
        if !self.0.swap(true, Ordering::AcqRel) {
            *leaving() += 1;
        }
    }
}

impl Drop for Guest {
    fn drop(&mut self) {
        if *self.0.get_mut() {
            *leaving() -= 1;
            NEWS.notify_all();
        }
    }
}

/// Raises the flag that a video looks at to end, also while it still waits.
pub(super) fn call_off(flag: &AtomicBool) {
    flag.store(true, Ordering::Release);
    // Whoever waits has either seen the flag or listens by now.
    drop(leaving());
    NEWS.notify_all();
}

/// Waits until those that leave have given their memory back, but not for
/// ever. False when this one was called off meanwhile.
pub(super) fn wait_for_room(called_off: &AtomicBool) -> bool {
    let begun = Instant::now();
    let mut count = leaving();
    while !called_off.load(Ordering::Acquire) {
        let left = patience(*count).saturating_sub(begun.elapsed());
        if left.is_zero() {
            return true;
        }
        count = NEWS.wait_timeout(count, left).unwrap_or_else(PoisonError::into_inner).0;
    }
    false
}

/// How long a new one waits while this many leave.
fn patience(leaving: usize) -> Duration {
    match leaving {
        0..=FEW => Duration::ZERO,
        MANY.. => FOR_MANY,
        _ => FOR_A_FEW,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::thread;

    #[test]
    fn a_new_one_waits_for_those_that_leave_but_not_for_ever() {
        assert_eq!([0, 1].map(patience), [Duration::ZERO; 2]);
        assert_eq!([2, 3].map(patience), [FOR_A_FEW; 2]);
        assert_eq!([4, 90].map(patience), [FOR_MANY; 2]);
    }

    #[test]
    fn waiting_ends_with_those_that_leave_or_when_called_off() {
        let guests: Vec<Guest> = (0..MANY + 2).map(|_| Guest::default()).collect();
        // Told twice, it still counts once.
        guests.iter().chain(&guests).for_each(Guest::leave);
        assert!(*leaving() >= guests.len());
        let wait = |flag: &Arc<AtomicBool>| {
            let flag = flag.clone();
            thread::spawn(move || (wait_for_room(&flag), Instant::now()))
        };
        let (unwanted, wanted) = (Arc::default(), Arc::default());
        let (a, b) = (wait(&unwanted), wait(&wanted));
        thread::sleep(Duration::from_millis(30));
        assert!(!a.is_finished() && !b.is_finished());

        call_off(&unwanted);
        assert!(!a.join().unwrap().0);
        assert!(!b.is_finished());
        let gone = Instant::now();
        drop(guests);
        let (let_in, at) = b.join().unwrap();
        assert!(let_in && at - gone < FOR_A_FEW, "it was told, and did not just run out of patience");
    }
}
