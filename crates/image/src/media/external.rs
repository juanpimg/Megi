//! Process-isolated decoding for the codecs YouTube actually serves.
//!
//! The in-tree decoders cover VP8 keyframes, WAV, FLAC and Ogg headers. YouTube DASH/WebM
//! uses VP9/AV1 video plus Opus/AAC audio, which are large codecs. This module asks the
//! system `ffmpeg`/`ffprobe` for RGBA frames and interleaved f32 PCM through pipes, keeping
//! the same `DecodedMedia` contract, the same anti-DoS limits and the same no-FFI/no-`unsafe`
//! policy. When `ffmpeg` is absent the caller gets a typed `UnsupportedCodec` and keeps the
//! existing placeholder behavior.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::RgbaImage;

use super::{
    AudioCodec, AudioTrack, DecodedMedia, MediaError, MediaFormat, MediaLimits, VideoCodec,
    VideoFrame,
};

/// Ceiling on any single decoded stream kept in memory, whatever its frame size.
pub const MAX_DECODED_BYTES: usize = 96 * 1024 * 1024;

/// Returns `true` when both `ffmpeg` and `ffprobe` are on `PATH`.
pub fn available() -> bool {
    program_on_path("ffmpeg") && program_on_path("ffprobe")
}

fn program_on_path(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path).any(|directory| directory.join(program).is_file())
    })
}

struct Probe {
    width: u32,
    height: u32,
    fps: f64,
    video_codec: Option<VideoCodec>,
    audio_codec: Option<AudioCodec>,
    sample_rate: u32,
    channels: u16,
}

/// Decodes `bytes` with the system ffmpeg/ffprobe pair.
pub(crate) fn decode_with_ffmpeg(
    bytes: &[u8],
    limits: &MediaLimits,
    format: MediaFormat,
) -> Result<DecodedMedia, MediaError> {
    if !available() {
        return Err(MediaError::UnsupportedCodec(
            "VP9/AV1/Opus/AAC decoder (`ffmpeg`) is not installed",
        ));
    }
    let paths = TempMedia::new(format)?;
    std::fs::write(&paths.input, bytes)
        .map_err(|_| MediaError::InvalidContainer("media temp file"))?;

    let probe = probe(&paths.input)?;
    if probe.width == 0 || probe.height == 0 {
        let Some(audio) = decode_audio(&paths.input, &probe, limits)? else {
            return Err(MediaError::UnsupportedCodec("media has no video stream"));
        };
        let duration_secs = audio.duration_secs;
        return Ok(DecodedMedia {
            format,
            duration_secs,
            video_codec: None,
            video_width: 0,
            video_height: 0,
            video_frames: Vec::new(),
            audio: Some(audio),
        });
    }
    if probe.width > limits.max_dimension || probe.height > limits.max_dimension {
        return Err(MediaError::LimitExceeded {
            what: "media dimensions",
            limit: u64::from(limits.max_dimension),
            actual: u64::from(probe.width.max(probe.height)),
        });
    }
    let frame_bytes = (probe.width as usize)
        .saturating_mul(probe.height as usize)
        .saturating_mul(4);
    if frame_bytes == 0 {
        return Err(MediaError::UnsupportedCodec(
            "media has a zero-sized video frame",
        ));
    }

    // WHATWG HTML §4.8.11.7 has no notion of "decode the whole file"; a page only ever shows a
    // handful of frames. Asking ffmpeg for every frame buffers the entire video in raw RGBA,
    // which is how a single `<video>` grew to gigabytes and OOM-killed the process.
    let max_frames = limits.max_video_frames.max(1);
    // A frame budget that scales with the frame size is not a budget: 4096×4096 × 64 frames is
    // 4 GiB. Keep an absolute ceiling and derive the frame count from it (#perf-audit).
    let frame_budget = frame_bytes
        .saturating_mul(max_frames)
        .min(MAX_DECODED_BYTES);
    let max_frames = (frame_budget / frame_bytes).max(1).min(max_frames);
    let raw = run_ffmpeg(
        &paths.input,
        &[
            "-map",
            "0:v:0",
            "-frames:v",
            &max_frames.to_string(),
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-",
        ],
        frame_budget,
    )?;
    let frame_count = raw.len() / frame_bytes;
    if frame_count == 0 {
        return Err(MediaError::Truncated("ffmpeg returned no video frames"));
    }
    let keep = frame_count.min(limits.max_video_frames);
    let mut video_frames = Vec::with_capacity(keep);
    let fps = if probe.fps.is_finite() && probe.fps > 0.0 {
        probe.fps
    } else {
        30.0
    };
    for index in 0..keep {
        let start = index * frame_bytes;
        let image = RgbaImage::new(
            probe.width,
            probe.height,
            raw[start..start + frame_bytes].to_vec(),
        )
        .map_err(|_| MediaError::InvalidContainer("ffmpeg RGBA frame"))?;
        video_frames.push(VideoFrame {
            pts_secs: index as f64 / fps,
            keyframe: true,
            image,
        });
    }

    let audio = decode_audio(&paths.input, &probe, limits)?;
    let duration_secs = audio
        .as_ref()
        .map(|track| track.duration_secs)
        .unwrap_or_else(|| keep as f64 / fps);
    Ok(DecodedMedia {
        format,
        duration_secs,
        video_codec: probe.video_codec,
        video_width: probe.width,
        video_height: probe.height,
        video_frames,
        audio,
    })
}

fn decode_audio(
    input: &Path,
    probe: &Probe,
    limits: &MediaLimits,
) -> Result<Option<AudioTrack>, MediaError> {
    let Some(codec) = probe.audio_codec else {
        return Ok(None);
    };
    let channels = probe.channels.max(1);
    let sample_rate = if probe.sample_rate == 0 {
        48_000
    } else {
        probe.sample_rate
    };
    let limit = limits
        .max_audio_samples
        .saturating_mul(usize::from(channels));
    let max_seconds = (limit as f64 / f64::from(sample_rate)).max(0.001);
    let seconds = format!("{max_seconds:.3}");
    let args = [
        "-map",
        "0:a:0",
        "-t",
        &seconds,
        "-f",
        "f32le",
        "-ac",
        &channels.to_string(),
        "-ar",
        &sample_rate.to_string(),
        "-",
    ];
    let raw = run_ffmpeg(input, &args, limit.saturating_mul(4))?;
    if raw.len() < 4 {
        return Ok(None);
    }
    let sample_count = raw.len() / 4;
    if sample_count > limit {
        return Err(MediaError::LimitExceeded {
            what: "media audio samples",
            limit: limit as u64,
            actual: sample_count as u64,
        });
    }
    let mut samples = Vec::with_capacity(sample_count);
    for chunk in raw.as_chunks::<4>().0 {
        samples.push(f32::from_le_bytes(*chunk));
    }
    let frames = sample_count / usize::from(channels);
    Ok(Some(AudioTrack {
        codec,
        sample_rate,
        channels,
        duration_secs: frames as f64 / f64::from(sample_rate),
        samples,
    }))
}

fn probe(input: &Path) -> Result<Probe, MediaError> {
    let input = input
        .to_str()
        .ok_or(MediaError::InvalidContainer("non-UTF-8 media path"))?;
    let video = run_text(
        "ffprobe",
        &[
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=codec_name,width,height,r_frame_rate",
            "-of",
            "csv=p=0",
            input,
        ],
    )?;
    let mut probe = Probe {
        width: 0,
        height: 0,
        fps: 30.0,
        video_codec: None,
        audio_codec: None,
        sample_rate: 0,
        channels: 0,
    };
    if let Some(line) = video.lines().next() {
        let fields: Vec<&str> = line.split(',').collect();
        if fields.len() >= 3 {
            probe.video_codec = video_codec(fields[0]);
            probe.width = fields[1].parse().unwrap_or(0);
            probe.height = fields[2].parse().unwrap_or(0);
            if let Some((num, den)) = fields.get(3).and_then(|value| value.split_once('/')) {
                let num: f64 = num.parse().unwrap_or(0.0);
                let den: f64 = den.parse().unwrap_or(0.0);
                if num > 0.0 && den > 0.0 {
                    probe.fps = num / den;
                }
            }
        }
    }
    if probe.width == 0 || probe.height == 0 {
        // Some containers only expose the stream through `-show_entries stream=...` without
        // CSV; try the JSON-free default output as a fallback.
        let text = run_text(
            "ffprobe",
            &[
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-show_entries",
                "stream=width,height",
                "-of",
                "default=noprint_wrappers=1",
                input,
            ],
        )?;
        for line in text.lines() {
            if let Some(value) = line.strip_prefix("width=") {
                probe.width = value.trim().parse().unwrap_or(0);
            } else if let Some(value) = line.strip_prefix("height=") {
                probe.height = value.trim().parse().unwrap_or(0);
            }
        }
    }
    let audio = run_text(
        "ffprobe",
        &[
            "-v",
            "error",
            "-select_streams",
            "a:0",
            "-show_entries",
            "stream=codec_name,sample_rate,channels",
            "-of",
            "csv=p=0",
            input,
        ],
    )?;
    if let Some(line) = audio.lines().next() {
        let fields: Vec<&str> = line.split(',').collect();
        if fields.len() >= 3 {
            probe.audio_codec = audio_codec(fields[0]);
            probe.sample_rate = fields[1].parse().unwrap_or(0);
            probe.channels = fields[2].parse().unwrap_or(0);
        }
    }
    Ok(probe)
}

fn video_codec(name: &str) -> Option<VideoCodec> {
    match name.trim() {
        "vp8" => Some(VideoCodec::Vp8),
        "vp9" => Some(VideoCodec::Vp9),
        "av1" => Some(VideoCodec::Av1),
        "h264" => Some(VideoCodec::H264),
        _ => None,
    }
}

fn audio_codec(name: &str) -> Option<AudioCodec> {
    match name.trim() {
        "opus" => Some(AudioCodec::Opus),
        "vorbis" => Some(AudioCodec::Vorbis),
        "aac" => Some(AudioCodec::Aac),
        "flac" => Some(AudioCodec::Flac),
        "pcm_s16le" | "pcm_f32le" | "pcm_f32be" => Some(AudioCodec::Pcm),
        _ => None,
    }
}

/// Runs ffmpeg and keeps at most `max_bytes` of its stdout.
///
/// `Command::output` reads to EOF into one `Vec`, so an unbounded decode is an unbounded
/// allocation: the caps in [`MediaLimits`] must reach the child, not just the caller.
fn run_ffmpeg(input: &Path, args: &[&str], max_bytes: usize) -> Result<Vec<u8>, MediaError> {
    use std::io::Read;

    let mut child = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(input)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| MediaError::UnsupportedCodec("ffmpeg could not be started"))?;
    let mut raw = Vec::new();
    let read = child
        .stdout
        .take()
        .map(|stdout| {
            stdout
                .take(max_bytes.saturating_add(1) as u64)
                .read_to_end(&mut raw)
        })
        .transpose()
        .map_err(|_| MediaError::Truncated("ffmpeg pipe"))?
        .unwrap_or(0);
    if read > max_bytes {
        let _ = child.kill();
        let _ = child.wait();
        return Err(MediaError::LimitExceeded {
            what: "media decode bytes",
            limit: max_bytes as u64,
            actual: read as u64,
        });
    }
    let status = child
        .wait()
        .map_err(|_| MediaError::UnsupportedCodec("ffmpeg did not finish"))?;
    if !status.success() {
        return Err(MediaError::UnsupportedCodec(
            "ffmpeg rejected the media stream",
        ));
    }
    Ok(raw)
}

fn run_text(program: &str, args: &[&str]) -> Result<String, MediaError> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|_| MediaError::UnsupportedCodec("ffprobe could not be started"))?;
    if !output.status.success() {
        return Err(MediaError::UnsupportedCodec(
            "ffprobe rejected the media stream",
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

struct TempMedia {
    input: PathBuf,
}

impl TempMedia {
    fn new(format: MediaFormat) -> Result<Self, MediaError> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let extension = match format {
            MediaFormat::WebM => "webm",
            MediaFormat::Mp4 => "mp4",
            _ => "bin",
        };
        let unique = format!(
            "{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        Ok(Self {
            input: std::env::temp_dir().join(format!("megi-media-{unique}.{extension}")),
        })
    }
}

impl Drop for TempMedia {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.input);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_audio_only_mp4_via_ffmpeg_succeeds_without_video_stream() {
        if !available() {
            return;
        }
        let temp = TempMedia::new(MediaFormat::Mp4).expect("temp");
        let produced = Command::new("ffmpeg")
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=0.25",
                "-c:a",
                "aac",
                "-f",
                "mp4",
            ])
            .arg(&temp.input)
            .output()
            .expect("ffmpeg sine");
        assert!(
            produced.status.success(),
            "ffmpeg failed: {}",
            String::from_utf8_lossy(&produced.stderr)
        );
        let bytes = std::fs::read(&temp.input).expect("read");
        let decoded = decode_with_ffmpeg(&bytes, &MediaLimits::default(), MediaFormat::Mp4)
            .expect("audio-only MP4 must decode");
        assert!(decoded.video_frames.is_empty());
        let audio = decoded.audio.expect("audio track");
        assert!(!audio.samples.is_empty());
        assert!(decoded.duration_secs > 0.1);
    }
}
