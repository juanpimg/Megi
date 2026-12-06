//! Bounded real-time streaming decoder backed by process-isolated `ffmpeg`.
//!
//! Decodes progressive or adaptive video and audio sources frame-by-frame into
//! bounded channels so multi-minute YouTube streams stay within a tight memory
//! footprint and seeking restarts instantaneously via `ffmpeg -ss`.

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use super::MediaError;
use super::external;

const AUDIO_SAMPLE_RATE: u32 = 48_000;
const AUDIO_CHANNELS: u16 = 2;
const AUDIO_CHUNK_FRAMES: usize = 2048;
const VIDEO_QUEUE_CAPACITY: usize = 12;
const AUDIO_QUEUE_CAPACITY: usize = 32;

/// Configuration for a real-time [`StreamMediaSession`].
#[derive(Clone, Debug, PartialEq)]
pub struct StreamMediaConfig {
    /// HTTP(S) URL or local file path for the video stream.
    pub video_source: String,
    /// Optional separate HTTP(S) URL or file path for adaptive audio (e.g. YouTube itag 251/140).
    pub audio_source: Option<String>,
    /// Seek offset in seconds from which decoding begins.
    pub start_secs: f64,
    /// Target scaled frame width in pixels (clamped to even values in `16..=1920`).
    pub target_width: u32,
    /// Target scaled frame height in pixels (clamped to even values in `16..=1080`).
    pub target_height: u32,
    /// Target output frame rate in frames per second (`1.0..=60.0`).
    pub fps: f64,
    /// Optional HTTP `User-Agent` passed to `ffmpeg` for remote HTTPS sources.
    pub user_agent: Option<String>,
}

/// Single streamed RGBA8 video frame produced by [`StreamMediaSession`].
#[derive(Clone, Debug, PartialEq)]
pub struct StreamVideoFrame {
    /// Presentation timestamp in seconds from the start of the stream.
    pub pts_secs: f64,
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// Tightly packed RGBA8 pixel data (`width * height * 4` bytes).
    pub rgba: Vec<u8>,
}

/// Single streamed interleaved `f32` PCM chunk produced by [`StreamMediaSession`].
#[derive(Clone, Debug, PartialEq)]
pub struct StreamAudioChunk {
    /// Start timestamp in seconds from the start of the stream.
    pub pts_secs: f64,
    /// Sample rate in Hz (always 48,000 Hz stereo for consistent sink playback).
    pub sample_rate: u32,
    /// Interleaved channel count (`2`).
    pub channels: u16,
    /// Interleaved normalized `f32` PCM samples.
    pub samples: Vec<f32>,
}

/// Bounded dual-process (`ffmpeg` video + audio) real-time media streaming session.
pub struct StreamMediaSession {
    stop_flag: Arc<AtomicBool>,
    video_eof: Arc<AtomicBool>,
    video_rx: Option<Receiver<StreamVideoFrame>>,
    audio_rx: Option<Receiver<StreamAudioChunk>>,
    audio_peek: Option<StreamAudioChunk>,
    video_thread: Option<JoinHandle<()>>,
    audio_thread: Option<JoinHandle<()>>,
}

impl StreamMediaSession {
    /// Starts background `ffmpeg` video and audio decoder processes for `config`.
    ///
    /// # Errors
    /// Returns [`MediaError::UnsupportedCodec`] if `ffmpeg`/`ffprobe` is not available
    /// on `PATH`, or [`MediaError::InvalidContainer`] if `video_source` is empty or the
    /// background threads cannot be spawned.
    pub fn start(config: StreamMediaConfig) -> Result<Self, MediaError> {
        if !external::available() {
            return Err(MediaError::UnsupportedCodec(
                "streaming video playback requires `ffmpeg` and `ffprobe` on PATH",
            ));
        }
        if config.video_source.trim().is_empty() {
            return Err(MediaError::InvalidContainer("empty streaming video source"));
        }

        let width = even_clamped(config.target_width, 16, 1920);
        let height = even_clamped(config.target_height, 16, 1080);
        let fps = if config.fps.is_finite() {
            config.fps.clamp(1.0, 60.0)
        } else {
            25.0
        };
        let start_secs = if config.start_secs.is_finite() {
            config.start_secs.max(0.0)
        } else {
            0.0
        };

        let stop_flag = Arc::new(AtomicBool::new(false));
        let video_eof = Arc::new(AtomicBool::new(false));

        let (video_tx, video_rx) = mpsc::sync_channel::<StreamVideoFrame>(VIDEO_QUEUE_CAPACITY);
        let (audio_tx, audio_rx) = mpsc::sync_channel::<StreamAudioChunk>(AUDIO_QUEUE_CAPACITY);

        let v_stop = Arc::clone(&stop_flag);
        let v_eof = Arc::clone(&video_eof);
        let v_src = config.video_source.clone();
        let v_ua = config.user_agent.clone();
        let video_thread = thread::Builder::new()
            .name("megi-stream-video".to_owned())
            .spawn(move || {
                run_video_worker(
                    &v_src,
                    v_ua.as_deref(),
                    start_secs,
                    width,
                    height,
                    fps,
                    &v_stop,
                    &v_eof,
                    &video_tx,
                );
            })
            .map_err(|_| MediaError::InvalidContainer("failed to spawn video stream worker"))?;

        let a_stop = Arc::clone(&stop_flag);
        let a_src = config.audio_source.unwrap_or(config.video_source);
        let a_ua = config.user_agent;
        let audio_thread = thread::Builder::new()
            .name("megi-stream-audio".to_owned())
            .spawn(move || {
                run_audio_worker(&a_src, a_ua.as_deref(), start_secs, &a_stop, &audio_tx);
            })
            .map_err(|_| MediaError::InvalidContainer("failed to spawn audio stream worker"))?;

        Ok(Self {
            stop_flag,
            video_eof,
            video_rx: Some(video_rx),
            audio_rx: Some(audio_rx),
            audio_peek: None,
            video_thread: Some(video_thread),
            audio_thread: Some(audio_thread),
        })
    }

    /// Attempts to receive the next decoded RGBA video frame without blocking.
    pub fn try_recv_frame(&mut self) -> Option<StreamVideoFrame> {
        let rx = self.video_rx.as_ref()?;
        match rx.try_recv() {
            Ok(frame) => Some(frame),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.video_eof.store(true, Ordering::Release);
                None
            }
        }
    }

    /// Waits up to `timeout` for the next decoded RGBA video frame.
    pub fn recv_frame_timeout(&mut self, timeout: Duration) -> Option<StreamVideoFrame> {
        let rx = self.video_rx.as_ref()?;
        match rx.recv_timeout(timeout) {
            Ok(frame) => Some(frame),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => {
                self.video_eof.store(true, Ordering::Release);
                None
            }
        }
    }

    /// Drains all buffered audio chunks whose start timestamp is `<= max_pts_secs`.
    pub fn drain_audio_until(&mut self, max_pts_secs: f64) -> Vec<StreamAudioChunk> {
        let mut out = Vec::new();
        if let Some(chunk) = self.audio_peek.take() {
            if chunk.pts_secs <= max_pts_secs {
                out.push(chunk);
            } else {
                self.audio_peek = Some(chunk);
                return out;
            }
        }
        let Some(rx) = self.audio_rx.as_ref() else {
            return out;
        };
        while let Ok(chunk) = rx.try_recv() {
            if chunk.pts_secs <= max_pts_secs {
                out.push(chunk);
            } else {
                self.audio_peek = Some(chunk);
                break;
            }
        }
        out
    }

    /// Returns `true` once the video decoder has reached end-of-stream or stopped.
    #[must_use]
    pub fn is_video_eof(&self) -> bool {
        self.video_eof.load(Ordering::Acquire)
    }

    /// Signals background `ffmpeg` decoders to stop and waits cleanly for exit.
    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        self.video_eof.store(true, Ordering::Release);
        // Drop receivers before joining so any worker blocked in `SyncSender::send`
        // wakes up immediately with `Disconnected` instead of deadlocking.
        self.video_rx.take();
        self.audio_rx.take();
        self.audio_peek.take();
        if let Some(handle) = self.video_thread.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.audio_thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for StreamMediaSession {
    fn drop(&mut self) {
        self.stop();
    }
}

fn even_clamped(value: u32, min: u32, max: u32) -> u32 {
    let clamped = value.clamp(min, max);
    if clamped.is_multiple_of(2) {
        clamped
    } else {
        (clamped - 1).max(min)
    }
}

fn is_remote_url(source: &str) -> bool {
    source.starts_with("http://") || source.starts_with("https://")
}

fn spawn_ffmpeg_pipe(
    source: &str,
    user_agent: Option<&str>,
    start_secs: f64,
    output_args: &[&str],
) -> Option<Child> {
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-v", "error", "-nostdin"]);
    if is_remote_url(source)
        && let Some(ua) = user_agent
        && !ua.trim().is_empty()
    {
        cmd.args(["-user_agent", ua]);
    }
    if start_secs > 0.001 {
        let ss = format!("{start_secs:.3}");
        cmd.args(["-ss", &ss]);
    }
    cmd.args(["-i", source]);
    cmd.args(output_args);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

#[allow(clippy::too_many_arguments)]
fn run_video_worker(
    source: &str,
    user_agent: Option<&str>,
    start_secs: f64,
    width: u32,
    height: u32,
    fps: f64,
    stop: &AtomicBool,
    eof: &AtomicBool,
    tx: &SyncSender<StreamVideoFrame>,
) {
    let vf = format!("scale={width}:{height}:flags=fast_bilinear,fps={fps:.3}");
    let args = [
        "-map", "0:v:0", "-vf", &vf, "-f", "rawvideo", "-pix_fmt", "rgba", "-",
    ];
    let Some(mut child) = spawn_ffmpeg_pipe(source, user_agent, start_secs, &args) else {
        eof.store(true, Ordering::Release);
        return;
    };
    let Some(mut stdout) = child.stdout.take() else {
        finish_child(&mut child, true);
        eof.store(true, Ordering::Release);
        return;
    };

    let frame_bytes = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(4);
    let mut frame_index = 0usize;
    let mut aborted = false;

    while !stop.load(Ordering::Acquire) {
        let mut buf = vec![0u8; frame_bytes];
        if !read_exact_buffer(&mut stdout, &mut buf, stop) {
            break;
        }
        let frame = StreamVideoFrame {
            pts_secs: start_secs + (frame_index as f64) / fps,
            width,
            height,
            rgba: buf,
        };
        if tx.send(frame).is_err() {
            aborted = true;
            break;
        }
        frame_index = frame_index.saturating_add(1);
    }

    drop(stdout);
    finish_child(&mut child, aborted || stop.load(Ordering::Acquire));
    eof.store(true, Ordering::Release);
}

fn run_audio_worker(
    source: &str,
    user_agent: Option<&str>,
    start_secs: f64,
    stop: &AtomicBool,
    tx: &SyncSender<StreamAudioChunk>,
) {
    let rate = AUDIO_SAMPLE_RATE.to_string();
    let ch = AUDIO_CHANNELS.to_string();
    let args = [
        "-vn", "-map", "0:a:0", "-f", "f32le", "-ac", &ch, "-ar", &rate, "-",
    ];
    let Some(mut child) = spawn_ffmpeg_pipe(source, user_agent, start_secs, &args) else {
        return;
    };
    let Some(mut stdout) = child.stdout.take() else {
        finish_child(&mut child, true);
        return;
    };

    let bytes_per_frame = usize::from(AUDIO_CHANNELS) * 4;
    let chunk_bytes = AUDIO_CHUNK_FRAMES * bytes_per_frame;
    let mut raw = vec![0u8; chunk_bytes];
    let mut carry = Vec::<u8>::new();
    let mut frames_emitted = 0u64;
    let mut aborted = false;

    while !stop.load(Ordering::Acquire) {
        let n = match stdout.read(&mut raw) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        carry.extend_from_slice(&raw[..n]);
        let complete_bytes = (carry.len() / bytes_per_frame) * bytes_per_frame;
        if complete_bytes == 0 {
            continue;
        }
        let sample_count = complete_bytes / 4;
        let mut samples = Vec::with_capacity(sample_count);
        for &bytes in carry[..complete_bytes].as_chunks::<4>().0 {
            samples.push(f32::from_le_bytes(bytes));
        }
        carry.drain(..complete_bytes);

        let chunk_frames = (sample_count / usize::from(AUDIO_CHANNELS)) as u64;
        let pts_secs = start_secs + (frames_emitted as f64) / f64::from(AUDIO_SAMPLE_RATE);
        frames_emitted = frames_emitted.saturating_add(chunk_frames);

        if tx
            .send(StreamAudioChunk {
                pts_secs,
                sample_rate: AUDIO_SAMPLE_RATE,
                channels: AUDIO_CHANNELS,
                samples,
            })
            .is_err()
        {
            aborted = true;
            break;
        }
    }

    drop(stdout);
    finish_child(&mut child, aborted || stop.load(Ordering::Acquire));
}

fn read_exact_buffer(reader: &mut impl Read, buf: &mut [u8], stop: &AtomicBool) -> bool {
    let mut offset = 0usize;
    while offset < buf.len() {
        if stop.load(Ordering::Acquire) {
            return false;
        }
        match reader.read(&mut buf[offset..]) {
            Ok(0) => return false,
            Ok(n) => offset += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return false,
        }
    }
    true
}

fn finish_child(child: &mut Child, kill: bool) {
    if kill {
        let _ = child.kill();
    }
    let _ = child.wait();
}
