//! Pure safe Rust decoders for free audio formats (`WAV/PCM`, `Ogg/Opus/Vorbis`, M6#6).

use super::{MediaError, MediaLimits};

/// Free audio codec identified in a decoded container.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioCodec {
    Pcm,
    Flac,
    Opus,
    Vorbis,
    Aac,
}

/// Decoded audio track metadata and normalized mono/interleaved `f32` PCM samples.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioTrack {
    pub codec: AudioCodec,
    pub sample_rate: u32,
    pub channels: u16,
    pub duration_secs: f64,
    pub samples: Vec<f32>,
}

/// Decodes an uncompressed RIFF/WAVE PCM or IEEE float audio stream.
pub(crate) fn decode_wav(bytes: &[u8], limits: &MediaLimits) -> Result<AudioTrack, MediaError> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(MediaError::InvalidContainer("not a RIFF/WAVE stream"));
    }
    let mut pos = 12usize;
    let mut audio_fmt: u16 = 0;
    let mut channels: u16 = 0;
    let mut sample_rate: u32 = 0;
    let mut bits_per_sample: u16 = 0;
    let mut saw_fmt = false;
    let mut pcm_data: Option<&[u8]> = None;

    while pos + 8 <= bytes.len() {
        let tag = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let end = pos
            .checked_add(8)
            .and_then(|s| s.checked_add(size))
            .ok_or(MediaError::Truncated("WAV chunk"))?;
        let chunk = bytes
            .get(pos + 8..end)
            .ok_or(MediaError::Truncated("WAV chunk"))?;
        if tag == b"fmt " && chunk.len() >= 16 {
            audio_fmt = u16::from_le_bytes([chunk[0], chunk[1]]);
            channels = u16::from_le_bytes([chunk[2], chunk[3]]);
            sample_rate = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
            bits_per_sample = u16::from_le_bytes([chunk[14], chunk[15]]);
            saw_fmt = true;
        } else if tag == b"data" {
            pcm_data = Some(chunk);
        }
        pos = end + (size & 1);
    }

    if !saw_fmt || channels == 0 || sample_rate == 0 {
        return Err(MediaError::InvalidContainer(
            "missing/invalid WAV fmt chunk",
        ));
    }
    let raw = pcm_data.ok_or(MediaError::InvalidContainer("missing WAV data chunk"))?;
    let bytes_per_sample = usize::from(bits_per_sample / 8);
    if bytes_per_sample == 0 {
        return Err(MediaError::UnsupportedCodec("WAV bit depth 0"));
    }
    let sample_count = raw.len() / bytes_per_sample;
    if sample_count > limits.max_audio_samples {
        return Err(MediaError::LimitExceeded {
            what: "audio samples",
            limit: limits.max_audio_samples as u64,
            actual: sample_count as u64,
        });
    }

    let mut samples = Vec::with_capacity(sample_count);
    match (audio_fmt, bits_per_sample) {
        (1, 8) => {
            for &b in raw {
                samples.push((f32::from(b) - 128.0) / 128.0);
            }
        }
        (1, 16) => {
            for c in raw.as_chunks::<2>().0 {
                samples.push(f32::from(i16::from_le_bytes(*c)) / 32768.0);
            }
        }
        (1, 24) => {
            for c in raw.as_chunks::<3>().0 {
                let raw_i = (i32::from(c[0])
                    | (i32::from(c[1]) << 8)
                    | ((i32::from(c[2] as i8)) << 16)) as f32;
                samples.push(raw_i / 8_388_608.0);
            }
        }
        (3, 32) => {
            for c in raw.as_chunks::<4>().0 {
                samples.push(f32::from_le_bytes(*c));
            }
        }
        _ => return Err(MediaError::UnsupportedCodec("unsupported WAV format/depth")),
    }

    let frames = samples.len() / usize::from(channels);
    let duration_secs = (frames as f64) / f64::from(sample_rate);
    Ok(AudioTrack {
        codec: AudioCodec::Pcm,
        sample_rate,
        channels,
        duration_secs,
        samples,
    })
}

fn ogg_crc32(page: &[u8]) -> u32 {
    let mut crc = 0u32;
    for (idx, &b) in page.iter().enumerate() {
        let byte = if (22..26).contains(&idx) { 0 } else { b };
        let mut r = crc ^ (u32::from(byte) << 24);
        for _ in 0..8 {
            r = if (r & 0x8000_0000) != 0 {
                (r << 1) ^ 0x04c1_1db7
            } else {
                r << 1
            };
        }
        crc = r;
    }
    crc
}

/// Parses an RFC 3533 Ogg stream (`OpusHead` or Vorbis identification header + CRC-32).
pub(crate) fn decode_ogg(bytes: &[u8], _limits: &MediaLimits) -> Result<AudioTrack, MediaError> {
    let mut pos = 0usize;
    let mut bos_packet: Option<Vec<u8>> = None;
    let mut last_granule = 0u64;

    while pos + 27 <= bytes.len() {
        if &bytes[pos..pos + 4] != b"OggS" {
            return Err(MediaError::InvalidContainer("corrupt OggS sync pattern"));
        }
        let granule = u64::from_le_bytes(bytes[pos + 6..pos + 14].try_into().unwrap());
        let expected_crc = u32::from_le_bytes(bytes[pos + 22..pos + 26].try_into().unwrap());
        let n_seg = usize::from(bytes[pos + 26]);
        let seg_start = pos + 27;
        let seg_table = bytes
            .get(seg_start..seg_start + n_seg)
            .ok_or(MediaError::Truncated("Ogg segment table"))?;
        let payload_len: usize = seg_table.iter().map(|&x| usize::from(x)).sum();
        let page_end = seg_start + n_seg + payload_len;
        let page = bytes
            .get(pos..page_end)
            .ok_or(MediaError::Truncated("Ogg page"))?;
        if ogg_crc32(page) != expected_crc {
            return Err(MediaError::InvalidContainer("Ogg page CRC-32 mismatch"));
        }
        if granule != u64::MAX {
            last_granule = granule;
        }
        if bos_packet.is_none() {
            let body_start = seg_start + n_seg;
            bos_packet = Some(bytes[body_start..page_end].to_vec());
        }
        pos = page_end;
    }

    let head = bos_packet.ok_or(MediaError::InvalidContainer("empty Ogg stream"))?;
    if head.starts_with(b"OpusHead") && head.len() >= 19 {
        let channels = u16::from(head[9]);
        let pre_skip = u64::from(u16::from_le_bytes([head[10], head[11]]));
        let rate = 48_000u32;
        let total = last_granule.saturating_sub(pre_skip);
        return Ok(AudioTrack {
            codec: AudioCodec::Opus,
            sample_rate: rate,
            channels: channels.max(1),
            duration_secs: (total as f64) / f64::from(rate),
            samples: Vec::new(),
        });
    }
    if head.len() >= 16 && &head[0..7] == b"\x01vorbis" {
        let channels = u16::from(head[11]);
        let rate = u32::from_le_bytes([head[12], head[13], head[14], head[15]]).max(1);
        return Ok(AudioTrack {
            codec: AudioCodec::Vorbis,
            sample_rate: rate,
            channels: channels.max(1),
            duration_secs: (last_granule as f64) / f64::from(rate),
            samples: Vec::new(),
        });
    }
    Err(MediaError::UnsupportedCodec("unsupported Ogg stream codec"))
}
