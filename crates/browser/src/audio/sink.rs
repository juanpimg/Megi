//! Cross-crate safe OS audio sink (`pw-cat` / `paplay` / `aplay`) and deterministic memory sink.

use std::fmt;
use std::io::Write;
use std::process::{Child, ChildStdin, Command, Stdio};

/// Typed errors returned by audio sink setup and PCM submission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AudioError {
    UnsupportedConfig(String),
    Unavailable(String),
    Io(String),
}

impl fmt::Display for AudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedConfig(msg) => write!(f, "unsupported audio config: {msg}"),
            Self::Unavailable(msg) => write!(f, "audio backend unavailable: {msg}"),
            Self::Io(msg) => write!(f, "audio I/O error: {msg}"),
        }
    }
}

impl std::error::Error for AudioError {}

/// Validated sample rate and channel count for interleaved `f32` PCM output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioSpec {
    sample_rate: u32,
    channels: u16,
}

impl AudioSpec {
    /// Builds a validated `AudioSpec` (`8000..=192000` Hz, `1..=8` channels).
    pub fn new(sample_rate: u32, channels: u16) -> Result<Self, AudioError> {
        if !(8_000..=192_000).contains(&sample_rate) {
            return Err(AudioError::UnsupportedConfig(format!(
                "sample rate {sample_rate} outside 8000..=192000"
            )));
        }
        if !(1..=8).contains(&channels) {
            return Err(AudioError::UnsupportedConfig(format!(
                "channel count {channels} outside 1..=8"
            )));
        }
        Ok(Self {
            sample_rate,
            channels,
        })
    }

    /// Sample rate in Hz.
    #[must_use]
    pub const fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Number of interleaved channels per frame.
    #[must_use]
    pub const fn channels(&self) -> u16 {
        self.channels
    }
}

/// Converts normalized `f32` PCM samples (`-1.0..=1.0`) into `s16le` byte frames.
#[must_use]
pub fn f32_samples_to_s16le(samples: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(samples.len().saturating_mul(2));
    for &sample in samples {
        let clamped = if sample.is_finite() {
            sample.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let quantized = (clamped * f32::from(i16::MAX)).round() as i16;
        out.extend_from_slice(&quantized.to_le_bytes());
    }
    out
}

/// Abstract audio output sink receiving interleaved `f32` PCM frames.
pub trait AudioSink {
    /// Output stream configuration.
    fn spec(&self) -> AudioSpec;
    /// Writes interleaved `f32` samples (`len % channels == 0`) and returns frames accepted.
    fn write_pcm(&mut self, samples: &[f32]) -> Result<usize, AudioError>;
    /// Flushes buffered audio frames to the underlying device or buffer.
    fn flush(&mut self) -> Result<(), AudioError>;
    /// Pauses output submission (writes while paused drop cleanly without advancing clock).
    fn pause(&mut self);
    /// Resumes output submission.
    fn resume(&mut self);
    /// Returns `true` when paused.
    fn is_paused(&self) -> bool;
}

/// Deterministic in-memory PCM sink used for automated tests and headless sessions.
#[derive(Clone, Debug)]
pub struct MemoryAudioSink {
    spec: AudioSpec,
    pcm_bytes: Vec<u8>,
    frames_written: u64,
    paused: bool,
    flush_count: u64,
}

impl MemoryAudioSink {
    /// Creates an empty memory sink configured for `spec`.
    #[must_use]
    pub const fn new(spec: AudioSpec) -> Self {
        Self {
            spec,
            pcm_bytes: Vec::new(),
            frames_written: 0,
            paused: false,
            flush_count: 0,
        }
    }

    /// Raw little-endian signed 16-bit PCM bytes recorded so far.
    #[must_use]
    pub fn pcm_bytes(&self) -> &[u8] {
        &self.pcm_bytes
    }

    /// Total PCM frames accepted while unpaused.
    #[must_use]
    pub const fn frames_written(&self) -> u64 {
        self.frames_written
    }

    /// Number of explicit `flush` calls observed.
    #[must_use]
    pub const fn flush_count(&self) -> u64 {
        self.flush_count
    }
}

impl AudioSink for MemoryAudioSink {
    fn spec(&self) -> AudioSpec {
        self.spec
    }

    fn write_pcm(&mut self, samples: &[f32]) -> Result<usize, AudioError> {
        let ch = usize::from(self.spec.channels);
        if !samples.len().is_multiple_of(ch) {
            return Err(AudioError::UnsupportedConfig(format!(
                "sample slice len {} is not divisible by {} channels",
                samples.len(),
                ch
            )));
        }
        if self.paused {
            return Ok(0);
        }
        let frames = samples.len() / ch;
        self.pcm_bytes
            .extend_from_slice(&f32_samples_to_s16le(samples));
        self.frames_written = self.frames_written.saturating_add(frames as u64);
        Ok(frames)
    }

    fn flush(&mut self) -> Result<(), AudioError> {
        self.flush_count = self.flush_count.saturating_add(1);
        Ok(())
    }

    fn pause(&mut self) {
        self.paused = true;
    }

    fn resume(&mut self) {
        self.paused = false;
    }

    fn is_paused(&self) -> bool {
        self.paused
    }
}

/// Supported zero-dep Linux audio backends invoked over standard PCM pipes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioBackendKind {
    PipeWireCat,
    PulsePaplay,
    AlsaAplay,
}

impl AudioBackendKind {
    /// Returns the candidate OS executable paths in priority order.
    #[must_use]
    pub const fn candidate_paths(self) -> &'static [&'static str] {
        match self {
            Self::PipeWireCat => &["/usr/bin/pw-cat", "pw-cat"],
            Self::PulsePaplay => &["/usr/bin/paplay", "paplay"],
            Self::AlsaAplay => &["/usr/bin/aplay", "aplay"],
        }
    }

    /// Formats CLI arguments to read raw `s16le` PCM frames from stdin.
    #[must_use]
    pub fn cli_args(self, spec: AudioSpec) -> Vec<String> {
        let rate = spec.sample_rate.to_string();
        let ch = spec.channels.to_string();
        match self {
            Self::PipeWireCat => vec![
                "--playback".to_owned(),
                "--raw".to_owned(),
                "--format".to_owned(),
                "s16".to_owned(),
                "--rate".to_owned(),
                rate,
                "--channels".to_owned(),
                ch,
                "-".to_owned(),
            ],
            Self::PulsePaplay => vec![
                "--raw".to_owned(),
                "--format=s16le".to_owned(),
                format!("--rate={rate}"),
                format!("--channels={ch}"),
            ],
            Self::AlsaAplay => vec![
                "-f".to_owned(),
                "S16_LE".to_owned(),
                "-t".to_owned(),
                "raw".to_owned(),
                "-r".to_owned(),
                rate,
                "-c".to_owned(),
                ch,
            ],
        }
    }
}

/// Live OS PCM sink backed by PipeWire (`pw-cat`), PulseAudio (`paplay`), or ALSA (`aplay`).
pub struct SystemAudioSink {
    spec: AudioSpec,
    backend: AudioBackendKind,
    child: Child,
    stdin: Option<ChildStdin>,
    paused: bool,
}

impl SystemAudioSink {
    /// Probes installed audio player binaries in order: PipeWire -> PulseAudio -> ALSA.
    #[must_use]
    pub fn probe_available_backend() -> Option<(AudioBackendKind, &'static str)> {
        let order = [
            AudioBackendKind::PipeWireCat,
            AudioBackendKind::PulsePaplay,
            AudioBackendKind::AlsaAplay,
        ];
        for kind in order {
            for &path in kind.candidate_paths() {
                if path.starts_with('/') && std::path::Path::new(path).exists() {
                    return Some((kind, path));
                }
            }
        }
        None
    }

    /// Spawns the highest-priority available OS audio backend streaming raw `s16le` PCM.
    pub fn open(spec: AudioSpec) -> Result<Self, AudioError> {
        let Some((backend, program)) = Self::probe_available_backend() else {
            return Err(AudioError::Unavailable(
                "none of pw-cat, paplay, or aplay found".to_owned(),
            ));
        };
        let args = backend.cli_args(spec);
        let mut child = Command::new(program)
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| AudioError::Io(e.to_string()))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| AudioError::Io("failed to capture audio backend stdin".to_owned()))?;
        Ok(Self {
            spec,
            backend,
            child,
            stdin: Some(stdin),
            paused: false,
        })
    }

    /// Active OS audio backend kind.
    #[must_use]
    pub const fn backend(&self) -> AudioBackendKind {
        self.backend
    }
}

impl AudioSink for SystemAudioSink {
    fn spec(&self) -> AudioSpec {
        self.spec
    }

    fn write_pcm(&mut self, samples: &[f32]) -> Result<usize, AudioError> {
        let ch = usize::from(self.spec.channels);
        if !samples.len().is_multiple_of(ch) {
            return Err(AudioError::UnsupportedConfig(format!(
                "sample slice len {} is not divisible by {} channels",
                samples.len(),
                ch
            )));
        }
        if self.paused {
            return Ok(0);
        }
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| AudioError::Io("audio sink closed".to_owned()))?;
        let bytes = f32_samples_to_s16le(samples);
        stdin
            .write_all(&bytes)
            .map_err(|e| AudioError::Io(e.to_string()))?;
        Ok(samples.len() / ch)
    }

    fn flush(&mut self) -> Result<(), AudioError> {
        if let Some(stdin) = self.stdin.as_mut() {
            stdin.flush().map_err(|e| AudioError::Io(e.to_string()))?;
        }
        Ok(())
    }

    fn pause(&mut self) {
        self.paused = true;
    }

    fn resume(&mut self) {
        self.paused = false;
    }

    fn is_paused(&self) -> bool {
        self.paused
    }
}

impl Drop for SystemAudioSink {
    fn drop(&mut self) {
        drop(self.stdin.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
