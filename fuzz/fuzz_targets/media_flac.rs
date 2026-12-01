#![no_main]
//! Fuzz target: native media container sniffing and audio decoding.
//!
//! [`megi_image::media::decode_media`] dispatches on the sniffed container, so this target
//! drives the hand-written RFC 9639 FLAC decoder (and the WAV/Ogg paths that share the entry
//! point) with arbitrary bytes, under both a tight and the default [`MediaLimits`] profile.
//! Ok/Err results are discarded: the target looks for panics, aborts, ASan/UBSan findings,
//! integer overflows and timeouts.

use libfuzzer_sys::fuzz_target;

/// Hard cap on the fuzzer-provided file size (decoder caps are stricter).
const MAX_FUZZ_INPUT: usize = 512 * 1024;

fuzz_target!(|data: &[u8]| {
    if data.len() > MAX_FUZZ_INPUT {
        return;
    }
    // Tight profile: a hostile STREAMINFO or block size cannot allocate more than a few MiB.
    let tight = megi_image::media::MediaLimits {
        max_input_bytes: 64 * 1024,
        max_video_frames: 4,
        max_audio_samples: 64 * 1024,
        max_dimension: 512,
        max_pixels: 512 * 512,
    };
    let _ = megi_image::media::detect_media_format(data);
    let _ = megi_image::media::decode_media(data, &tight);
    let _ = megi_image::media::decode_media(data, &megi_image::media::MediaLimits::default());
});
