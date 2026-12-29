//! The recorder has the app make a clip small. So the recorder stays as light
//! as it is, and nothing that goes wrong with a clip can touch the recording.
//!
//! When the recorder is gone, so is the reason to go on. The app answers
//! with lines: how far it is in percent, and at the end `done` or what failed.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use super::{CompressCodec, CompressOptions};

/// Followed by a clip, where the small one goes, and its limit in MB.
pub const ARG: &str = "--shrink";

const DONE: &str = "done";
const LOOK_EVERY: Duration = Duration::from_millis(500);

/// Has `app` make a small copy of `clip` at `out`. `go_on` is called again and
/// again with the percentage; `false` stops it.
pub fn ask(app: &Path, clip: &Path, out: &Path, mb: u32, mut go_on: impl FnMut(u32) -> bool) -> Result<(), String> {
    use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW};
    let mut child = Command::new(app)
        .arg(ARG)
        .args([clip, out])
        .arg(mb.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags((BELOW_NORMAL_PRIORITY_CLASS | CREATE_NO_WINDOW).0)
        .spawn()
        .map_err(|e| format!("start {}: {e}", app.display()))?;
    let (tell, lines) = std::sync::mpsc::channel();
    let output = child.stdout.take();
    std::thread::spawn(move || {
        let lines = output.map(|o| BufReader::new(o).lines()).into_iter().flatten().map_while(Result::ok);
        for line in lines {
            if tell.send(line).is_err() {
                return;
            }
        }
    });
    let (mut percent, mut last) = (0, String::new());
    loop {
        if !go_on(percent) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Cancelled".to_owned());
        }
        match lines.recv_timeout(LOOK_EVERY) {
            Ok(line) => match line.parse() {
                Ok(now) => percent = now,
                Err(_) => last = line,
            },
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    let _ = child.wait();
    match last.as_str() {
        DONE => Ok(()),
        "" => Err("it ended without an answer".to_owned()),
        why => Err(why.to_owned()),
    }
}

/// The part of the app: true if that was all it was started for.
pub fn answer(args: &[String]) -> bool {
    let Some(at) = args.iter().position(|a| a == ARG) else { return false };
    let [clip, out, mb] = args.get(at + 1..at + 4).unwrap_or(&[]) else { return true };
    let max_mb = mb.parse().unwrap_or(20);
    crate::video_out::gpu::LAST_IN_LINE.store(true, Ordering::Relaxed);

    let (cancel, progress) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU32::new(0)));
    let stop = cancel.clone();
    std::thread::spawn(move || {
        // Nothing is ever written there: it ends when the recorder does.
        let _ = std::io::stdin().lock().read(&mut [0]);
        stop.store(true, Ordering::Release);
    });
    let shown = progress.clone();
    std::thread::spawn(move || {
        let mut before = 0;
        loop {
            std::thread::sleep(LOOK_EVERY);
            let now = shown.load(Ordering::Acquire).min(99);
            if now != before {
                line(&now.to_string());
                before = now;
            }
        }
    });
    let options = CompressOptions { max_mb, height: 0, fps: 0, codec: CompressCodec::Auto };
    match super::shrink(Path::new(clip), Path::new(out), options, &progress, &cancel) {
        Ok(_) => line(DONE),
        Err(why) => line(&why.replace(['\r', '\n'], " ")),
    }
    true
}

fn line(text: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{text}").and_then(|()| out.flush());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_its_own_argument_counts() {
        let args = |all: &[&str]| all.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>();
        assert!(!answer(&args(&["--photo", "a.png"])));
        assert!(answer(&args(&[ARG])) && answer(&args(&[ARG, "a.mp4"])));
    }

    #[test]
    fn without_the_app_the_clip_stays() {
        let file = Path::new("C:/no/such");
        assert!(ask(&file.with_extension("exe"), file, file, 20, |_| true).unwrap_err().starts_with("start "));
    }

    #[test]
    fn what_another_program_says_is_an_error() {
        // It writes something of its own and ends at once.
        let cmd = Path::new(r"C:\windows\system32\cmd.exe");
        let answer = ask(cmd, Path::new("/c"), Path::new("echo"), 5, |_| true);
        assert!(answer.is_err(), "{answer:?}");
    }
}
