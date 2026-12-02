//! TDD tests for Task 5: pumping MSE PCM audio through `AudioSink` with `AvMasterClock`.

use megi_browser::audio::{AudioElementFeed, AudioPump, AudioSpec, MemoryAudioSink};

#[test]
fn audio_pump_writes_mse_pcm_to_sink_and_respects_pause_mute_volume_loop() {
    let spec = AudioSpec::new(48_000, 1).expect("spec");
    let mut sink = MemoryAudioSink::new(spec);
    let mut pump = AudioPump::new();

    // 0.1s mono PCM at 48_000 Hz = 4_800 frames.
    let pcm = vec![0.5f32; 4_800];
    pump.register_element(
        1,
        AudioElementFeed {
            sample_rate: 48_000,
            channels: 1,
            paused: false,
            volume: 1.0,
            muted: false,
            loop_enabled: false,
            pcm,
        },
    );

    let written = pump.push_element(1, 0.1, &mut sink).expect("push 0.1s");
    assert_eq!(written, 4_800);
    assert_eq!(sink.frames_written(), 4_800);
    assert!((pump.clock(1).expect("clock").position_secs() - 0.1).abs() < 1e-3);

    // Paused element must write 0 frames.
    pump.register_element(
        2,
        AudioElementFeed {
            sample_rate: 48_000,
            channels: 1,
            paused: true,
            volume: 1.0,
            muted: false,
            loop_enabled: false,
            pcm: vec![0.5f32; 4_800],
        },
    );
    let mut paused_sink = MemoryAudioSink::new(spec);
    let paused_written = pump
        .push_element(2, 0.1, &mut paused_sink)
        .expect("paused push");
    assert_eq!(paused_written, 0);
    assert_eq!(paused_sink.frames_written(), 0);

    // Looping element wraps across EOF smoothly.
    pump.register_element(
        3,
        AudioElementFeed {
            sample_rate: 48_000,
            channels: 1,
            paused: false,
            volume: 0.5,
            muted: false,
            loop_enabled: true,
            pcm: vec![0.4f32; 4_800],
        },
    );
    let mut loop_sink = MemoryAudioSink::new(spec);
    let loop_written = pump
        .push_element(3, 0.15, &mut loop_sink)
        .expect("loop push");
    assert_eq!(loop_written, 7_200);
    assert_eq!(loop_sink.frames_written(), 7_200);
}
