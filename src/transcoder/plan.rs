//! Decides how a clip is compressed: picture size, frame rate and bitrate for
//! a size limit. Pure arithmetic, no files, cheap enough to run every UI frame.

use super::{KEEP, CompressCodec, CompressOptions, CompressPreview, CompressSource};
use crate::remuxer::{mp4_stream::index_bytes, AAC_FRAME};

/// Share of the limit a result aims for.
pub(super) const AIM: f64 = 0.972;
/// A result above this share of the limit is too big. The rest is a margin
/// for sites that count differently.
pub(super) const CEILING: f64 = 0.985;
/// A result below this share of what was aimed for is worth a second try.
const FLOOR: f64 = 0.965;

/// Picture heights (the short side of vertical clips) tried when the size is automatic.
const HEIGHTS: [u32; 8] = [2160, 1440, 1080, 900, 720, 540, 480, 360];
/// Frame rates tried when the rate is automatic.
const RATES: [u32; 5] = [120, 60, 30, 24, 15];
const MIN_VIDEO_BPS: f64 = 60_000.0;
/// What scores 95 of 100 (VMAF) in 1080p, measured on Valorant and League: the
/// constant quality and the bitrate it takes, at 30 and at 60 frames a second.
const AV1_KEEPS: [(f64, f64); 2] = [(45.0, 1.8e6), (36.0, 4.5e6)];
const H264_KEEPS: [(f64, f64); 2] = [(27.0, 3.0e6), (22.0, 5.8e6)];
const QUICK_KEEPS: [(f64, f64); 2] = [(23.0, 5.3e6), (23.0, 8.0e6)];

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Plan {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub video_bps: u32,
    /// Constant quality instead of a bitrate, which is only an estimate then.
    pub crf: Option<u8>,
    /// 0 for a clip without sound.
    pub audio_bps: u32,
    /// Size the whole file should get.
    pub aim: f64,
    pub quality: f32,
}

pub(super) fn limit_bytes(max_mb: u32) -> u64 {
    u64::from(max_mb.max(1)) * 1_048_576
}

/// How close the result looks to the original, 0..1.
///
/// `need` is the bitrate at which a fast game clip looks clean: bigger
/// pictures need fewer bits per pixel, and extra frames cost less than the
/// first ones because they resemble each other. The numbers come from the
/// `compress_quality` check: 1080p60 stays closest to the original down to
/// about 2 Mbit/s in HEVC, 720p60 to about 1.
fn quality(codec: CompressCodec, s: &CompressSource, w: u32, h: u32, fps: u32, bps: f64) -> f64 {
    let need = need(codec, w, h, fps);
    let clean = 1.0 - (-1.9 * bps / need).exp();
    let sharp = (f64::from(w.min(h)) / f64::from(s.width.min(s.height).clamp(1, 1440))).min(1.0).powf(0.4);
    // Above 60 fps the difference is small; below 30 it is ugly.
    let smooth = (f64::from(fps.min(60)) / f64::from(s.fps.clamp(1, 60))).min(1.0).powf(0.3)
        * (f64::from(fps) / f64::from(s.fps.max(1))).min(1.0).powf(0.03);
    (clean * sharp * smooth).clamp(0.0, 1.0)
}

/// The bitrate at which a fast game clip looks clean.
fn need(codec: CompressCodec, w: u32, h: u32, fps: u32) -> f64 {
    let full = match codec {
        CompressCodec::H264 => 3.2e6,
        CompressCodec::Av1 => 1.5e6,
        _ => 2.2e6,
    };
    let pixels = f64::from(w) * f64::from(h) / (1920.0 * 1080.0);
    full * pixels.powf(0.6) * (f64::from(fps) / 60.0).powf(0.6)
}

/// Somebody who picks a smaller picture or frame rate wants a smaller file: it
/// gets the same share of what it needs as the full one would. Only where that
/// would look bad it may use up to the whole limit.
fn lighter(codec: CompressCodec, s: &CompressSource, o: &CompressOptions, (w, h): (u32, u32), fps: u32, bps: f64) -> f64 {
    // What was not picked counts as it is in the clip.
    let rate = if o.fps > 0 { fps } else { s.fps };
    let (pw, ph) = if o.height > 0 { (w, h) } else { scaled(s, 0, codec) };
    let (full_w, full_h) = scaled(s, 0, codec);
    let share = need(codec, pw, ph, rate) / need(codec, full_w, full_h, s.fps);
    let good = need(codec, w, h, fps) * 1.8;
    (bps * share).max(good).min(bps)
}

/// Size for a height (a vertical clip goes by its short side), keeping the shape; both even, never larger than the
/// clip or than what encoders take.
fn scaled(s: &CompressSource, h: u32, codec: CompressCodec) -> (u32, u32) {
    let (sw, sh) = (f64::from(s.width.max(16)), f64::from(s.height.max(16)));
    let max = if codec == CompressCodec::H264 { 4096.0 } else { 8192.0 };
    let short = sw.min(sh);
    let want = if h == 0 { short } else { f64::from(h).min(short) };
    let k = (want / short).min(max / sw).min(max / sh);
    let even = |v: f64| ((v / 2.0).round() as u32 * 2).max(16);
    if k >= 1.0 {
        return ((sw as u32 & !1).max(16), (sh as u32 & !1).max(16));
    }
    (even(sw * k), even(sh * k))
}

/// AV1 leaves more for the sound: the picture hardly misses it.
fn audio_bps(codec: CompressCodec, total_bps: f64) -> u32 {
    match total_bps {
        t if codec == CompressCodec::Av1 && t >= 2.0e6 => 192_000,
        t if codec == CompressCodec::Av1 && t >= 1.0e6 => 160_000,
        t if t >= 2.5e6 => 192_000,
        t if t >= 1.2e6 => 128_000,
        _ => 96_000,
    }
}

/// Bytes of the file that are not video.
fn other_bytes(secs: f64, fps: u32, audio_bps: u32) -> f64 {
    let packets = if audio_bps > 0 { secs * 48_000.0 / AAC_FRAME as f64 } else { 0.0 };
    index_bytes((secs * f64::from(fps)) as u64, packets as u64) as f64 + f64::from(audio_bps) * secs / 8.0
}

pub(super) fn make(s: CompressSource, o: CompressOptions, has_audio: bool) -> Plan {
    make_to_share(s, o, has_audio, limit_bytes(o.max_mb) as f64)
}

/// The same for a limit in bytes, for when something else needs a part of it.
pub(super) fn make_within(s: CompressSource, o: CompressOptions, has_audio: bool, limit: f64) -> Plan {
    let codec = if o.codec == CompressCodec::Auto { CompressCodec::Hevc } else { o.codec };
    let secs = f64::from(s.secs.max(0.3));
    // Never above the clip's own size: that adds bytes, not detail.
    let own = match s.bytes {
        0 => f64::MAX,
        b => b as f64 * (secs / f64::from(s.full_secs.max(0.3))).min(1.0),
    };
    let aim = (limit * AIM).min(own);
    let audio = if has_audio { audio_bps(codec, aim * 8.0 / secs) } else { 0 };

    let src_fps = s.fps.clamp(1, 480);
    let auto = |own: u32, steps: &[u32], chosen: u32| {
        if chosen > 0 { vec![chosen.min(own)] } else { std::iter::once(own).chain(steps.iter().copied().filter(|&v| v < own)).collect() }
    };
    let heights = auto(s.width.min(s.height).max(16), &HEIGHTS, o.height);
    let rates = auto(src_fps, &RATES, o.fps);
    let mut best: Option<Plan> = None;
    for &h in &heights {
        let (width, height) = scaled(&s, h, codec);
        for &fps in &rates {
            let other = other_bytes(secs, fps, audio);
            let most = ((aim - other) * 8.0 / secs).max(MIN_VIDEO_BPS);
            let video = lighter(codec, &s, &o, (width, height), fps, most);
            let aim = if video < most { video * secs / 8.0 + other } else { aim };
            let q = quality(codec, &s, width, height, fps, video) as f32;
            if best.is_none_or(|b| q > b.quality) {
                best = Some(Plan { width, height, fps, video_bps: video as u32, crf: None, audio_bps: audio, aim, quality: q });
            }
        }
    }
    best.expect("at least one size and rate")
}

/// For a clip that takes the place of the recorded one: its picture stays as
/// large as it was set. When the limit is too tight for it the frame rate goes
/// down, to 30 at the least, and after that the file may be bigger than the
/// limit. Returns the limit that counts.
pub(super) fn make_full_size(s: CompressSource, o: CompressOptions, has_audio: bool, limit: f64) -> (Plan, f64) {
    let codec = if o.codec == CompressCodec::Auto { CompressCodec::Hevc } else { o.codec };
    let (width, height) = scaled(&s, 0, codec);
    let plan = |fps, limit| make_within(s, CompressOptions { height: width.min(height), fps, ..o }, has_audio, limit);
    let own = s.fps.clamp(1, 480);
    let lowest = own.min(30);
    for fps in [own, 60, 30].into_iter().filter(|fps| *fps <= own) {
        let plan = plan(fps, limit);
        if f64::from(plan.video_bps) >= need(codec, width, height, fps) {
            return (plan, limit);
        }
    }
    let secs = f64::from(s.secs.max(0.3));
    let sound = if has_audio { audio_bps(codec, f64::MAX) } else { 0 };
    let bytes = need(codec, width, height, lowest) * secs / 8.0 + other_bytes(secs, lowest, sound);
    let limit = limit.max(bytes / AIM);
    (plan(lowest, limit), limit)
}

/// For a copy that has to fit the limit. Its picture stays as large as it is, and
/// the frame rate goes down to 30 before anything else, unless one of them was
/// picked. Only where even that would be a blur the picture gets smaller, step by step.
pub(super) fn make_to_share(s: CompressSource, o: CompressOptions, has_audio: bool, limit: f64) -> Plan {
    /// Of what a clean picture needs.
    const BLUR: f64 = 0.4;
    if o.height > 0 || o.fps > 0 {
        return make_within(s, o, has_audio, limit);
    }
    let codec = if o.codec == CompressCodec::Auto { CompressCodec::Hevc } else { o.codec };
    let (width, height) = scaled(&s, 0, codec);
    let own = s.fps.clamp(1, 480);
    let try_at = |h: u32, fps| {
        let plan = make_within(s, CompressOptions { height: h, fps, ..o }, has_audio, limit);
        (plan, f64::from(plan.video_bps) / need(codec, plan.width, plan.height, fps))
    };
    let short = width.min(height);
    for fps in [own, 60].into_iter().filter(|fps| *fps <= own) {
        let (plan, share) = try_at(short, fps);
        if share >= 1.0 {
            return plan;
        }
    }
    let heights = std::iter::once(short).chain(HEIGHTS.into_iter().filter(|h| *h < short));
    let mut plans = heights.map(|h| try_at(h, own.min(30)));
    plans.find(|(_, share)| *share >= BLUR).map_or_else(|| make_within(s, o, has_audio, limit), |(plan, _)| plan)
}

/// The smallest copy that still looks like the original: its size and frame rate,
/// and a constant quality. `careful`: made by the encoders on the processor.
pub(super) fn make_kept(s: CompressSource, o: CompressOptions, has_audio: bool, careful: bool) -> Plan {
    let secs = f64::from(s.secs.max(0.3));
    let (width, height) = scaled(&s, o.height, o.codec);
    let fps = if o.fps > 0 { o.fps.min(s.fps) } else { s.fps }.clamp(1, 480);
    // A little less where the pixels are too small to see them one by one.
    let fine = width.min(height) > 1080;
    let ([(crf_30, bps_30), (crf_60, bps_60)], less) = match (o.codec, careful) {
        (CompressCodec::Av1, true) => (AV1_KEEPS, 3.0),
        (_, true) => (H264_KEEPS, 2.0),
        _ => (QUICK_KEEPS, 2.0),
    };
    let doubled = (f64::from(fps) / 30.0).log2();
    let crf = crf_30 + (crf_60 - crf_30) * doubled.clamp(0.0, 1.0) + if fine { less } else { 0.0 };
    let audio_bps = if has_audio { 192_000 } else { 0 };
    let other = other_bytes(secs, fps, audio_bps);
    let pixels = f64::from(width) * f64::from(height) / (1920.0 * 1080.0);
    let guess = bps_30 * (bps_60 / bps_30).powf(doubled) * pixels.powf(0.75);
    let own = match s.bytes {
        0 => f64::MAX,
        b => b as f64 * (secs / f64::from(s.full_secs.max(0.3))).min(1.0),
    };
    let video = guess.min(((own - other) * 8.0 / secs).max(MIN_VIDEO_BPS));
    Plan { width, height, fps, video_bps: video as u32, crf: Some(crf.round() as u8), audio_bps, aim: video * secs / 8.0 + other, quality: 1.0 }
}

/// Whether a clip has hardly more bytes than [`make_full_size`] would give it,
/// so that compressing it again would only cost quality.
pub fn is_lean(s: CompressSource) -> bool {
    let secs = f64::from(s.secs.max(0.3));
    // Up to three sounds, and an encoder never hits the size exactly.
    let sounds = other_bytes(secs, s.fps, 3 * audio_bps(CompressCodec::H264, f64::MAX));
    let video = need(CompressCodec::H264, s.width, s.height, s.fps) * secs / 8.0;
    s.fps <= 30 && s.bytes as f64 <= (video + sounds) * 1.1
}

/// The video bitrate for another try after a result of `size` bytes, or
/// `None` when the result is good (or cannot get any better).
pub(super) fn corrected(p: &Plan, size: f64, limit: f64) -> Option<u32> {
    let too_big = size > limit * CEILING;
    if !too_big && size >= p.aim * FLOOR {
        return None;
    }
    // Sound and index stay the same; only the video can change. Two percent
    // less when shrinking, so that the next result surely fits.
    let aim = if too_big { p.aim.min(limit * AIM) * 0.99 } else { p.aim };
    let old = f64::from(p.video_bps);
    let video_now = size * old / (old + f64::from(p.audio_bps));
    let bps = old * ((aim - (size - video_now)) / video_now).clamp(0.2, 2.0);
    let bps = bps.max(MIN_VIDEO_BPS / 2.0) as u32;
    (bps != p.video_bps).then_some(bps)
}

/// Half as many pixels in the same shape, as long as one can still see something.
pub(super) fn smaller(width: u32, height: u32) -> (u32, u32) {
    let k = (180.0 / f64::from(width.min(height))).clamp(std::f64::consts::FRAC_1_SQRT_2, 1.0);
    let even = |v: u32| (f64::from(v) * k / 2.0).round() as u32 * 2;
    (even(width), even(height))
}

/// What [`super::compress`] will make of a clip. Pure and cheap.
pub fn preview_compress(clip: CompressSource, o: CompressOptions) -> CompressPreview {
    preview_with(clip, o, crate::capture::plays_hevc())
}

fn preview_with(clip: CompressSource, o: CompressOptions, plays_hevc: bool) -> CompressPreview {
    let o = CompressOptions { codec: o.codec.chosen(plays_hevc), ..o };
    let p = if o.max_mb == KEEP { make_kept(clip, o, true, crate::codecs::there()) } else { make(clip, o, true) };
    let secs = f64::from(clip.secs.max(0.3));
    let bytes = f64::from(p.video_bps) * secs / 8.0 + other_bytes(secs, p.fps, p.audio_bps);
    CompressPreview {
        width: p.width,
        height: p.height,
        fps: p.fps,
        mb: bytes / 1_048_576.0,
        hevc: o.codec == CompressCodec::Hevc,
        quality: p.quality,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preview(clip: CompressSource, o: CompressOptions) -> CompressPreview {
        preview_with(clip, o, true)
    }

    fn clip(width: u32, height: u32, fps: u32, secs: f32, mbps: f64) -> CompressSource {
        CompressSource {
            width,
            height,
            fps,
            secs,
            full_secs: secs,
            bytes: (mbps * 125_000.0 * f64::from(secs)) as u64,
        }
    }

    fn auto(max_mb: u32) -> CompressOptions {
        CompressOptions { max_mb, height: 0, fps: 0, codec: CompressCodec::Auto }
    }

    #[test]
    fn thirty_seconds_for_discord_stay_full_hd_60() {
        for secs in [15.0, 29.0, 30.0] {
            let p = make(clip(1920, 1080, 60, secs, 20.0), auto(20), true);
            assert_eq!((p.width, p.height, p.fps), (1920, 1080, 60), "{secs} s");
        }
    }

    #[test]
    fn a_clip_that_stays_keeps_its_picture() {
        let h264 = CompressOptions { codec: CompressCodec::H264, ..auto(20) };
        let limit = limit_bytes(20) as f64;
        for (w, h) in [(1920, 1080), (2560, 1440), (3840, 2160), (1080, 1920)] {
            for secs in [10.0, 30.0, 60.0, 120.0, 600.0] {
                let (p, allowed) = make_full_size(clip(w, h, 60, secs, 60.0), h264, true, limit);
                assert_eq!((p.width, p.height), (w, h), "{secs} s");
                assert!(p.fps == 60 || p.fps == 30, "{p:?}");
                assert!(f64::from(p.video_bps) >= need(CompressCodec::H264, w, h, p.fps) * 0.99, "a blur: {p:?}");
                assert!(allowed >= limit && (p.fps == 30 || allowed == limit), "{p:?}");
            }
        }
        let full_hd = |secs| make_full_size(clip(1920, 1080, 60, secs, 20.0), h264, true, limit);
        assert_eq!(full_hd(30.0).0.fps, 60);
        let (minute, allowed) = full_hd(60.0);
        assert_eq!((minute.fps, allowed == limit), (30, true), "a minute still fits Discord");
        assert!((30.0..40.0).contains(&(full_hd(120.0).1 / 1_048_576.0)), "two minutes");
    }

    #[test]
    fn two_minutes_for_discord_look_good_in_av1() {
        let p = make_to_share(clip(1920, 1080, 60, 120.0, 20.0), CompressOptions { codec: CompressCodec::Av1, ..auto(20) }, true, limit_bytes(20) as f64);
        assert_eq!((p.height, p.fps, p.audio_bps), (1080, 30, 160_000));
        assert!(p.quality > 0.7, "{p:?}");
    }

    #[test]
    fn keeping_the_quality_keeps_size_and_rate() {
        let c = clip(1920, 1080, 60, 120.0, 23.0);
        let kept = |codec, c| make_kept(c, CompressOptions { codec, ..auto(KEEP) }, true, true);
        let (av1, h264) = (kept(CompressCodec::Av1, c), kept(CompressCodec::H264, c));
        assert_eq!((av1.width, av1.height, av1.fps, av1.crf), (1920, 1080, 60, Some(36)));
        assert_eq!(kept(CompressCodec::Av1, clip(1920, 1080, 30, 120.0, 23.0)).crf, Some(45));
        assert!(av1.aim < h264.aim && h264.aim < c.bytes as f64);
        // From 1440p on a little less is not seen.
        assert!(kept(CompressCodec::Av1, clip(2560, 1440, 60, 60.0, 40.0)).crf > av1.crf);
        // A small clip does not grow.
        assert!(kept(CompressCodec::Av1, clip(1920, 1080, 60, 60.0, 1.0)).aim <= 1.02 * 7.5e6);
    }

    #[test]
    fn a_copy_keeps_its_picture_until_it_would_be_a_blur() {
        let plan = |h, secs, mb| {
            let source = clip(h * 16 / 9, h, 60, secs, 60.0);
            let p = make(source, CompressOptions { codec: CompressCodec::H264, ..auto(mb) }, true);
            (p.height, p.fps)
        };
        assert_eq!(plan(1080, 30.0, 20), (1080, 60));
        for secs in [60.0, 90.0, 120.0] {
            assert_eq!(plan(1080, secs, 20), (1080, 30), "{secs} s");
        }
        assert_eq!(plan(1080, 60.0, 10), (1080, 30));
        assert_eq!(plan(2160, 60.0, 50), (2160, 30));
        assert_eq!(plan(1440, 75.0, 10), (1080, 30), "the next size, not a tiny one");
        assert!(plan(1080, 900.0, 20).0 < 720, "a quarter of an hour");
    }

    #[test]
    fn a_compressed_clip_is_not_compressed_again() {
        let limit = limit_bytes(20) as f64;
        let long = clip(1920, 1080, 60, 120.0, 20.0);
        assert!(!is_lean(long));
        let (p, allowed) = make_full_size(long, CompressOptions { codec: CompressCodec::H264, ..auto(20) }, true, limit);
        assert!(is_lean(CompressSource { fps: p.fps, bytes: allowed as u64, ..long }));
    }

    #[test]
    fn pictures_get_smaller_down_to_a_point() {
        assert_eq!(smaller(1920, 1080), (1358, 764));
        assert_eq!(smaller(360, 200), (324, 180));
        assert_eq!(smaller(320, 180), (320, 180));
        assert_eq!(smaller(100, 160), (100, 160));
    }

    #[test]
    fn long_clips_step_down_bit_by_bit() {
        let mut last = f64::MAX;
        for secs in [30.0, 60.0, 120.0, 240.0, 480.0, 900.0, 1800.0] {
            let p = make(clip(1920, 1080, 60, secs, 20.0), auto(20), true);
            let load = f64::from(p.height) * f64::from(p.height) * f64::from(p.fps);
            assert!(load <= last, "{secs} s: {p:?}");
            assert!(p.height >= 360 && p.fps >= 15);
            last = load;
        }
        let p = make(clip(1920, 1080, 60, 600.0, 20.0), auto(20), true);
        assert!(p.height < 720, "{p:?}");
    }

    #[test]
    fn plans_fit_the_limit() {
        for mb in [8, 10, 20, 50, 500] {
            for secs in [3.0, 30.0, 300.0] {
                let c = clip(2560, 1440, 120, secs, 40.0);
                let v = preview(c, auto(mb));
                assert!(v.mb <= f64::from(mb) * CEILING, "{mb} MB {secs} s: {}", v.mb);
            }
        }
    }

    #[test]
    fn small_clips_do_not_grow() {
        let c = clip(1920, 1080, 60, 2.0, 0.8);
        for codec in [CompressCodec::Auto, CompressCodec::H264, CompressCodec::Av1] {
            let v = preview(c, CompressOptions { codec, ..auto(100) });
            assert!(v.mb * 1_048_576.0 <= c.bytes as f64 * 1.01, "{codec:?}: {} MB", v.mb);
        }
    }

    #[test]
    fn choices_are_kept_and_never_scale_up() {
        let c = clip(1920, 1080, 60, 30.0, 20.0);
        let p = make(c, CompressOptions { height: 720, fps: 30, ..auto(20) }, true);
        assert_eq!((p.width, p.height, p.fps), (1280, 720, 30));
        let p = make(c, CompressOptions { height: 2160, fps: 144, ..auto(20) }, true);
        assert_eq!((p.width, p.height, p.fps), (1920, 1080, 60));
        // 4:3, upright and ultra wide keep their shape and even sizes.
        for (w, h) in [(1440, 1080), (1080, 1920), (3440, 1440), (5120, 1440), (1366, 768)] {
            let p = make(clip(w, h, 60, 30.0, 20.0), CompressOptions {
                height: 720,
                codec: CompressCodec::H264,
                ..auto(20)
            }, true);
            assert_eq!((p.width % 2, p.height % 2), (0, 0));
            let (a, b) = (f64::from(w) / f64::from(h), f64::from(p.width) / f64::from(p.height));
            assert!((a / b - 1.0).abs() < 0.01, "{w}x{h} -> {}x{}", p.width, p.height);
            assert!(p.width <= 4096);
        }
    }

    #[test]
    fn a_smaller_picture_or_rate_makes_a_smaller_file() {
        let c = clip(1920, 1080, 60, 30.0, 33.0);
        let mb = |max_mb, height, fps| preview(c, CompressOptions { height, fps, ..auto(max_mb) }).mb;
        for limit in [20, 50, 100] {
            assert!((mb(limit, 1080, 60) - mb(limit, 0, 0)).abs() < 0.01, "the clip's own size and rate change nothing");
            assert!(mb(limit, 720, 0) < mb(limit, 1080, 0) * 0.75, "{limit}");
            assert!(mb(limit, 480, 0) < mb(limit, 720, 0) * 0.9, "{limit}");
            assert!(mb(limit, 0, 30) < mb(limit, 0, 60) * 0.8, "{limit}");
            assert!(mb(limit, 720, 30) < mb(limit, 720, 0), "{limit}");
        }
    }

    #[test]
    fn tight_limits_are_used_up() {
        let c = clip(1920, 1080, 60, 300.0, 20.0);
        let v = preview(c, CompressOptions { height: 720, ..auto(20) });
        assert!(v.mb > 19.0, "{}", v.mb);
    }

    #[test]
    fn vertical_clips_are_treated_like_wide_ones() {
        let (wide, tall) = (clip(1920, 1080, 60, 30.0, 20.0), clip(1080, 1920, 60, 30.0, 20.0));
        for o in [auto(20), auto(3), CompressOptions { height: 720, ..auto(20) }] {
            let (a, b) = (make(wide, o, true), make(tall, o, true));
            assert_eq!((a.width, a.height, a.fps), (b.height, b.width, b.fps));
        }
    }

    #[test]
    fn h264_needs_more_bits_for_the_same_look() {
        let c = clip(1920, 1080, 60, 60.0, 20.0);
        let hevc = preview(c, auto(20));
        let h264 = preview(c, CompressOptions { codec: CompressCodec::H264, ..auto(20) });
        assert!(hevc.quality > h264.quality);
        assert!(hevc.hevc && !h264.hevc);
        assert!(!preview_with(c, auto(20), false).hevc, "Windows can't play it here");
    }

    #[test]
    fn a_miss_is_corrected_by_the_measured_ratio() {
        let limit = limit_bytes(20) as f64;
        let p = make(clip(1920, 1080, 60, 30.0, 20.0), auto(20), true);
        assert_eq!(corrected(&p, limit * 0.97, limit), None);
        for size in [limit * 1.12, limit * 0.80, limit * 0.99] {
            let bps = corrected(&p, size, limit).expect("another try");
            // The encoder misses by the same factor again.
            let video = size * f64::from(p.video_bps) / f64::from(p.video_bps + p.audio_bps);
            let next = size - video + video * f64::from(bps) / f64::from(p.video_bps);
            assert!(next <= limit * CEILING && next >= limit * 0.95, "{size} -> {}", next / limit);
        }
    }

    #[test]
    fn a_clip_held_at_its_own_size_is_not_grown() {
        let limit = limit_bytes(100) as f64;
        let c = clip(1920, 1080, 60, 30.0, 10.0);
        let p = make(c, auto(100), true);
        assert!(p.aim <= c.bytes as f64);
        assert_eq!(corrected(&p, p.aim, limit), None);
    }
}
