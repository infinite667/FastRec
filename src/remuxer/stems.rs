//! Puts more sound tracks into a finished MP4, behind the mix it has. Pictures
//! and mix are copied as they are, and stay as well mingled as they were.

use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

use super::mp4_boxes::{begin_mdat, box_bytes, build_aac_stsd, build_moov, file_type, finish_mdat, with_pasp, write_box, Kind, Track, MDAT_START, SOUND_RATE};
use super::mp4_parse::{present_samples, read_movie};
use super::mp4_stream::AAC_FRAME;
use super::{flush_to_disk, MuxedSample, WRITE_BUFFER};

/// A sound that is encoded already.
pub(crate) struct Stem {
    pub name: String,
    /// The decoder setup.
    pub config: Vec<u8>,
    pub packets: Vec<Vec<u8>>,
}

impl Stem {
    /// What it adds to a file, its part of the index included.
    pub(crate) fn bytes(&self) -> u64 {
        1024 + self.packets.iter().map(|p| p.len() as u64 + 8).sum::<u64>()
    }
}

/// `src` with `stems` as further tracks. Its own sound gets the name `mix` and
/// stays the one that players play.
pub(crate) fn add_stems(src: &Path, dst: &Path, mix: &str, stems: &[Stem]) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("add sound tracks: {e}");
    let mut source = File::open(src).map_err(failed)?;
    let len = source.metadata().map_err(failed)?.len();
    let movie = read_movie(&mut source)?;
    let video = movie.video().ok_or("add sound tracks: no video")?;
    let sound = movie.tracks.iter().find(|t| !t.is_video);
    let mut own: Vec<Vec<MuxedSample>> = std::iter::once(video).chain(sound).map(|t| present_samples(&t.samples, len)).collect();

    // In the order they have in the file, which is how players want them.
    let mut order: Vec<(usize, usize)> =
        own.iter().enumerate().flat_map(|(track, samples)| (0..samples.len()).map(move |at| (track, at))).collect();
    order.sort_by_key(|&(track, at)| own[track][at].offset);
    let from: Vec<(u64, u32)> = order.iter().map(|&(track, at)| (own[track][at].offset, own[track][at].size)).collect();

    let place = |pos: &mut u64, size: u32| {
        let at = *pos;
        *pos += u64::from(size);
        at
    };
    let mut pos = 0;
    for &(track, at) in &order {
        let size = own[track][at].size;
        own[track][at].offset = place(&mut pos, size);
    }
    let mut added: Vec<Vec<MuxedSample>> = stems
        .iter()
        .map(|stem| {
            let packet = |p: &Vec<u8>| MuxedSample {
                offset: place(&mut pos, p.len() as u32),
                size: p.len() as u32,
                duration_ticks: AAC_FRAME as u32,
                cts_offset: 0,
                is_sync: true,
            };
            stem.packets.iter().map(packet).collect()
        })
        .collect();

    let picture = with_pasp(&video.stsd_box);
    let stem_boxes: Vec<Vec<u8>> = stems.iter().map(|s| build_aac_stsd(&s.config)).collect();
    let index = |own: &[Vec<MuxedSample>], added: &[Vec<MuxedSample>]| {
        let length = |samples: &[MuxedSample]| samples.iter().map(|s| u64::from(s.duration_ticks)).sum();
        let kind = Kind::Video { width: video.width, height: video.height };
        let mut tracks = vec![Track { kind, timescale: video.timescale, ticks: length(&own[0]), stsd: &picture, samples: &own[0] }];
        if let (Some(sound), Some(samples)) = (sound, own.get(1)) {
            let kind = Kind::Sound { name: mix, on: true };
            tracks.push(Track { kind, timescale: sound.timescale, ticks: length(samples), stsd: &sound.stsd_box, samples });
        }
        for ((stem, stsd), samples) in stems.iter().zip(&stem_boxes).zip(added) {
            let kind = Kind::Sound { name: &stem.name, on: false };
            tracks.push(Track { kind, timescale: SOUND_RATE, ticks: length(samples), stsd, samples });
        }
        build_moov(&tracks, true)
    };
    // The index comes first, so its size has to be known before the places are.
    // Places far into a file need more room, so it is measured with those.
    let shift = |lists: &mut [Vec<MuxedSample>], by: u64| lists.iter_mut().flatten().for_each(|s| s.offset += by);
    let brand = box_bytes(*b"ftyp", &file_type());
    let mut start = brand.len() as u64 + 8 + index(&own, &added).len() as u64 + MDAT_START;
    if start + pos > u64::from(u32::MAX) {
        start += order.len() as u64 * 4 + added.iter().map(|s| s.len() as u64 * 4).sum::<u64>();
    }
    shift(&mut own, start);
    shift(&mut added, start);
    let moov = index(&own, &added);
    let mdat = brand.len() as u64 + 8 + moov.len() as u64;
    let spare = (start - MDAT_START).checked_sub(mdat).ok_or("add sound tracks: the index is too big")?;

    let mut out = BufWriter::with_capacity(WRITE_BUFFER, File::create(dst).map_err(failed)?);
    let write = || -> std::io::Result<()> {
        out.write_all(&brand)?;
        write_box(&mut out, *b"moov", &moov)?;
        if spare >= 8 {
            write_box(&mut out, *b"free", &vec![0; spare as usize - 8])?;
        } else if spare > 0 {
            return Err(std::io::Error::other("no room for the index"));
        }
        begin_mdat(&mut out)?;
        let mut source = BufReader::with_capacity(WRITE_BUFFER, source);
        let mut at = source.stream_position()?;
        for &(offset, size) in &from {
            if at == offset {
                at += u64::from(size);
            } else {
                source.seek(SeekFrom::Start(offset))?;
                at = offset + u64::from(size);
            }
            let copied = std::io::copy(&mut (&mut source).take(u64::from(size)), &mut out)?;
            if copied != u64::from(size) {
                return Err(std::io::ErrorKind::UnexpectedEof.into());
            }
        }
        stems.iter().flat_map(|s| &s.packets).try_for_each(|p| out.write_all(p))
    };
    write().map_err(failed)?;
    finish_mdat(&mut out, start - MDAT_START)?;
    flush_to_disk(out).map_err(failed)
}

/// Tells whether two files hold the same pictures and sound: only their sizes
/// and lengths are looked at, so it is quick. The name, star or folder that is
/// kept in the file does not change it.
pub fn content_mark(path: &Path) -> Option<u64> {
    use std::hash::{Hash, Hasher};
    let mut file = File::open(path).ok()?;
    let mut mark = std::hash::DefaultHasher::new();
    if super::is_mkv(path) {
        file.metadata().ok()?.len().hash(&mut mark);
        return Some(mark.finish());
    }
    for track in read_movie(&mut file).ok()?.tracks {
        track.handler_name.hash(&mut mark);
        for sample in &track.samples {
            (sample.size, sample.duration_ticks).hash(&mut mark);
        }
    }
    Some(mark.finish())
}

#[cfg(test)]
mod tests {
    use super::super::mp4_stream::Mp4Writer;
    use super::super::{probe_mp4_audio_track_names, probe_mp4_frame_times, probe_mp4_metadata};
    use super::*;
    use crate::config::VideoCodec;

    fn small_clip(path: &Path) {
        let mut out = Mp4Writer::create(path, VideoCodec::H264, 640, 360, 4, 4).unwrap();
        out.set_header(&[0, 0, 0, 1, 0x67, 0x64, 0, 42, 1, 0, 0, 0, 1, 0x68, 1, 2]);
        out.set_audio_config(&[0x11, 0x90]);
        for n in 0..30_u8 {
            // The second picture is shown after the third.
            let shown = [0, 2, 1].get(usize::from(n)).copied().unwrap_or(n);
            out.write_video(&[0, 0, 0, 1, if n == 0 { 0x65 } else { 0x41 }, n, 9], i64::from(shown) * 333_333, n == 0).unwrap();
            out.write_audio(&[n, 7, 7]).unwrap();
        }
        out.finish(333_333).unwrap();
    }

    fn samples(path: &Path) -> Vec<(String, Vec<Vec<u8>>)> {
        let data = std::fs::read(path).unwrap();
        let movie = read_movie(&mut File::open(path).unwrap()).unwrap();
        let bytes = |s: &MuxedSample| data[s.offset as usize..][..s.size as usize].to_vec();
        movie.tracks.iter().map(|t| (t.handler_name.clone(), t.samples.iter().map(bytes).collect())).collect()
    }

    #[test]
    fn every_track_is_where_the_index_says() {
        let dir = std::env::temp_dir().join(format!("fastrec-stems-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (src, dst) = (dir.join("a.mp4"), dir.join("b.mp4"));
        small_clip(&src);
        let stem = |name: &str, first: u8| Stem {
            name: name.to_owned(),
            config: vec![0x11, 0x90],
            packets: (0..5).map(|n| vec![first, n]).collect(),
        };
        let stems = [stem("Game Audio", 50), stem("Microphone", 60)];
        add_stems(&src, &dst, "FastRec Mix", &stems).unwrap();

        let (before, after) = (samples(&src), samples(&dst));
        assert_eq!(after.len(), 4);
        assert_eq!((&after[0].1, &after[1].1), (&before[0].1, &before[1].1), "pictures and mix are the same");
        assert_eq!((&after[2].1, &after[3].1), (&stems[0].packets, &stems[1].packets));
        assert_eq!(probe_mp4_audio_track_names(&dst), ["FastRec Mix", "Game Audio", "Microphone"]);
        assert_eq!(probe_mp4_frame_times(&dst), probe_mp4_frame_times(&src));
        assert_eq!(probe_mp4_metadata(&dst).unwrap().width, 640);
        let data = std::fs::read(&dst).unwrap();
        let find = |tag: &[u8]| data.windows(4).position(|w| w == tag).unwrap();
        assert!(find(b"moov") < find(b"mdat"), "it plays before it is fully loaded");
        let grown = data.len() as u64 - std::fs::metadata(&src).unwrap().len();
        assert!(grown <= stems.iter().map(Stem::bytes).sum(), "{grown}");
        assert!(content_mark(&src).is_some() && content_mark(&src) != content_mark(&dst));
        assert_eq!(content_mark(&dst), content_mark(&dst));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
