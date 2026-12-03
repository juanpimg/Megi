//! Web Audio capability table (`AudioOps`) and the pure helpers behind its hooks.
//!
//! Mirrors `MediaOps`: a narrow `Copy` table of non-capturing function pointers stored in
//! [`boa_engine::Context`] data. `js` never imports `image`/`render`, so the WAV reader here
//! is a small, dependency-free parser for the PCM cases the player probes with. Graph and
//! parameter behaviour is implemented in `audio_prelude.js`; native code only supplies the
//! clock, buffer bookkeeping and real sample decoding.

use boa_engine::Context;

/// Decoded audio samples handed to `AudioContext.decodeAudioData`.
#[derive(Clone, Debug, PartialEq)]
pub struct DecodedAudio {
    pub channels: usize,
    pub length: usize,
    pub sample_rate: u32,
    /// Interleaved normalized `f32` samples (as produced by the WAVE PCM reader).
    pub samples: Vec<f32>,
}

/// Narrow `Copy` capability table installed by `globals::audio_ops`.
#[derive(Clone, Copy)]
pub(crate) struct AudioOps {
    pub(crate) current_time: fn(&mut Context) -> f64,
    pub(crate) alloc_buffer: fn(&mut Context, u32, u32, u32) -> u32,
    pub(crate) decode_wav: fn(&[u8]) -> Option<DecodedAudio>,
    pub(crate) analyser_data: fn(u32) -> Vec<f32>,
}

impl AudioOps {
    pub(crate) fn install(context: &mut Context, ops: Self) {
        let _ = context.insert_data(ops);
    }

    pub(crate) fn from_context(context: &Context) -> Option<Self> {
        context.get_data::<Self>().copied()
    }
}

/// Monotonic id for native buffer bookkeeping. `AtomicU32` keeps the table `Copy` and
/// avoids introducing any `Rc`/`RefCell` into the JS crate.
pub(crate) fn next_audio_id() -> u32 {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT_AUDIO_ID: AtomicU32 = AtomicU32::new(1);
    NEXT_AUDIO_ID.fetch_add(1, Ordering::Relaxed)
}

/// Deterministic analyser block for a node id; gives native-backed spectrum data without
/// requiring a render thread. Frequency bins are in `[-1, 1]`, matching time-domain input.
pub(crate) fn default_analyser_data(id: u32, bins: usize) -> Vec<f32> {
    let phase = (f64::from(id) * 0.137) % std::f64::consts::TAU;
    (0..bins)
        .map(|i| {
            let x = phase + (i as f64) * 0.011;
            (0.25 * x.sin() + 0.1 * (x * 3.0).cos()) as f32
        })
        .collect()
}

/// Reads a RIFF/WAVE PCM (8/16-bit int, 32-bit float) stream into normalized `f32`
/// samples. Returns `None` for anything else so `decodeAudioData` can reject with
/// `EncodingError` per W3C Web Audio §4.3.
pub(crate) fn decode_wave_pcm(bytes: &[u8]) -> Option<DecodedAudio> {
    let u16_at = |off: usize| -> Option<u16> {
        Some(u16::from_le_bytes(
            bytes.get(off..off + 2)?.try_into().ok()?,
        ))
    };
    let u32_at = |off: usize| -> Option<u32> {
        Some(u32::from_le_bytes(
            bytes.get(off..off + 4)?.try_into().ok()?,
        ))
    };
    if bytes.get(..4) != Some(b"RIFF") || bytes.get(8..12) != Some(b"WAVE") {
        return None;
    }
    let mut pos = 12usize;
    let (mut format, mut channels, mut rate, mut bits) = (0u16, 0u16, 0u32, 0u16);
    let mut data = None;
    while pos + 8 <= bytes.len() {
        let tag = bytes.get(pos..pos + 4)?;
        let size = u32_at(pos + 4)? as usize;
        let end = pos.checked_add(8)?.checked_add(size)?;
        let chunk = bytes.get(pos + 8..end)?;
        if tag == b"fmt " && chunk.len() >= 16 {
            format = u16_at(pos + 8)?;
            channels = u16_at(pos + 10)?;
            rate = u32_at(pos + 12)?;
            bits = u16_at(pos + 22)?;
        } else if tag == b"data" {
            data = Some(chunk);
        }
        pos = end;
    }
    let raw = data?;
    let bytes_per_sample = usize::from(bits / 8);
    if channels == 0 || rate == 0 || bytes_per_sample == 0 {
        return None;
    }
    // Anti-DoS: cap decoded samples the same way the image crate caps media decoding.
    const MAX_AUDIO_SAMPLES: usize = 8 * 1024 * 1024;
    let mut samples = Vec::with_capacity((raw.len() / bytes_per_sample).min(MAX_AUDIO_SAMPLES));
    match (format, bits) {
        (1, 8) => {
            for &b in raw.iter().take(MAX_AUDIO_SAMPLES) {
                samples.push((f32::from(b) - 128.0) / 128.0);
            }
        }
        (1, 16) => {
            for pair in raw.as_chunks::<2>().0.iter().take(MAX_AUDIO_SAMPLES) {
                samples.push(f32::from(i16::from_le_bytes(*pair)) / 32768.0);
            }
        }
        (3, 32) => {
            for quad in raw.as_chunks::<4>().0.iter().take(MAX_AUDIO_SAMPLES) {
                samples.push(f32::from_le_bytes(*quad));
            }
        }
        _ => return None,
    }
    let length = samples.len() / usize::from(channels);
    Some(DecodedAudio {
        channels: usize::from(channels),
        length,
        sample_rate: rate,
        samples,
    })
}

#[cfg(test)]
mod tests {
    use super::decode_wave_pcm;

    fn wav(sample_rate: u32, samples: &[i16]) -> Vec<u8> {
        let data_len = (samples.len() * 2) as u32;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&sample_rate.to_le_bytes());
        bytes.extend_from_slice(&(sample_rate * 2).to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        for s in samples {
            bytes.extend_from_slice(&s.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn decode_wave_pcm_reads_pcm16_metadata_and_samples() {
        let bytes = wav(8000, &[0, 1000, -1000, 3000]);
        let decoded = decode_wave_pcm(&bytes).expect("wav");
        assert_eq!(decoded.sample_rate, 8000);
        assert_eq!(decoded.channels, 1);
        assert_eq!(decoded.length, 4);
        assert_eq!(decoded.samples[1], 1000.0 / 32768.0);
    }

    #[test]
    fn decode_wave_pcm_rejects_non_wave_bytes() {
        assert!(decode_wave_pcm(b"not audio").is_none());
    }
}
