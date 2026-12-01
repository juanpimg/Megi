//! TDD tests for M6#6 pure-Rust free-codec media containers & decoders.

use megi_image::media::{
    AudioCodec, MediaError, MediaFormat, MediaLimits, VideoCodec, can_play_type, decode_media,
    detect_media_format, mux_webm_vp8,
};

const LOSSY_WEBP: &[u8] = include_bytes!("../fixtures/webp/lossy.webp");
const PHOTO_WEBP: &[u8] = include_bytes!("../fixtures/webp/photo_lossy_q75.webp");

fn extract_vp8_chunk(webp: &[u8]) -> &[u8] {
    assert_eq!(&webp[..4], b"RIFF");
    assert_eq!(&webp[8..12], b"WEBP");
    let mut pos = 12usize;
    while pos + 8 <= webp.len() {
        let tag = &webp[pos..pos + 4];
        let size = u32::from_le_bytes(webp[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let data = &webp[pos + 8..pos + 8 + size];
        if tag == b"VP8 " {
            return data;
        }
        pos += 8 + size + (size & 1);
    }
    panic!("missing VP8 chunk in webp fixture");
}

fn build_wav(
    sample_rate: u32,
    channels: u16,
    bits_per_sample: u16,
    audio_fmt: u16,
    data: &[u8],
) -> Vec<u8> {
    let block_align = channels * (bits_per_sample / 8);
    let byte_rate = sample_rate * u32::from(block_align);
    let riff_size = 4u32 + (8 + 16) + (8 + data.len() as u32);
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&audio_fmt.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&bits_per_sample.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    out
}

fn ogg_crc32(page: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &b in page {
        let mut r = crc ^ (u32::from(b) << 24);
        for _ in 0..8 {
            if (r & 0x8000_0000) != 0 {
                r = (r << 1) ^ 0x04c1_1db7;
            } else {
                r <<= 1;
            }
        }
        crc = r;
    }
    crc
}

fn build_ogg_page(flags: u8, granule: u64, serial: u32, seq: u32, packets: &[&[u8]]) -> Vec<u8> {
    let mut lacing = Vec::new();
    let mut body = Vec::new();
    for pkt in packets {
        let mut rem = pkt.len();
        while rem >= 255 {
            lacing.push(255u8);
            rem -= 255;
        }
        lacing.push(rem as u8);
        body.extend_from_slice(pkt);
    }
    let mut page = Vec::new();
    page.extend_from_slice(b"OggS");
    page.push(0); // stream_structure_version
    page.push(flags);
    page.extend_from_slice(&granule.to_le_bytes());
    page.extend_from_slice(&serial.to_le_bytes());
    page.extend_from_slice(&seq.to_le_bytes());
    page.extend_from_slice(&0u32.to_le_bytes()); // CRC placeholder
    page.push(lacing.len() as u8);
    page.extend_from_slice(&lacing);
    page.extend_from_slice(&body);
    let crc = ogg_crc32(&page);
    page[22..26].copy_from_slice(&crc.to_le_bytes());
    page
}

fn flac_crc8(data: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &b in data {
        crc ^= b;
        for _ in 0..8 {
            crc = if (crc & 0x80) != 0 {
                (crc << 1) ^ 0x07
            } else {
                crc << 1
            };
        }
    }
    crc
}

fn flac_crc16(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &b in data {
        crc ^= u16::from(b) << 8;
        for _ in 0..8 {
            crc = if (crc & 0x8000) != 0 {
                (crc << 1) ^ 0x8005
            } else {
                crc << 1
            };
        }
    }
    crc
}

#[test]
fn can_play_type_classifies_free_and_unsupported_codecs() {
    assert_eq!(can_play_type("video/webm; codecs=\"vp8\""), "probably");
    // VP8 keyframes decode, but an Opus/Vorbis track never becomes PCM: playable, silently.
    // No Opus decoder, and a silent video is not the resource the type string names
    // (WHATWG HTML §4.8.11): honest answer is "not supported".
    assert_eq!(can_play_type("video/webm; codecs=\"vp8, opus\""), "");
    assert_eq!(can_play_type("audio/wav"), "probably");
    assert_eq!(can_play_type("audio/flac"), "probably");
    // No Opus/Vorbis PCM decoder exists (WHATWG HTML §4.8.2: do not promise it).
    assert_eq!(can_play_type("audio/ogg; codecs=\"opus\""), "");
    assert_eq!(can_play_type("audio/ogg; codecs=\"vorbis\""), "");
    assert_eq!(can_play_type("video/webm"), "maybe");
    assert_eq!(can_play_type("audio/ogg"), "");
    assert_eq!(can_play_type("video/mp4; codecs=\"avc1.42E01E\""), "");
    assert_eq!(can_play_type("audio/mpeg"), "");
}

#[test]
fn decodes_wav_pcm_8_16_24_and_32f_with_exact_duration() {
    // 16-bit LE mono @ 48000 Hz, 4800 samples = 0.1s
    let mut pcm16 = Vec::with_capacity(4800 * 2);
    for i in 0..4800 {
        let s: i16 = if i % 2 == 0 { 16384 } else { -16384 };
        pcm16.extend_from_slice(&s.to_le_bytes());
    }
    let wav16 = build_wav(48_000, 1, 16, 1, &pcm16);
    assert_eq!(detect_media_format(&wav16), MediaFormat::Wav);
    let d16 = decode_media(&wav16, &MediaLimits::default()).expect("wav16 decode");
    let a16 = d16.audio.expect("audio track");
    assert_eq!(a16.codec, AudioCodec::Pcm);
    assert_eq!(a16.sample_rate, 48_000);
    assert_eq!(a16.channels, 1);
    assert!((d16.duration_secs - 0.1).abs() < 1e-6);
    assert_eq!(a16.samples.len(), 4800);
    assert!((a16.samples[0] - 0.5).abs() < 1e-3);
    assert!((a16.samples[1] + 0.5).abs() < 1e-3);

    // 8-bit unsigned stereo @ 8000 Hz
    let wav8 = build_wav(8000, 2, 8, 1, &[128, 255, 0, 128]);
    let a8 = decode_media(&wav8, &MediaLimits::default())
        .expect("wav8 decode")
        .audio
        .unwrap();
    assert_eq!(a8.samples.len(), 4);
    assert!(a8.samples[1] > 0.99 && a8.samples[2] < -0.99);

    // 24-bit signed LE + 32-bit IEEE float
    let wav24 = build_wav(44_100, 1, 24, 1, &[0x00, 0x00, 0x40]); // +0.5
    let a24 = decode_media(&wav24, &MediaLimits::default())
        .expect("wav24 decode")
        .audio
        .unwrap();
    assert!((a24.samples[0] - 0.5).abs() < 1e-4);

    let mut fdata = Vec::new();
    fdata.extend_from_slice(&(-0.25f32).to_le_bytes());
    let wav32f = build_wav(48_000, 1, 32, 3, &fdata);
    let a32f = decode_media(&wav32f, &MediaLimits::default())
        .expect("wav32f decode")
        .audio
        .unwrap();
    assert!((a32f.samples[0] + 0.25).abs() < 1e-6);
}

#[test]
fn decodes_flac_native_verbatim_and_constant_frames() {
    // Minimal RFC 9639 FLAC: fLaC + last-metadata STREAMINFO(34B) + 1 mono 16-bit CONSTANT frame
    // Block size = 16, sample rate = 16000, channels = 1, bps = 16, total samples = 16.
    let mut flac = Vec::new();
    flac.extend_from_slice(b"fLaC");
    // Metadata header: is_last=1 (0x80) | type=0 (STREAMINFO), len = 34
    flac.push(0x80);
    flac.extend_from_slice(&[0x00, 0x00, 0x22]);
    let mut si = [0u8; 34];
    si[0..2].copy_from_slice(&16u16.to_be_bytes()); // min block
    si[2..4].copy_from_slice(&16u16.to_be_bytes()); // max block
    // bytes 10..18 packed: sr(20b)=16000, ch-1(3b)=0, bps-1(5b)=15, total(36b)=16
    let packed: u64 = (16_000u64 << 44) | (15u64 << 36) | 16u64;
    si[10..18].copy_from_slice(&packed.to_be_bytes());
    flac.extend_from_slice(&si);

    // FLAC frame:
    // sync=0xfff8 (fixed blocksize), byte2: bs_code=6(16-bit via 8bit-1 after hdr)=0x60 | sr_code=0(from streaminfo)=0x00 -> 0x60
    // Wait use bs_code=0b0110 (6 -> 8bit blocksize-1) | sr_code=0b0000 -> 0x60
    // byte3: ch=0 (1ch) | bps=0b100 (16bit) | reserved=0 -> (0 << 4) | (4 << 1) = 0x08
    // utf8 frame number = 0x00
    // bs-1 (8bit) = 15 (0x0f)
    let mut hdr = vec![0xff, 0xf8, 0x60, 0x08, 0x00, 0x0f];
    let crc8 = flac_crc8(&hdr);
    hdr.push(crc8);

    // Subframe header: zero_pad(1)=0 | type(6)=000000 (CONSTANT) | wasted(1)=0 -> 0x00
    // Sample value (16-bit BE): 8192 (0.25 of 32768)
    let mut frame = hdr;
    frame.push(0x00);
    frame.extend_from_slice(&8192i16.to_be_bytes());
    let crc16 = flac_crc16(&frame);
    frame.extend_from_slice(&crc16.to_be_bytes());
    flac.extend_from_slice(&frame);

    assert_eq!(detect_media_format(&flac), MediaFormat::Flac);
    let dec = decode_media(&flac, &MediaLimits::default()).expect("flac decode");
    let audio = dec.audio.expect("flac audio");
    assert_eq!(audio.codec, AudioCodec::Flac);
    assert_eq!(audio.sample_rate, 16_000);
    assert_eq!(audio.channels, 1);
    assert_eq!(audio.samples.len(), 16);
    assert!((audio.samples[0] - 0.25).abs() < 1e-4);
    assert!((dec.duration_secs - (16.0 / 16_000.0)).abs() < 1e-6);
}

#[test]
fn decodes_ogg_opus_and_vorbis_containers() {
    // Ogg/Opus: OpusHead BOS page + EOS page at granule 96000 (2.0s @ 48kHz)
    let mut opus_head = Vec::new();
    opus_head.extend_from_slice(b"OpusHead");
    opus_head.push(1); // version
    opus_head.push(2); // channels
    opus_head.extend_from_slice(&312u16.to_le_bytes()); // pre-skip
    opus_head.extend_from_slice(&48_000u32.to_le_bytes()); // orig rate
    opus_head.extend_from_slice(&0i16.to_le_bytes()); // gain
    opus_head.push(0); // mapping

    let mut ogg_opus = build_ogg_page(0x02, 0, 1, 0, &[&opus_head]);
    ogg_opus.extend_from_slice(&build_ogg_page(
        0x04,
        96_312,
        1,
        1,
        &[b"OpusTags\x04\x00\x00\x00Megi\x00\x00\x00\x00"],
    ));
    assert_eq!(detect_media_format(&ogg_opus), MediaFormat::Ogg);
    let d_opus = decode_media(&ogg_opus, &MediaLimits::default()).expect("ogg/opus decode");
    let a_opus = d_opus.audio.unwrap();
    assert_eq!(a_opus.codec, AudioCodec::Opus);
    assert_eq!(a_opus.channels, 2);
    assert_eq!(a_opus.sample_rate, 48_000);
    assert!((d_opus.duration_secs - 2.0).abs() < 1e-3);

    // Ogg/Vorbis: identification header BOS + EOS at granule 44100 (1.0s @ 44.1kHz)
    let mut vorbis_id = Vec::new();
    vorbis_id.push(1);
    vorbis_id.extend_from_slice(b"vorbis");
    vorbis_id.extend_from_slice(&0u32.to_le_bytes());
    vorbis_id.push(2); // channels
    vorbis_id.extend_from_slice(&44_100u32.to_le_bytes());
    vorbis_id.extend_from_slice(&[0u8; 15]);
    let mut ogg_vorb = build_ogg_page(0x02, 0, 2, 0, &[&vorbis_id]);
    ogg_vorb.extend_from_slice(&build_ogg_page(0x04, 44_100, 2, 1, &[b"pkt"]));
    let d_vorb = decode_media(&ogg_vorb, &MediaLimits::default()).expect("ogg/vorbis decode");
    let a_vorb = d_vorb.audio.unwrap();
    assert_eq!(a_vorb.codec, AudioCodec::Vorbis);
    assert_eq!(a_vorb.sample_rate, 44_100);
    assert!((d_vorb.duration_secs - 1.0).abs() < 1e-3);
}

#[test]
fn demuxes_webm_and_decodes_real_vp8_keyframes_with_seek() {
    let vp8_1 = extract_vp8_chunk(LOSSY_WEBP);
    let vp8_2 = extract_vp8_chunk(PHOTO_WEBP);
    let webm = mux_webm_vp8(64, 64, 2000, &[(0, vp8_1), (1000, vp8_2)]);

    assert_eq!(detect_media_format(&webm), MediaFormat::WebM);
    let decoded = decode_media(&webm, &MediaLimits::default()).expect("webm+vp8 decode");
    assert_eq!(decoded.format, MediaFormat::WebM);
    assert!((decoded.duration_secs - 2.0).abs() < 1e-3);
    assert_eq!(decoded.video_codec, Some(VideoCodec::Vp8));
    assert_eq!(decoded.video_frames.len(), 2);
    assert!(decoded.video_frames[0].keyframe);

    let f0 = decoded.frame_at(0.2).expect("frame at 0.2s");
    let f1 = decoded.frame_at(1.5).expect("frame at 1.5s");
    assert_eq!((f0.pts_secs, f1.pts_secs), (0.0, 1.0));
    assert_ne!(f0.image.data, f1.image.data);
    assert!(f0.image.width > 0 && f0.image.height > 0);
}

#[test]
fn enforces_media_anti_dos_limits() {
    let wav = build_wav(8000, 1, 16, 1, &[0; 64]);
    let err = decode_media(
        &wav,
        &MediaLimits {
            max_input_bytes: 16,
            ..MediaLimits::default()
        },
    )
    .unwrap_err();
    assert!(matches!(err, MediaError::LimitExceeded { .. }));
}

// --- FLAC hostile-input hardening (RFC 9639) -------------------------------

/// MSB-first bit writer for hand-built FLAC frames.
struct BitWriter {
    bytes: Vec<u8>,
    acc: u8,
    used: u8,
}

impl BitWriter {
    fn new() -> Self {
        Self {
            bytes: Vec::new(),
            acc: 0,
            used: 0,
        }
    }

    fn put(&mut self, value: u64, bits: u32) -> &mut Self {
        for i in (0..bits).rev() {
            self.acc = (self.acc << 1) | ((value >> i) & 1) as u8;
            self.used += 1;
            if self.used == 8 {
                self.bytes.push(self.acc);
                self.acc = 0;
                self.used = 0;
            }
        }
        self
    }

    fn put_signed(&mut self, value: i64, bits: u32) -> &mut Self {
        self.put((value as u64) & ((1u64 << bits) - 1), bits)
    }

    fn finish(mut self) -> Vec<u8> {
        if self.used > 0 {
            self.bytes.push(self.acc << (8 - self.used));
        }
        self.bytes
    }
}

/// Mono 16-bit `fLaC` stream with one frame of `block_size` samples whose single
/// subframe is written by `subframe`. The CRC fields are present but the decoder
/// does not verify them.
fn flac_stream(block_size: u32, subframe: impl Fn(&mut BitWriter)) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"fLaC");
    out.extend_from_slice(&[0x80, 0x00, 0x00, 34]); // STREAMINFO, last block
    out.extend_from_slice(&(block_size as u16).to_be_bytes());
    out.extend_from_slice(&(block_size as u16).to_be_bytes());
    out.extend_from_slice(&[0; 6]); // min/max frame size, unknown
    let packed = (16_000u64 << 44) | (15u64 << 36) | u64::from(block_size);
    out.extend_from_slice(&packed.to_be_bytes());
    out.extend_from_slice(&[0; 16]); // MD5, unchecked
    let mut w = BitWriter::new();
    w.put(0x3ffe, 14).put(0, 2); // frame sync, reserved, fixed blocking strategy
    w.put(6, 4); // block size: 8-bit field follows
    w.put(0, 4); // sample rate: from STREAMINFO
    w.put(0, 4); // channels: mono
    w.put(0, 3); // bit depth: from STREAMINFO
    w.put(0, 1); // reserved
    w.put(0, 8); // frame number 0
    w.put(u64::from(block_size - 1), 8);
    w.put(0, 8); // CRC-8
    subframe(&mut w);
    out.extend_from_slice(&w.finish());
    out.extend_from_slice(&[0, 0]); // CRC-16
    out
}

/// RFC 9639 §9.2.7: within a partition "the block size >> partition order" MUST be
/// larger than the predictor order, so `(block_size >> p_order) - order` can never
/// underflow into a huge sample count that indexes past the output.
#[test]
fn flac_rejects_partition_order_smaller_than_predictor_order() {
    let bytes = flac_stream(16, |w| {
        w.put(12 << 1, 8); // subframe: fixed predictor, order 4
        for _ in 0..4 {
            w.put_signed(0, 16); // warm-up samples
        }
        w.put(0b00, 2); // residual: partitioned Rice, 4-bit parameters
        w.put(4, 4); // partition order 4 -> 1 sample per partition, below order
    });
    let err = decode_media(&bytes, &MediaLimits::default()).unwrap_err();
    assert_eq!(
        err,
        MediaError::InvalidContainer("FLAC residual partition order"),
        "(block size >> partition order) must exceed the predictor order"
    );
}

/// RFC 9639 §9.2.7, Table 23: residual coding methods 0b10 and 0b11 are reserved.
/// They must be rejected, not read as if they were 5-bit Rice parameters.
#[test]
fn flac_rejects_reserved_residual_coding_method() {
    let bytes = flac_stream(16, |w| {
        w.put(8 << 1, 8); // subframe: fixed predictor, order 0
        w.put(0b10, 2); // reserved coding method
        w.put(0, 4); // partition order 0
        w.put(0, 5); // 5-bit Rice parameter 0, as if the method were 0b01
        for _ in 0..16 {
            w.put(1, 1); // folded residual 0
        }
    });
    let err = decode_media(&bytes, &MediaLimits::default()).unwrap_err();
    assert_eq!(
        err,
        MediaError::InvalidContainer("reserved FLAC residual coding method")
    );
}

/// RFC 9639 §9.2.6 and Table 1 (Appendix B.4): the LPC prediction right shift MUST
/// NOT be negative. Folding it to 0 doubles the predictor instead of rejecting the
/// frame, so surviving frames decode to silently wrong samples.
#[test]
fn flac_rejects_negative_lpc_shift() {
    let bytes = flac_stream(16, |w| {
        w.put(32 << 1, 8); // subframe: LPC, order 1
        w.put_signed(1, 16); // warm-up sample
        w.put(2, 4); // predictor coefficient precision: 3 bits
        w.put_signed(-1, 5); // negative prediction right shift
        w.put_signed(2, 3); // predictor coefficient 2
        w.put(0b00, 2); // residual: partitioned Rice, 4-bit parameters
        w.put(0, 4); // partition order 0
        w.put(0, 4); // Rice parameter 0
        for _ in 0..15 {
            w.put(1, 1); // folded residual 0
        }
    });
    let err = decode_media(&bytes, &MediaLimits::default()).unwrap_err();
    assert_eq!(err, MediaError::InvalidContainer("FLAC LPC negative shift"));
}

/// Truncated and mutated FLAC input must never panic the decoder; the same sweep
/// shape as `every_truncation_of_a_png_is_an_error_and_never_panics` in
/// `tests/decode.rs`.
#[test]
fn truncated_and_mutated_flac_streams_never_panic() {
    let valid = flac_stream(16, |w| {
        w.put(33 << 1, 8); // subframe: LPC, order 2
        w.put_signed(1, 16); // warm-up sample
        w.put_signed(1, 16); // warm-up sample
        w.put(2, 4); // coefficient precision: 3 bits
        w.put_signed(0, 5); // shift 0
        w.put_signed(1, 3); // coefficients 1 and 1: Fibonacci growth, still in range
        w.put_signed(1, 3);
        w.put(0b00, 2);
        w.put(0, 4);
        w.put(0, 4);
        for _ in 0..14 {
            w.put(1, 1);
        }
    });
    let limits = MediaLimits::default();
    let decoded = decode_media(&valid, &limits).expect("valid lpc frame");
    assert_eq!(decoded.audio.unwrap().samples.len(), 16);

    for end in 0..=valid.len() {
        let _ = decode_media(&valid[..end], &limits);
    }
    let mut state = 0x5eed_1234_9abc_def0u64;
    for _ in 0..200 {
        let mut mutated = valid.clone();
        for _ in 0..2 {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let at = (state >> 33) as usize % mutated.len();
            mutated[at] ^= (state >> 17) as u8;
        }
        let cut = (state >> 40) as usize % mutated.len();
        let _ = decode_media(&mutated[..cut], &limits);
        let _ = decode_media(&mutated, &limits);
    }
}
