//! TDD tests for YT-4: 60 fps `VideoLayerCompositor`, `FramePacer`,
//! direct `Pixmap` video compositing without DOM relayout, and fullscreen letterboxing.

use megi_display::Color;
use megi_raster::Pixmap;
use megi_webview::video_layer::{
    FramePacer, UploadedVideoFrame, VideoLayerCompositor, VideoLayerRect,
};

#[test]
fn frame_pacer_enforces_60fps_cadence() {
    let mut pacer = FramePacer::new(60);
    assert!(pacer.should_present(0));
    pacer.record_presented(0);

    // 8 ms later is well under 16.67 ms interval -> wait/do not re-present yet.
    assert!(!pacer.should_present(8_000_000));
    pacer.record_dropped();
    assert_eq!(pacer.dropped_count(), 1);

    // 17 ms later passes the 16.67 ms threshold.
    assert!(pacer.should_present(17_000_000));
    pacer.record_presented(17_000_000);
    assert_eq!(pacer.presented_count(), 2);
}

#[test]
fn compositor_blits_video_layer_directly_and_supports_fullscreen_letterbox() {
    let mut compositor = VideoLayerCompositor::new(60);
    compositor.register_layer(7, VideoLayerRect::new(10, 20, 4, 2));

    // 2x1 solid red frame uploaded independently of layout/display list.
    let red_rgba = vec![255, 0, 0, 255, 255, 0, 0, 255];
    let frame = UploadedVideoFrame::new(2, 1, 1.0, red_rgba).expect("valid frame");
    assert!(compositor.upload_frame(7, frame));

    let mut canvas = Pixmap::new_with_background(40, 40, Color::new(255, 255, 255, 255));
    let blitted = compositor.composite_onto(&mut canvas);
    assert_eq!(blitted, 1);
    // Inside layer rect (10, 20) -> red; outside (0, 0) -> untouched white background.
    assert_eq!(canvas.pixels[0], Color::new(255, 255, 255, 255));
    assert_eq!(canvas.pixels[20 * 40 + 10], Color::new(255, 0, 0, 255));
    assert_eq!(canvas.pixels[21 * 40 + 13], Color::new(255, 0, 0, 255));

    // Toggle fullscreen on a 40x40 square viewport: 2:1 frame letterboxes at y=[10..30), black bars above/below.
    assert!(compositor.enter_fullscreen(7));
    assert!(compositor.is_fullscreen());
    assert_eq!(compositor.fullscreen_layer(), Some(7));

    compositor.composite_onto(&mut canvas);
    assert_eq!(canvas.pixels[0], Color::new(0, 0, 0, 255));
    assert_eq!(canvas.pixels[20 * 40 + 20], Color::new(255, 0, 0, 255));
    assert_eq!(canvas.pixels[39 * 40 + 39], Color::new(0, 0, 0, 255));

    compositor.exit_fullscreen();
    assert!(!compositor.is_fullscreen());
}
