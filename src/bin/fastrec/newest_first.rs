//! Work that is asked for while something scrolls by: what came into view last
//! is done first, and what was passed long ago not at all.

use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;

struct Waiting<J> {
    /// Each with the group it was asked for in. Those only go up.
    jobs: VecDeque<(u64, J)>,
    group: u64,
    over: bool,
}

impl<J> Waiting<J> {
    /// The first one of the newest group.
    fn take(&mut self) -> Option<J> {
        let newest = self.jobs.back()?.0;
        let first = self.jobs.partition_point(|(group, _)| *group < newest);
        self.jobs.remove(first).map(|(_, job)| job)
    }
}

struct Shared<J> {
    waiting: Mutex<Waiting<J>>,
    news: Condvar,
}

impl<J> Shared<J> {
    fn lock(&self) -> MutexGuard<'_, Waiting<J>> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for something to do. `None` when it is over.
    fn next(&self) -> Option<J> {
        let mut waiting = self.lock();
        while !waiting.over {
            if let Some(job) = waiting.take() {
                return Some(job);
            }
            waiting = self.news.wait(waiting).unwrap_or_else(PoisonError::into_inner);
        }
        None
    }
}

/// Dropping it leaves out what was not begun.
pub(crate) struct NewestFirst<J> {
    shared: Arc<Shared<J>>,
    most: usize,
}

impl<J: Send + 'static> NewestFirst<J> {
    /// `most`: how many may wait.
    pub(crate) fn start(threads: usize, most: usize, work: impl Fn(J) + Clone + Send + 'static) -> Self {
        let waiting = Mutex::new(Waiting { jobs: VecDeque::new(), group: 0, over: false });
        let shared = Arc::new(Shared { waiting, news: Condvar::new() });
        for _ in 0..threads {
            let (shared, work) = (shared.clone(), work.clone());
            thread::spawn(move || {
                while let Some(job) = shared.next() {
                    // A broken file must not end the work on all others.
                    let _ = catch_unwind(AssertUnwindSafe(|| work(job)));
                }
            });
        }
        Self { shared, most }
    }

    /// What is asked for from now on goes before the rest.
    pub(crate) fn begin_group(&self) {
        self.shared.lock().group += 1;
    }

    /// Gives back the one that is left out for this, when too many wait.
    pub(crate) fn add(&self, job: J) -> Option<J> {
        let mut waiting = self.shared.lock();
        let group = waiting.group;
        waiting.jobs.push_back((group, job));
        let left_out = if waiting.jobs.len() > self.most { waiting.jobs.pop_front() } else { None };
        drop(waiting);
        self.shared.news.notify_one();
        left_out.map(|(_, job)| job)
    }
}

impl<J> Drop for NewestFirst<J> {
    fn drop(&mut self) {
        let mut waiting = self.shared.lock();
        waiting.over = true;
        waiting.jobs.clear();
        drop(waiting);
        self.shared.news.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
    use std::time::Duration;

    /// Gives back what it did, in order. It begins once told to.
    fn queue(most: usize) -> (NewestFirst<i32>, Receiver<i32>, std::sync::mpsc::Sender<()>) {
        let ((tx, done), (go, wait)) = (channel(), channel::<()>());
        let wait = Arc::new(Mutex::new(wait));
        let work = move |n: i32| {
            if n == 0 {
                let _ = wait.lock().unwrap().recv();
            }
            assert!(n != -1, "a broken one, on purpose");
            let _ = tx.send(n);
        };
        (NewestFirst::start(1, most, work), done, go)
    }

    fn all(done: &Receiver<i32>, count: usize) -> Vec<i32> {
        (0..count).map(|_| done.recv_timeout(Duration::from_secs(20)).unwrap()).collect()
    }

    /// Until the only thread is busy with the first one.
    fn hold(queue: &NewestFirst<i32>) {
        assert!(queue.add(0).is_none());
        while !queue.shared.lock().jobs.is_empty() {
            thread::yield_now();
        }
    }

    #[test]
    fn what_came_into_view_last_goes_first() {
        let (queue, done, go) = queue(10);
        hold(&queue);
        for group in [[1, 2], [3, -1], [5, 6]] {
            queue.begin_group();
            assert!(group.map(|n| queue.add(n)) == [None, None]);
        }
        go.send(()).unwrap();
        assert_eq!(all(&done, 6), [0, 5, 6, 3, 1, 2]);
    }

    #[test]
    fn what_was_passed_long_ago_is_left_out() {
        let (queue, done, go) = queue(2);
        hold(&queue);
        assert_eq!([1, 2, 3, 4].map(|n| queue.add(n)), [None, None, Some(1), Some(2)]);
        go.send(()).unwrap();
        assert_eq!(all(&done, 3), [0, 3, 4]);
        drop(queue);
        let after = done.recv_timeout(Duration::from_secs(20));
        assert_eq!(after, Err(RecvTimeoutError::Disconnected), "the thread ends");
    }
}
