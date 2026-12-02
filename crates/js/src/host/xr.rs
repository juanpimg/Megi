//! Host device adapter trait and value types for WebXR (`navigator.xr`, M10#2).

/// WebXR session mode (`W3C WebXR Device API §3.1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XrSessionMode {
    Inline,
    ImmersiveVr,
    ImmersiveAr,
}

impl XrSessionMode {
    /// Parses a JS WebXR session mode string.
    #[must_use]
    pub fn from_js_name(name: &str) -> Option<Self> {
        match name {
            "inline" => Some(Self::Inline),
            "immersive-vr" => Some(Self::ImmersiveVr),
            "immersive-ar" => Some(Self::ImmersiveAr),
            _ => None,
        }
    }

    /// Canonical JS session mode identifier.
    #[must_use]
    pub fn as_js_name(self) -> &'static str {
        match self {
            Self::Inline => "inline",
            Self::ImmersiveVr => "immersive-vr",
            Self::ImmersiveAr => "immersive-ar",
        }
    }
}

/// Rigid 3D pose (position in meters + unit quaternion orientation `[x, y, z, w]`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct XrPose {
    pub position: [f32; 3],
    pub orientation: [f32; 4],
}

impl Default for XrPose {
    fn default() -> Self {
        Self {
            position: [0.0, 0.0, 0.0],
            orientation: [0.0, 0.0, 0.0, 1.0],
        }
    }
}

/// One eye/display view within an XR frame (`W3C WebXR §8`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct XrViewSpec {
    pub eye: &'static str,
    pub pose: XrPose,
    pub projection_matrix: [f32; 16],
}

/// Frame snapshot sampled from a host [`XrDeviceAdapter`] (`W3C WebXR §6`).
#[derive(Clone, Debug, PartialEq)]
pub struct XrFrameData {
    pub time_ms: f64,
    pub viewer_pose: XrPose,
    pub views: Vec<XrViewSpec>,
}

/// Host XR hardware/emulation backend injected into [`crate::JsRuntime`] (M10#2).
///
/// When no adapter is attached, `navigator.xr` degrades cleanly:
/// `isSessionSupported` resolves `false` and `requestSession` rejects with `NotSupportedError`.
pub trait XrDeviceAdapter: Send + Sync {
    /// Human-readable device name exposed by diagnostics.
    fn device_name(&self) -> &str;

    /// Returns `true` when this device can run sessions in `mode`.
    fn supports_mode(&self, mode: XrSessionMode) -> bool;

    /// Samples poses and views for `frame_index`. Returning `None` stops delivering poses.
    fn next_frame(&self, mode: XrSessionMode, frame_index: u64) -> Option<XrFrameData>;
}
