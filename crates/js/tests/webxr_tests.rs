//! M10#2 TDD tests for WebXR (`navigator.xr`) with host device adapter and `"unsupported"` degradation.

#![cfg(all(feature = "js", feature = "boa-tests"))]

use std::sync::Arc;

use megi_js::runtime::JsRuntime;
use megi_js::{XrDeviceAdapter, XrFrameData, XrPose, XrSessionMode, XrViewSpec};

struct MockVrAdapter;

impl XrDeviceAdapter for MockVrAdapter {
    fn device_name(&self) -> &str {
        "MegiMockHMD/1.0"
    }

    fn supports_mode(&self, mode: XrSessionMode) -> bool {
        matches!(mode, XrSessionMode::ImmersiveVr | XrSessionMode::Inline)
    }

    fn next_frame(&self, mode: XrSessionMode, frame_index: u64) -> Option<XrFrameData> {
        if !self.supports_mode(mode) {
            return None;
        }
        let pose = XrPose {
            position: [1.25, 1.5, -0.5],
            orientation: [0.0, 0.0, 0.0, 1.0],
        };
        let proj = [
            1.0, 0.0, 0.0, 0.0, //
            0.0, 1.0, 0.0, 0.0, //
            0.0, 0.0, -1.0, -1.0, //
            0.0, 0.0, -0.2, 0.0, //
        ];
        Some(XrFrameData {
            time_ms: 16.0 * (frame_index as f64 + 1.0),
            viewer_pose: pose,
            views: vec![
                XrViewSpec {
                    eye: "left",
                    pose: XrPose {
                        position: [1.22, 1.7, -0.5],
                        orientation: [0.0, 0.0, 0.0, 1.0],
                    },
                    projection_matrix: proj,
                },
                XrViewSpec {
                    eye: "right",
                    pose: XrPose {
                        position: [1.28, 1.7, -0.5],
                        orientation: [0.0, 0.0, 0.0, 1.0],
                    },
                    projection_matrix: proj,
                },
            ],
        })
    }
}

#[test]
fn missing_xr_adapter_degrades_to_unsupported() {
    let mut rt = JsRuntime::new().expect("runtime");
    let _ = rt
        .eval(
            "
            var vrSupported = null;
            var sessionErr = '';
            navigator.xr.isSessionSupported('immersive-vr').then(function(ok) {
                vrSupported = ok;
            });
            navigator.xr.requestSession('immersive-vr').then(function() {
                sessionErr = 'unexpected';
            }, function(err) {
                sessionErr = err && err.name ? err.name : String(err);
            });
            ",
            "webxr_unsupported.js",
        )
        .expect("eval unsupported webxr");
    let _ = rt.run_microtasks();
    assert_eq!(rt.eval("String(vrSupported)", "s.js").unwrap(), "false");
    assert_eq!(rt.eval("sessionErr", "e.js").unwrap(), "NotSupportedError");
}

#[test]
fn mock_xr_adapter_delivers_viewer_pose_views_and_end_event() {
    let mut rt = JsRuntime::new().expect("runtime");
    rt.set_xr_device_adapter(Arc::new(MockVrAdapter));

    let _ = rt
        .eval(
            "
            var checks = '';
            var ended = false;
            var vrOk = null;
            var arOk = null;
            navigator.xr.isSessionSupported('immersive-vr').then(function(v) { vrOk = v; });
            navigator.xr.isSessionSupported('immersive-ar').then(function(v) { arOk = v; });
            navigator.xr.requestSession('immersive-vr').then(function(session) {
                session.addEventListener('end', function() { ended = true; });
                session.requestReferenceSpace('local').then(function(refSpace) {
                    session.requestAnimationFrame(function(time, frame) {
                        var pose = frame.getViewerPose(refSpace);
                        var pos = pose.transform.position;
                        checks = [
                            session.mode,
                            time,
                            pos.x,
                            pos.y,
                            pos.z,
                            pos.w,
                            pose.views.length,
                            pose.views[0].eye,
                            pose.views[1].eye
                        ].join(',');
                        session.end();
                    });
                });
            });
            ",
            "webxr_mock.js",
        )
        .expect("eval webxr mock");
    let _ = rt.run_microtasks();

    assert_eq!(rt.eval("String(vrOk)", "vr.js").unwrap(), "true");
    assert_eq!(rt.eval("String(arOk)", "ar.js").unwrap(), "false");
    assert_eq!(
        rt.eval("checks", "c.js").unwrap(),
        "immersive-vr,16,1.25,1.5,-0.5,1,2,left,right"
    );
    assert_eq!(rt.eval("String(ended)", "end.js").unwrap(), "true");
}
