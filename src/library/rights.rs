//! What to do when Windows does not let FastRec change a clip.

use std::time::{Duration, Instant};

/// What the user is told when Windows says no.
pub const REFUSED: &str = "Windows does not let FastRec change this clip";

/// Whether Windows refused it for want of rights.
pub fn is_refusal(e: &std::io::Error) -> bool {
    e.raw_os_error() == Some(5)
}

/// Does it as soon as nobody else has the file open, as a player that is just
/// closing, but does not wait long.
pub fn when_free<T>(mut work: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    const IN_USE: [i32; 2] = [32, 33];
    let give_up = Instant::now() + Duration::from_secs(5);
    loop {
        match work() {
            Err(e) if e.raw_os_error().is_some_and(|code| IN_USE.contains(&code)) && Instant::now() < give_up => {
                std::thread::sleep(Duration::from_millis(50));
            }
            done => return done,
        }
    }
}
