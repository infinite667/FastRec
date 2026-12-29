//! The FastRec outro at the end of edited clips: a short film that is part of the
//! program, wide or tall, over the last picture of the edit as it goes dark.

use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

use super::canvas::{Canvas, Drawn};
use super::media::sound_streams;
use super::model::{Edges, Media, Project};
use super::render::{render, Feed, Options};
use crate::remuxer::add_stems;
use crate::transcoder::{sound::{Sound, Stems}, source};
use crate::video_out::{Gpu, MediaFoundation, VideoOut};

pub const SECS: f64 = 3.7;
/// The last picture of the edit is gone by then.
const DARK: f64 = 0.34;
/// The ground of the film: rgb(11, 10, 16) in BT.709, TV range.
const GROUND: [f32; 3] = [25.1, 130.5, 128.2];

const WIDE: &[u8] = include_bytes!("../../assets/outro/wide.mp4");
const TALL: &[u8] = include_bytes!("../../assets/outro/tall.mp4");

/// Behind the video in a file that has the outro: an MP4 box players skip.
const MARK: [u8; 24] = *b"\0\0\0\x18freeFastRec outro v1";

/// The film that fits, as a file Windows can read. In narrow pictures the name
/// would not fit into the wide one.
fn film((w, h): (u32, u32)) -> Result<Media, String> {
    let tall = f64::from(w) < f64::from(h) * 0.75;
    let (name, bytes, width, height) = if tall { ("tall", TALL, 1080, 1920) } else { ("wide", WIDE, 1920, 1080) };
    let path = in_file(&std::env::temp_dir(), name, bytes).map_err(|e| format!("outro: {e}"))?;
    let path = path.to_string_lossy().into_owned();
    Ok(Media { path, name: "FastRec".to_owned(), secs: SECS, width, height, fps: 60, still: false, clip: None })
}

fn in_file(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    let path = dir.join(format!("fastrec_outro_{name}.mp4"));
    if std::fs::read(&path).is_ok_and(|there| there == bytes) {
        return Ok(path);
    }
    let part = dir.join(format!("fastrec_outro_{name}_{}.part", std::process::id()));
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, &path)?;
    Ok(path)
}

/// The film, picture by picture in the size of the edit.
pub(super) struct Outro {
    project: Arc<Project>,
    canvas: Canvas,
    feed: Feed,
    sound: Option<Sound>,
    heard: f64,
}

impl Outro {
    pub(super) fn open(size: (u32, u32), gpu: Option<&Gpu>) -> Result<Self, String> {
        let media = film(size)?;
        let path = PathBuf::from(&media.path);
        let info = source::probe(&path, SECS as f32)?;
        let (streams, _) = sound_streams(&path)?;
        let sound = Sound::open(&path, &streams, 0, SECS, None);
        let mut project = Project::new(media);
        project.edges = Edges::Fill;
        let feed = Feed::open(&project.parts[0], &project.media[0], Some(&info), gpu, 0.0)?;
        let project = Arc::new(project);
        Ok(Self { canvas: Canvas::new(project.clone(), size), project, feed, sound, heard: 0.0 })
    }

    /// Its sound up to a time.
    pub(super) fn hear(&mut self, until: f64, out: &mut VideoOut) -> Result<(), String> {
        while self.heard < until.min(SECS) {
            let Some(pcm) = self.sound.as_mut().and_then(|s| s.read(4800)) else { break };
            self.heard += pcm.len() as f64 / 4.0 / 48_000.0;
            out.push_audio(&pcm)?;
        }
        Ok(())
    }

    /// The picture at `t`, as NV12. `last` is the last one of the edit.
    pub(super) fn picture(&mut self, gpu: Option<&Gpu>, t: f64, last: Option<&[u8]>) -> Result<&[u8], String> {
        let pixels = self.feed.at(t)?.ok_or("the outro has no pictures")?;
        let part = &self.project.parts[0];
        self.canvas.draw(gpu, Some(Drawn { pixels: &pixels, part, level: 1.0, clear: None }), &[], t)?;
        let left = left(t);
        if let Some(last) = last.filter(|l| left > 0.0 && l.len() == self.canvas.nv12.len()) {
            let (w, h) = self.canvas.size();
            over(&mut self.canvas.nv12, last, left, w as usize * h as usize);
        }
        Ok(&self.canvas.nv12)
    }
}

/// How much is left of the last picture of the edit.
fn left(t: f64) -> f32 {
    (1.0 - (t / DARK).clamp(0.0, 1.0)).powi(3) as f32
}

/// The film over a picture that is `left` there: its ground comes as that goes,
/// and what shines on it is there from the start.
fn over(film: &mut [u8], last: &[u8], left: f32, luma: usize) {
    let none = [16.0, 128.0, 128.0];
    for (i, (f, l)) in film.iter_mut().zip(last).enumerate() {
        let c = if i < luma { 0 } else { 1 + (i - luma) % 2 };
        *f = (f32::from(*f) + (f32::from(*l) - none[c]) * left - (GROUND[c] - none[c]) * left).round().clamp(0.0, 255.0) as u8;
    }
}

/// Notes in a finished file that it ends with the outro.
pub(crate) fn mark(path: &Path) -> std::io::Result<()> {
    OpenOptions::new().append(true).open(path)?.write_all(&MARK)
}

fn has_outro(path: &Path) -> bool {
    let look = || {
        let mut f = std::fs::File::open(path).ok()?;
        let all = crate::clip_tag::boxes(&mut f).ok()?;
        // FastRec's own info about the clip may come after it.
        let (at, ..) = *all.iter().rev().take(2).find(|(_, size, kind, _)| *size == MARK.len() as u64 && kind == b"free")?;
        let mut found = [0; MARK.len()];
        f.seek(SeekFrom::Start(at)).ok()?;
        f.read_exact(&mut found).ok()?;
        Some(found == MARK)
    };
    look().unwrap_or(false)
}

/// How long a clip is without the outro it may have already: edited again, it
/// gets a new one at its new end.
pub fn length_without(path: &Path, secs: f64) -> f64 {
    if secs > SECS + 0.2 && has_outro(path) { secs - SECS } else { secs }
}

/// A file made of all of another one ends as that does.
pub fn carry(from: &Path, to: &Path) {
    if has_outro(from) && !has_outro(to) {
        if let Err(e) = mark(to) {
            crate::log::warn("editor", &format!("outro not noted: {e}"));
        }
    }
}

/// Writes `clip` with the outro behind it to `out`. Its separate sounds stay
/// separate. Slow: for a background thread.
pub fn add(clip: &Path, out: &Path, o: Options, progress: &AtomicU32, cancel: &AtomicBool) -> Result<(), String> {
    let media = super::media::video(clip, "clip")?;
    let stems = {
        let _mf = MediaFoundation::start()?;
        let info = source::probe(clip, media.secs as f32)?;
        Stems::of(clip, &info.sound, media.secs, &|| cancel.load(Ordering::Acquire))
    };
    render(&Project::new(media), out, Options { outro: true, ..o }, progress, cancel)?;
    if stems.tracks.is_empty() {
        return Ok(());
    }
    let all = PathBuf::from(format!("{}.all", out.display()));
    let done = add_stems(out, &all, &stems.mix, &stems.tracks).and_then(|()| {
        carry(out, &all);
        std::fs::rename(&all, out).map_err(|e| format!("save result: {e}"))
    });
    if done.is_err() {
        let _ = std::fs::remove_file(&all);
        let _ = std::fs::remove_file(out);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    #[test]
    fn an_outro_is_noted_and_left_out_the_next_time() {
        let dir = TestDir::new("outro");
        let file = dir.join("clip.mp4");
        std::fs::write(&file, b"\0\0\0\x10ftypisommp42").unwrap();
        assert_eq!(length_without(&file, 10.0), 10.0);
        mark(&file).unwrap();
        assert!((length_without(&file, 10.0) - 6.3).abs() < 1e-9);
        assert_eq!(length_without(&file, 3.0), 3.0, "too short to have one");
        // The info about the clip goes behind it.
        crate::clip_tag::write(&file, &Default::default()).unwrap();
        assert!(has_outro(&file));
        assert!(!has_outro(&dir.join("gone.mp4")));
        let small = dir.join("small.mp4");
        std::fs::write(&small, b"\0\0\0\x10ftypisommp42").unwrap();
        carry(&file, &small);
        carry(&file, &small);
        assert_eq!(std::fs::metadata(&small).unwrap().len(), 16 + MARK.len() as u64);
    }

    #[test]
    fn the_last_picture_goes_dark_under_the_film() {
        let last = [235, 235, 16, 16, 90, 240];
        let ground = GROUND.map(|v| v.round() as u8);
        let film = [ground[0], 235, ground[0], ground[0], ground[1], ground[2]];
        let at = |left: f32| {
            let mut f = film;
            over(&mut f, &last, left, 4);
            f
        };
        assert_eq!(at(0.0), film);
        let start = at(1.0);
        for (now, was) in start.iter().zip(&last) {
            assert!(now.abs_diff(*was) <= 20, "{start:?}");
        }
        let half = at(0.5);
        assert!(half[0] < start[0] && half[0] > film[0] && half[1] >= 235);
        assert!(left(0.0) == 1.0 && left(DARK) == 0.0 && left(2.0) == 0.0);
    }

    #[test]
    fn the_film_is_written_once_and_mended() {
        let dir = TestDir::new("outro-film");
        let path = in_file(&dir, "wide", b"film").unwrap();
        std::fs::write(&path, b"broken").unwrap();
        assert_eq!(std::fs::read(in_file(&dir, "wide", b"film").unwrap()).unwrap(), b"film");
        assert_eq!(std::fs::read_dir(&*dir).unwrap().count(), 1);
    }
}
