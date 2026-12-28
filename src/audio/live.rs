//! A test with the real sound of this PC. Keeps nothing of what it hears.
//! `cargo test --lib a_tone_is_recorded -- --ignored --nocapture`

use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{out, AudioCaptureManager};
use crate::config::AppConfig;
use crate::ring_buffer::PacketTrack;

/// Does not fit into 10 ms, so that one of them missing is noticed.
const HZ: f64 = 1_037.0;
/// Of 32,768: nobody hears that.
const LEVEL: f32 = 20.0;

fn turn(frame: usize) -> f64 {
    frame as f64 * HZ / 48_000.0 * std::f64::consts::TAU
}

#[test]
#[ignore = "the program that is recorded by the test below"]
fn plays_a_tone() {
    let tone: Vec<[f32; 2]> = (0..48_000 * 30).map(|i| [turn(i).sin() as f32 * LEVEL / 32_768.0; 2]).collect();
    out::play(tone.leak(), 1.0);
    std::thread::sleep(Duration::from_secs(30));
}

struct Player(Child);

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// How loud the tone is in each 10 ms, and how far it has turned since the
/// piece before, in frames.
fn follow(sound: &[i16]) -> Vec<(f64, f64)> {
    let mut last = 0.0;
    let pieces = sound.chunks_exact(480).enumerate().map(|(piece, sound)| {
        let (mut s, mut c) = (0.0, 0.0);
        for (i, v) in sound.iter().enumerate() {
            let (sin, cos) = turn(piece * 480 + i).sin_cos();
            s += f64::from(*v) * sin / 240.0;
            c += f64::from(*v) * cos / 240.0;
        }
        let at = c.atan2(s) / std::f64::consts::TAU;
        let moved = at - last - (at - last).round();
        last = at;
        (s.hypot(c), moved * 48_000.0 / HZ)
    });
    pieces.collect()
}

#[test]
#[ignore = "plays a very quiet tone and keeps every core busy for some seconds"]
fn a_tone_is_recorded_without_a_hole() {
    let me = std::env::current_exe().unwrap();
    let play = ["audio::live::plays_a_tone", "--exact", "--ignored"];
    let player = Player(Command::new(me).args(play).stdout(Stdio::null()).spawn().unwrap());
    std::thread::sleep(Duration::from_millis(700));
    let mut cfg = AppConfig::default();
    cfg.sound.mic.on = false;
    cfg.sound.rest_volume = 0;
    let mut sounds = AudioCaptureManager::new(Arc::new(|| true));
    sounds.set_game(Some(player.0.id()));

    let (start, mut busy, mut slow) = (Instant::now(), false, 0);
    let (mut sound, mut next) = (Vec::new(), None);
    while start.elapsed() < Duration::from_secs(12) {
        sounds.refresh(&cfg);
        for packet in sounds.read(&cfg).iter().filter(|p| p.track == PacketTrack::GameAudio) {
            let apart = next.map_or(0, |next: i64| packet.pts_100ns - next);
            assert!(apart.abs() <= 1, "{apart} between two packets");
            next = Some(packet.pts_100ns + packet.duration_100ns);
            let pcm = packet.data.read().unwrap();
            sound.extend(pcm.as_chunks::<4>().0.iter().map(|f| i16::from_le_bytes([f[0], f[1]])));
        }
        if start.elapsed() > Duration::from_secs(6) && !std::mem::replace(&mut busy, true) {
            let until = Instant::now() + Duration::from_secs(6);
            for _ in 0..std::thread::available_parallelism().map_or(8, usize::from) * 2 {
                std::thread::spawn(move || while Instant::now() < until {});
            }
        }
        // Now and then something takes its time.
        let pause = if start.elapsed().as_secs() / 3 > slow { slow += 1; 800 } else { 20 };
        std::thread::sleep(Duration::from_millis(pause));
    }

    let pieces = follow(&sound);
    let from = pieces.iter().position(|(level, _)| *level > f64::from(LEVEL) / 2.0).expect("the tone") + 5;
    let level = pieces[from..].iter().map(|p| p.0).sum::<f64>() / (pieces.len() - from) as f64;
    let quiet = pieces[from..].iter().filter(|p| (p.0 / level - 1.0).abs() > 0.3).count();
    let jumps: Vec<_> = pieces.iter().enumerate().skip(from).filter(|(_, p)| p.1.abs() > 1.6).map(|(i, p)| (i * 10, p.1.round())).collect();
    println!("{} s of a tone at {level:.1}, {quiet} pieces quieter or louder, jumps {jumps:?}", (pieces.len() - from) / 100);
    assert!(pieces.len() > 1_050 && quiet == 0 && jumps.is_empty());
}
