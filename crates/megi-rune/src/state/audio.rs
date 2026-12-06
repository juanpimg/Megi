//! Non-blocking system PCM audio playback (`pw-cat` -> `paplay` -> `aplay`) for `megi-rune`.

use std::io::Write;
use std::process::Child;
#[cfg(not(test))]
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::thread::{self, JoinHandle};

use megi_webview::{AudioStreamCommand, RenderedAudioTrack};

const CHUNK_SAMPLES: usize = 4096;
const STREAM_QUEUE_CAPACITY: usize = 48;

/// Encodes normalized `f32` PCM samples into little-endian signed 16-bit PCM bytes.
pub(crate) fn f32_to_s16le_bytes(samples: &[f32], out: &mut Vec<u8>) {
    out.clear();
    out.reserve(samples.len() * 2);
    for &sample in samples {
        let clamped = if sample.is_finite() {
            sample.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let pcm = (clamped * f32::from(i16::MAX)).round() as i16;
        out.extend_from_slice(&pcm.to_le_bytes());
    }
}

/// Spawns the first available Linux audio CLI sink accepting raw `s16le` PCM on stdin.
fn spawn_pcm_sink(sample_rate: u32, channels: u16) -> Option<Child> {
    #[cfg(test)]
    {
        let _ = (sample_rate, channels);
        None
    }
    #[cfg(not(test))]
    {
        let rate = sample_rate.to_string();
        let ch = channels.to_string();
        let candidates: [(&str, Vec<String>); 3] = [
            (
                "pw-cat",
                vec![
                    "--playback".to_owned(),
                    "--raw".to_owned(),
                    "--rate".to_owned(),
                    rate.clone(),
                    "--channels".to_owned(),
                    ch.clone(),
                    "--format".to_owned(),
                    "s16".to_owned(),
                    "-".to_owned(),
                ],
            ),
            (
                "paplay",
                vec![
                    "--raw".to_owned(),
                    format!("--rate={rate}"),
                    format!("--channels={ch}"),
                    "--format=s16le".to_owned(),
                ],
            ),
            (
                "aplay",
                vec![
                    "-q".to_owned(),
                    "-f".to_owned(),
                    "S16_LE".to_owned(),
                    "-r".to_owned(),
                    rate,
                    "-c".to_owned(),
                    ch,
                    "-t".to_owned(),
                    "raw".to_owned(),
                    "-".to_owned(),
                ],
            ),
        ];

        for (bin, args) in candidates {
            if let Ok(child) = Command::new(bin)
                .args(&args)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                return Some(child);
            }
        }
        None
    }
}

/// Background audio streamer bound to a single browser tab.
#[derive(Default)]
pub(crate) struct AudioPlayer {
    stop_flag: Option<Arc<AtomicBool>>,
    active: Option<Arc<AtomicBool>>,
    stream_tx: Option<SyncSender<Vec<f32>>>,
    stream_rate: u32,
    stream_channels: u16,
    stream_paused: bool,
    join: Option<JoinHandle<()>>,
}

impl AudioPlayer {
    /// Returns `true` when an audio stream is currently playing.
    pub(crate) fn is_playing(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Relaxed))
    }

    /// Stops any active audio playback immediately and joins the feeder thread.
    pub(crate) fn stop(&mut self) {
        self.stream_tx.take();
        if let Some(flag) = self.stop_flag.take() {
            flag.store(true, Ordering::Relaxed);
        }
        if let Some(active) = self.active.take() {
            active.store(false, Ordering::Relaxed);
        }
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }

    /// Applies real-time streaming audio commands (`Reset`, `Samples`, `Pause`, `Resume`, `Stop`).
    pub(crate) fn apply_commands(&mut self, commands: Vec<AudioStreamCommand>) {
        for cmd in commands {
            match cmd {
                AudioStreamCommand::Reset {
                    sample_rate,
                    channels,
                } => {
                    self.stream_rate = sample_rate.max(1);
                    self.stream_channels = channels.max(1);
                    if !self.stream_paused {
                        self.start_live_sink(self.stream_rate, self.stream_channels);
                    } else {
                        self.stop();
                    }
                }
                AudioStreamCommand::Samples(samples) => {
                    if self.stream_paused || samples.is_empty() {
                        continue;
                    }
                    if let Some(tx) = self.stream_tx.as_ref() {
                        let _ = tx.try_send(samples);
                    }
                }
                AudioStreamCommand::Pause => {
                    self.stream_paused = true;
                    self.stop();
                }
                AudioStreamCommand::Resume => {
                    self.stream_paused = false;
                    if self.stream_rate > 0 && self.stream_channels > 0 {
                        self.start_live_sink(self.stream_rate, self.stream_channels);
                    }
                }
                AudioStreamCommand::Stop => {
                    self.stream_paused = false;
                    self.stream_rate = 0;
                    self.stream_channels = 0;
                    self.stop();
                }
            }
        }
    }

    fn start_live_sink(&mut self, sample_rate: u32, channels: u16) {
        self.stop();
        let stop_flag = Arc::new(AtomicBool::new(false));
        let active_flag = Arc::new(AtomicBool::new(true));
        let (tx, rx) = mpsc::sync_channel::<Vec<f32>>(STREAM_QUEUE_CAPACITY);
        let thread_stop = Arc::clone(&stop_flag);
        let thread_active = Arc::clone(&active_flag);

        let Ok(handle) = thread::Builder::new()
            .name("megi-audio-stream".to_owned())
            .spawn(move || {
                stream_live_channel(sample_rate, channels, &rx, &thread_stop);
                thread_active.store(false, Ordering::Relaxed);
            })
        else {
            active_flag.store(false, Ordering::Relaxed);
            return;
        };

        self.stop_flag = Some(stop_flag);
        self.active = Some(active_flag);
        self.stream_tx = Some(tx);
        self.join = Some(handle);
    }

    /// Starts streaming the first non-empty decoded audio track in `tracks`.
    pub(crate) fn play_tracks(&mut self, tracks: Vec<RenderedAudioTrack>) {
        self.stop();
        self.stream_paused = false;
        let Some(track) = tracks
            .into_iter()
            .find(|t| !t.samples.is_empty() && t.sample_rate > 0 && t.channels > 0)
        else {
            return;
        };

        let stop_flag = Arc::new(AtomicBool::new(false));
        let active_flag = Arc::new(AtomicBool::new(true));
        let thread_stop = Arc::clone(&stop_flag);
        let thread_active = Arc::clone(&active_flag);

        let Ok(handle) = thread::Builder::new()
            .name("megi-audio".to_owned())
            .spawn(move || {
                stream_track(&track, &thread_stop);
                thread_active.store(false, Ordering::Relaxed);
            })
        else {
            active_flag.store(false, Ordering::Relaxed);
            return;
        };

        self.stop_flag = Some(stop_flag);
        self.active = Some(active_flag);
        self.join = Some(handle);
    }
}

impl Drop for AudioPlayer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn stream_live_channel(
    sample_rate: u32,
    channels: u16,
    rx: &mpsc::Receiver<Vec<f32>>,
    stop: &AtomicBool,
) {
    let Some(mut child) = spawn_pcm_sink(sample_rate, channels) else {
        return;
    };
    let Some(mut stdin) = child.stdin.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return;
    };
    let mut bytes = Vec::with_capacity(CHUNK_SAMPLES * 2);
    while !stop.load(Ordering::Relaxed) {
        let Ok(samples) = rx.recv() else {
            break;
        };
        if stop.load(Ordering::Relaxed) {
            break;
        }
        f32_to_s16le_bytes(&samples, &mut bytes);
        if stdin.write_all(&bytes).is_err() {
            break;
        }
    }
    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();
}

fn stream_track(track: &RenderedAudioTrack, stop: &AtomicBool) {
    let Some(mut child) = spawn_pcm_sink(track.sample_rate, track.channels) else {
        return;
    };
    let Some(mut stdin) = child.stdin.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return;
    };

    let mut bytes = Vec::with_capacity(CHUNK_SAMPLES * 2);
    for chunk in track.samples.chunks(CHUNK_SAMPLES) {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        f32_to_s16le_bytes(chunk, &mut bytes);
        if stdin.write_all(&bytes).is_err() {
            break;
        }
    }
    drop(stdin);
    if stop.load(Ordering::Relaxed) {
        let _ = child.kill();
    }
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f32_to_s16le_bytes_clamps_out_of_range_and_zeroes_nan() {
        let mut out = Vec::new();
        f32_to_s16le_bytes(&[-2.5, -1.0, 0.0, f32::NAN, 1.0, 4.0], &mut out);
        assert_eq!(out.len(), 12);
        let decoded: Vec<i16> = out
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| i16::from_le_bytes(*c))
            .collect();
        assert_eq!(
            decoded,
            vec![-i16::MAX, -i16::MAX, 0, 0, i16::MAX, i16::MAX]
        );
    }

    #[test]
    fn empty_tracks_and_stop_are_no_ops() {
        let mut player = AudioPlayer::default();
        player.play_tracks(Vec::new());
        assert!(!player.is_playing());
        player.stop();
        assert!(!player.is_playing());
    }

    #[test]
    fn apply_commands_handles_reset_pause_resume_and_stop() {
        let mut player = AudioPlayer::default();
        player.apply_commands(vec![
            AudioStreamCommand::Reset {
                sample_rate: 48_000,
                channels: 2,
            },
            AudioStreamCommand::Samples(vec![0.1, -0.1, 0.2, -0.2]),
            AudioStreamCommand::Pause,
        ]);
        assert!(!player.is_playing());
        assert!(player.stream_paused);

        player.apply_commands(vec![AudioStreamCommand::Resume, AudioStreamCommand::Stop]);
        assert!(!player.stream_paused);
        assert_eq!(player.stream_rate, 0);
    }
}
