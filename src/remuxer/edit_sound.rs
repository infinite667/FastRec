//! Which sound an edited clip gets: what is copied, what is silenced, what is made again.

use std::path::Path;

use super::aac::{silent_aac_packet, BEST_BYTES_PER_SEC};
use super::edit::ClipEditSpec;
use super::mp4_boxes::SOUND_RATE;
use super::mp4_parse::{boxes, present_samples, seconds, start_times, ParsedTrack};
use super::remade_sound::{Layer, RemadeSound};
use super::{is_mix_track_name, MuxedSample, MIX_TRACK_NAME};
use crate::player::TrackSound;

const UNNAMED_SOUND: &str = "FastRec Audio";
pub(super) const NO_SOUND: &str = "The clip's audio could not be read, so nothing was saved.";
pub(super) const NO_SILENCE: &str = "The muted part could not be silenced, so nothing was saved.";

pub(super) fn shown_name(track: &ParsedTrack) -> &str {
    if track.handler_name.is_empty() {
        UNNAMED_SOUND
    } else {
        &track.handler_name
    }
}

/// Which sound tracks are copied and which are made again.
pub(super) struct SoundPlan<'a> {
    mix: Option<&'a ParsedTrack>,
    separate: Vec<&'a ParsedTrack>,
    spec: &'a ClipEditSpec<'a>,
}

impl<'a> SoundPlan<'a> {
    pub fn new(mut tracks: Vec<&'a ParsedTrack>, spec: &'a ClipEditSpec<'a>) -> Self {
        let has_mix = tracks.len() >= 2 && is_mix_track_name(&tracks[0].handler_name);
        let mix = has_mix.then(|| tracks.remove(0));
        SoundPlan { mix, separate: tracks, spec }
    }

    fn is_muted(&self, index: usize) -> bool {
        self.spec.muted_audio_tracks.contains(&index)
    }

    fn all_muted(&self) -> bool {
        (0..self.separate.len()).all(|index| self.is_muted(index))
    }

    /// The muted parts of a track in seconds, start before end.
    fn muted_parts(&self, index: usize) -> Vec<(f64, f64)> {
        let ranges = self.spec.audio_mute_ranges.iter().filter(|(track, ..)| *track == index);
        ranges
            .map(|&(_, a, b)| (f64::from(a.min(b)), f64::from(a.max(b))))
            .filter(|(from, to)| from < to)
            .collect()
    }

    fn volume(&self, index: usize) -> f64 {
        let found = self.spec.track_volumes.iter().find(|(track, _)| *track == index);
        match found {
            Some((_, volume)) if *volume <= 0.001 => 0.0,
            Some((_, volume)) if !volume.is_nan() => f64::from(volume.min(crate::audio::loudness::MOST)),
            _ => 1.0,
        }
    }

    fn has_volume(&self, index: usize) -> bool {
        (self.volume(index) - 1.0).abs() > 0.005
    }

    /// Whether the mix no longer holds what it should.
    fn mix_changes(&self) -> bool {
        (0..self.separate.len()).any(|index| {
            self.is_muted(index) || self.has_volume(index) || !self.muted_parts(index).is_empty()
        })
    }

    /// A track with another volume is made again too, or the clip would sound as
    /// before wherever its tracks are played one by one, as in FastRec.
    fn track_changes(&self, index: usize) -> bool {
        self.has_volume(index) && !self.is_muted(index)
    }

    pub fn copies(
        &self,
        pieces: &[(f64, f64)],
        source_len: u64,
    ) -> Result<Vec<SoundCopy<'a>>, String> {
        let mut copies = Vec::new();
        if let Some(mix) = self.mix.filter(|_| !self.mix_changes()) {
            copies.push(SoundCopy::new(0, mix, &[], pieces, source_len)?);
        }
        for (index, track) in self.separate.iter().enumerate() {
            if !self.is_muted(index) && !self.track_changes(index) {
                let muted = self.muted_parts(index);
                copies.push(SoundCopy::new(index + 1, track, &muted, pieces, source_len)?);
            }
        }
        copies.retain(|copy| !copy.packets.is_empty());
        Ok(copies)
    }

    /// The tracks that have to be made again. Their sound is read while they are written.
    pub fn remake(&self, src: &Path, pieces: &[(f64, f64)]) -> Result<Vec<RemadeSound>, String> {
        let mut remade = Vec::new();
        if let Some(mix) = self.mix.filter(|_| self.mix_changes() && !self.all_muted()) {
            let all: Vec<usize> = (0..self.separate.len()).collect();
            remade.push(self.remake_from(src, pieces, &all, (0, MIX_TRACK_NAME, mix))?);
        }
        for (index, track) in self.separate.iter().enumerate().filter(|(index, _)| self.track_changes(*index)) {
            remade.push(self.remake_from(src, pieces, &[index], (index + 1, shown_name(track), track))?);
        }
        Ok(remade)
    }

    /// One track out of these, in the place, with the name and about as big as the one before.
    fn remake_from(&self, src: &Path, pieces: &[(f64, f64)], from: &[usize], (place, name, like): (usize, &str, &ParsedTrack)) -> Result<RemadeSound, String> {
        let mut sounds = TrackSound::open_all(src);
        let begin = pieces.first().map_or(0.0, |(from, _)| *from);
        let begin = (begin * f64::from(SOUND_RATE)) as usize;
        // Not just `any`: each one has to be at its place.
        if sounds.iter_mut().filter_map(|sound| sound.has_sound(begin).then_some(())).count() == 0 {
            return Err(NO_SOUND.into());
        }
        let sounds = self.match_tracks(sounds)?;
        // Every track may be turned off; then the new one is silent.
        let heard = |index: usize| from.contains(&index) && !self.is_muted(index) && self.volume(index) > 0.0;
        let missing = |index: &usize| heard(*index) && !sounds.iter().any(|(there, _)| there == index);
        if (0..self.separate.len()).any(|index| missing(&index)) {
            return Err(NO_SOUND.into());
        }
        let layers = sounds.into_iter().filter_map(|(index, sound)| {
            let volume = self.volume(index);
            heard(index).then(|| Layer::new(sound, volume, &self.muted_parts(index)))
        });
        let mut remade = RemadeSound::new(name.to_string(), layers.collect(), pieces);
        (remade.place, remade.bytes_per_sec) = (place, rate_like(like));
        Ok(remade)
    }

    /// Finds out which track each sound belongs to. A track that cannot be read is left
    /// out; going by position alone could then bring back a muted one.
    fn match_tracks(&self, sounds: Vec<TrackSound>) -> Result<Vec<(usize, TrackSound)>, String> {
        if sounds.len() == self.separate.len() {
            return Ok(sounds.into_iter().enumerate().collect());
        }
        let index_of = |name: &str| {
            let mut same =
                (0..self.separate.len()).filter(|i| self.separate[*i].handler_name == name);
            same.next().filter(|_| same.next().is_none())
        };
        sounds.into_iter().map(|sound| Ok((index_of(&sound.label).ok_or(NO_SOUND)?, sound))).collect()
    }
}

/// The encoder's rate that is closest to that of this track, and not below it.
/// A clip that was made small has to stay small.
fn rate_like(track: &ParsedTrack) -> u32 {
    let bytes: u64 = track.samples.iter().map(|s| u64::from(s.size)).sum();
    let secs = seconds(track.samples.iter().map(|s| u64::from(s.duration_ticks)).sum(), track.timescale);
    let rate = bytes as f64 / secs.max(0.001) * 0.97;
    [12_000, 16_000, 20_000].into_iter().find(|step| f64::from(*step) >= rate).unwrap_or(BEST_BYTES_PER_SEC)
}

/// A sound track whose packets are copied, some of them as silence.
pub(super) struct SoundCopy<'a> {
    /// Among the sounds of the new clip; the mix is first.
    pub place: usize,
    pub track: &'a ParsedTrack,
    pub packets: Vec<CopiedPacket>,
    /// Known if any packet is muted.
    pub silence: Option<Silence>,
}

pub(super) struct CopiedPacket {
    pub sample: MuxedSample,
    pub muted: bool,
}

impl<'a> SoundCopy<'a> {
    fn new(
        place: usize,
        track: &'a ParsedTrack,
        muted_parts: &[(f64, f64)],
        pieces: &[(f64, f64)],
        source_len: u64,
    ) -> Result<Self, String> {
        let packets = present_samples(&track.samples, source_len);
        let packets = choose_packets(&packets, track.timescale, muted_parts, pieces);
        let silence = if packets.iter().any(|p| p.muted) {
            Some(Silence::for_track(track).ok_or(NO_SILENCE)?)
        } else {
            None
        };
        Ok(SoundCopy { place, track, packets, silence })
    }
}

/// The packets that overlap the pieces. How many follows the running total of the pieces'
/// lengths: packets never fit a piece exactly, and over many cuts the differences would
/// add up until sound and picture are out of step.
fn choose_packets(
    packets: &[MuxedSample],
    timescale: u32,
    muted_parts: &[(f64, f64)],
    pieces: &[(f64, f64)],
) -> Vec<CopiedPacket> {
    let times = start_times(packets);
    let ticks = |secs: f64| (secs * f64::from(timescale)).round() as u64;
    let is_muted = |i: usize| {
        let (start, end) = (seconds(times[i], timescale), seconds(times[i + 1], timescale));
        muted_parts.iter().any(|(from, to)| start < *to && end > *from)
    };
    let mut chosen: Vec<CopiedPacket> = Vec::new();
    let mut written = 0;
    let mut total = 0.0;
    let mut next = 0;
    for &(from, to) in pieces {
        fill_gap(&mut chosen, &mut written, ticks(total), timescale);
        total += to - from;
        // The packet that is playing when the piece begins.
        let first = times.partition_point(|time| *time <= ticks(from)).saturating_sub(1);
        next = first.max(next);
        while next < packets.len() && times[next] < ticks(to) && written < ticks(total) {
            chosen.push(CopiedPacket { sample: packets[next].clone(), muted: is_muted(next) });
            written += u64::from(packets[next].duration_ticks);
            next += 1;
        }
    }
    chosen
}

/// If a piece had less sound than picture, its last packet lasts until the next piece.
fn fill_gap(chosen: &mut [CopiedPacket], written: &mut u64, due: u64, timescale: u32) {
    let gap = due.saturating_sub(*written);
    // Less than 10 ms is rounding.
    if gap <= u64::from(timescale) / 100 {
        return;
    }
    if let Some(last) = chosen.last_mut() {
        let gap = u32::try_from(gap).unwrap_or(u32::MAX);
        last.sample.duration_ticks = last.sample.duration_ticks.saturating_add(gap);
        *written = due;
    }
}

pub(super) enum Silence {
    Zeros,
    Packet(Vec<u8>),
}

impl Silence {
    /// `None` if there is no safe way to silence a packet of this track.
    fn for_track(track: &ParsedTrack) -> Option<Self> {
        match track.stsd_box.get(20..24)? {
            b"sowt" | b"twos" | b"lpcm" | b"in24" | b"in32" | b"fl32" | b"fl64" | b"ipcm" => {
                Some(Silence::Zeros)
            }
            b"mp4a" if is_plain_stereo_aac(&track.stsd_box) => {
                silent_aac_packet().map(Silence::Packet)
            }
            _ => None,
        }
    }
}

/// Our silent packet is AAC-LC in stereo. Inside any other kind of track it would be noise
/// or stop the player.
fn is_plain_stereo_aac(stsd: &[u8]) -> bool {
    let Some(asc) = aac_config(stsd) else { return false };
    let bits = u16::from_be_bytes([asc[0], asc[1]]);
    let (object_type, rate, channels) = (bits >> 11, bits >> 7 & 15, bits >> 3 & 15);
    object_type == 2 && rate != 15 && channels == 2
}

/// The first two bytes of the AAC configuration, from the descriptors in `esds`.
fn aac_config(stsd: &[u8]) -> Option<[u8; 2]> {
    // Header, version and count, then the entry's own header and its 28 bytes.
    let children = stsd.get(16 + 8 + 28..)?;
    let (_, esds) = boxes(children).find(|(tag, _)| tag == b"esds")?;
    let stream = descriptor(esds.get(4..)?, 3)?;
    // The id and flags; the flags announce optional fields that MP4 files do not have.
    let decoder = descriptor(stream.get(3..)?, 4)?;
    if *decoder.first()? != 0x40 {
        return None; // MP3 and others use the same box
    }
    descriptor(decoder.get(13..)?, 5)?.first_chunk().copied()
}

/// The contents of the descriptor at the start of `data`, if it has this tag.
fn descriptor(data: &[u8], tag: u8) -> Option<&[u8]> {
    let (found, mut rest) = data.split_first()?;
    if *found != tag {
        return None;
    }
    let mut len = 0;
    for _ in 0..4 {
        let (byte, behind) = rest.split_first()?;
        rest = behind;
        len = len << 7 | usize::from(byte & 0x7F);
        if byte & 0x80 == 0 {
            break;
        }
    }
    rest.get(..len)
}

#[cfg(test)]
mod unit {
    use super::*;
    use crate::remuxer::mp4_boxes::build_aac_stsd;

    fn samples(count: usize, ticks: u32, key_every: usize) -> Vec<MuxedSample> {
        (0..count)
            .map(|i| MuxedSample {
                offset: i as u64 * 10,
                size: 10,
                duration_ticks: ticks,
                cts_offset: 0,
                is_sync: i % key_every == 0,
            })
            .collect()
    }

    #[test]
    fn sound_stays_in_step_over_many_cuts() {
        let packets = samples(5000, 1024, 1);
        let pieces: Vec<_> = (0..100).map(|i| (f64::from(i), f64::from(i) + 0.333)).collect();
        let mut total = 0.0;
        for count in 1..=pieces.len() {
            total += 0.333 * 48_000.0;
            let chosen = choose_packets(&packets, 48_000, &[], &pieces[..count]);
            let difference = chosen.len() as f64 * 1024.0 - total;
            assert!((-1.0..=1024.0).contains(&difference), "{difference}");
        }
    }

    #[test]
    fn missing_sound_does_not_pull_later_sound_forward() {
        let mut packets = samples(20, 100, 1);
        packets[5].duration_ticks = 1000; // plays from 0.5 to 1.5 s
        let chosen = choose_packets(&packets, 1000, &[], &[(0.0, 0.2), (2.0, 2.2), (9.0, 9.5)]);
        assert_eq!(chosen.len(), 4);
        // Sound that ends inside a piece is stretched until the next piece.
        let mut chosen = choose_packets(&packets[..3], 1000, &[], &[(0.0, 1.0)]);
        fill_gap(&mut chosen, &mut 300, 1000, 1000);
        assert_eq!(chosen[2].sample.duration_ticks, 800);
    }

    #[test]
    fn muted_ranges_include_the_start_but_not_the_end() {
        let packets = samples(10, 100, 1);
        let chosen = choose_packets(&packets, 1000, &[(0.25, 0.5)], &[(0.0, 1.0)]);
        let muted: Vec<_> = (0..10).filter(|i| chosen[*i].muted).collect();
        assert_eq!(muted, [2, 3, 4]);
    }

    #[test]
    fn silence_only_for_what_is_known() {
        let kind = |asc: &[u8]| is_plain_stereo_aac(&build_aac_stsd(asc));
        assert!(kind(&[0x11, 0x90]));
        assert!(kind(&[0x12, 0x10])); // 44 100 Hz
        assert!(!kind(&[0x11, 0x88])); // mono
        assert!(!kind(&[0x2B, 0x11])); // HE-AAC
        assert!(kind(&[&[0x11, 0x90][..], &[0; 198]].concat()));
        let stsd = build_aac_stsd(&[0x11, 0x90]);
        for cut in 0..stsd.len() {
            assert!(!is_plain_stereo_aac(&stsd[..cut]));
        }
    }
}
