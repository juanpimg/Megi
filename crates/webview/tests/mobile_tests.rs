//! M10#5 TDD tests for mobile WebView adapter (`Android` & `iOS` sharing `megi-webview`).

use megi_webview::ClickOutcome;
use megi_webview::mobile::{
    MobileLifecycle, MobilePlatform, MobileViewport, MobileWebView, SafeAreaInsets, TouchEvent,
    TouchOutcome, TouchPhase,
};

#[test]
fn mobile_webview_handles_touch_tap_drag_scroll_soft_keyboard_and_lifecycle() {
    let vp = MobileViewport::new(
        1080,
        2400,
        3.0,
        SafeAreaInsets {
            top_css: 44.0,
            right_css: 0.0,
            bottom_css: 34.0,
            left_css: 0.0,
        },
    )
    .expect("valid mobile viewport");
    assert_eq!(vp.css_width(), 360);
    assert_eq!(vp.css_height(), 800);

    let mut mob = MobileWebView::new(MobilePlatform::Android, vp).expect("create mobile webview");
    let html = "data:text/html,<html><body style='margin:0'><input id='q' value='hi' style='display:block;border:0;padding:0;width:200px;height:40px'><a href='data:text/html,<h1>NextPage</h1>' style='display:block;width:200px;height:40px'>Go</a><div style='height:1500px'>spacer</div></body></html>";
    mob.load(html).expect("load page");
    assert!(mob.current_url().is_some());

    // Frame export returns rendered RGBA8 pixels matching CSS viewport width
    let (w, _h, pixels) = mob.frame_rgba8().expect("rendered frame");
    assert_eq!(w, 360);
    assert!(!pixels.is_empty());

    // Tap input box (y_css ~ 20 -> y_px = 60 at DPR 3.0) and commit IME text
    let _ = mob
        .on_touch(TouchEvent {
            pointer_id: 1,
            phase: TouchPhase::Begin,
            x_px: 60.0,
            y_px: 60.0,
        })
        .unwrap();
    let _ = mob
        .on_touch(TouchEvent {
            pointer_id: 1,
            phase: TouchPhase::End,
            x_px: 60.0,
            y_px: 60.0,
        })
        .unwrap();
    assert!(mob.commit_text("!").expect("commit soft keyboard text"));

    // Vertical touch drag scrolls downward (> 6 CSS px delta -> > 18 px at DPR 3.0)
    mob.on_touch(TouchEvent {
        pointer_id: 2,
        phase: TouchPhase::Begin,
        x_px: 150.0,
        y_px: 600.0,
    })
    .unwrap();
    let drag_out = mob
        .on_touch(TouchEvent {
            pointer_id: 2,
            phase: TouchPhase::Move,
            x_px: 150.0,
            y_px: 300.0,
        })
        .unwrap();
    assert!(matches!(drag_out, TouchOutcome::ScrollChanged(y) if y > 0));
    assert!(mob.scroll_y() > 0.0);
    mob.on_touch(TouchEvent {
        pointer_id: 2,
        phase: TouchPhase::End,
        x_px: 150.0,
        y_px: 300.0,
    })
    .unwrap();

    // Lifecycle transitions pause/resume and preserve active URL under memory pressure
    mob.on_lifecycle(MobileLifecycle::Background);
    assert!(mob.is_paused());
    mob.on_lifecycle(MobileLifecycle::LowMemory);
    assert!(mob.current_url().is_some());
    mob.on_lifecycle(MobileLifecycle::Foreground);
    assert!(!mob.is_paused());

    // Tap link on fresh iOS viewport (y_css = 60 -> y_px = 120 at DPR 2.0) navigates
    let ios_vp = MobileViewport::new(780, 1688, 2.0, SafeAreaInsets::default()).unwrap();
    let mut ios = MobileWebView::new(MobilePlatform::Ios, ios_vp).unwrap();
    ios.load(html).unwrap();
    ios.on_touch(TouchEvent {
        pointer_id: 1,
        phase: TouchPhase::Begin,
        x_px: 40.0,
        y_px: 120.0,
    })
    .unwrap();
    let tap = ios
        .on_touch(TouchEvent {
            pointer_id: 1,
            phase: TouchPhase::End,
            x_px: 40.0,
            y_px: 120.0,
        })
        .unwrap();
    assert!(matches!(
        tap,
        TouchOutcome::Click(ClickOutcome::Navigated(_))
    ));
}
