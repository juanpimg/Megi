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

    assert!(!pacer.should_present(8_000_000));
    pacer.record_dropped();
    assert_eq!(pacer.dropped_count(), 1);

    assert!(pacer.should_present(17_000_000));
    pacer.record_presented(17_000_000);
    assert_eq!(pacer.presented_count(), 2);
}

#[test]
fn compositor_blits_video_layer_directly_and_supports_fullscreen_letterbox() {
    let mut compositor = VideoLayerCompositor::new(60);
    compositor.register_layer(7, VideoLayerRect::new(10, 20, 4, 2));

    let red_rgba = vec![255, 0, 0, 255, 255, 0, 0, 255];
    let frame = UploadedVideoFrame::new(2, 1, 1.0, red_rgba).expect("valid frame");
    assert!(compositor.upload_frame(7, frame));

    let mut canvas = Pixmap::new_with_background(40, 40, Color::new(255, 255, 255, 255));
    let blitted = compositor.composite_onto(&mut canvas);
    assert_eq!(blitted, 1);

    assert_eq!(canvas.pixels[0], Color::new(255, 255, 255, 255));
    assert_eq!(canvas.pixels[20 * 40 + 10], Color::new(255, 0, 0, 255));
    assert_eq!(canvas.pixels[21 * 40 + 13], Color::new(255, 0, 0, 255));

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
