//! Unit tests for OS audio sink, s16le quantization, and `AvMasterClock` (`YT-3`).

use std::time::Duration;

use super::{
    AudioError, AudioSink, AudioSpec, AvMasterClock, FrameSyncAction, MemoryAudioSink,
    SystemAudioSink, f32_samples_to_s16le,
};

#[test]
fn master_clock_tracks_frames_pause_seek_and_drift() {
    let mut clock = AvMasterClock::new(48_000);
    assert!((clock.position_secs() - 0.0).abs() < 1e-6);

    clock.record_played_frames(48_000);
    assert!((clock.position_secs() - 1.0).abs() < 1e-6);

    clock.pause();
    assert!(clock.is_paused());
    clock.record_played_frames(24_000);
    assert!((clock.position_secs() - 1.0).abs() < 1e-6);

    clock.resume();
    assert_eq!(clock.evaluate_video_frame(1.020), FrameSyncAction::Present);
    assert_eq!(clock.evaluate_video_frame(0.900), FrameSyncAction::Drop);
    assert_eq!(
        clock.evaluate_video_frame(1.140),
        FrameSyncAction::Wait(Duration::from_secs_f64(0.100))
    );

    clock.seek(12.5);
    assert!((clock.position_secs() - 12.5).abs() < 1e-6);
    clock.set_playback_rate(2.0);
    clock.record_played_frames(24_000);
    assert!((clock.position_secs() - 13.5).abs() < 1e-6);
}

#[test]
fn memory_audio_sink_quantizes_clamps_and_counts_frames() {
    let spec = AudioSpec::new(48_000, 2).expect("valid stereo spec");
    assert!(AudioSpec::new(100, 2).is_err());
    assert!(AudioSpec::new(48_000, 0).is_err());

    let pcm = f32_samples_to_s16le(&[-2.0, f32::NAN, 2.0]);
    assert_eq!(
        pcm,
        [
            (-i16::MAX).to_le_bytes()[0],
            (-i16::MAX).to_le_bytes()[1],
            0,
            0,
            i16::MAX.to_le_bytes()[0],
            i16::MAX.to_le_bytes()[1],
        ]
    );

    let mut sink = MemoryAudioSink::new(spec);
    assert_eq!(sink.write_pcm(&[0.5, -0.5, 0.25, -0.25]).expect("write"), 2);
    assert_eq!(sink.frames_written(), 2);
    assert_eq!(sink.pcm_bytes().len(), 8);

    sink.pause();
    assert_eq!(sink.write_pcm(&[0.1, 0.1]).expect("paused write"), 0);
    assert_eq!(sink.frames_written(), 2);

    sink.resume();
    sink.flush().expect("flush");
    assert_eq!(sink.flush_count(), 1);
    assert_eq!(
        sink.write_pcm(&[0.1]).unwrap_err(),
        AudioError::UnsupportedConfig(
            "sample slice len 1 is not divisible by 2 channels".to_owned()
        )
    );
}

#[test]
fn system_audio_sink_probe_recognizes_host_audio_tools() {
    // On this Linux desktop pw-cat / paplay / aplay exist; validate non-panicking probe + arg builder.
    if let Some((kind, _path)) = SystemAudioSink::probe_available_backend() {
        let spec = AudioSpec::new(48_000, 2).expect("spec");
        let args = kind.cli_args(spec);
        assert!(args.iter().any(|a| a.contains("48000")));
    }
}
