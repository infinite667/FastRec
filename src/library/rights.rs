//! What to do when Windows does not let FastRec change a clip.

use std::time::{Duration, Instant};

/// What the user is told when Windows says no.
pub const REFUSED: &str = "Windows does not let FastRec change this clip";

/// What Windows says of a file that another program has open.
const IN_USE: [i32; 2] = [32, 33];

/// Whether Windows refused it for want of rights.
pub fn is_refusal(e: &std::io::Error) -> bool {
    e.raw_os_error() == Some(5)
}

/// Whether somebody has the file open, as a player that shows it.
pub fn is_in_use(file: &std::path::Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    let alone = std::fs::OpenOptions::new().read(true).share_mode(0).open(file);
    alone.is_err_and(|e| e.raw_os_error().is_some_and(|code| IN_USE.contains(&code)))
}

/// Does it as soon as nobody else has the file open, as a player that is just
/// closing, but does not wait long.
pub fn when_free<T>(mut work: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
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
