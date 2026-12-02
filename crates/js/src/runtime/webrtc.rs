//! W3C WebRTC JS API (`RTCPeerConnection`, `RTCDataChannel`, `MediaStreamTrack`, M10#3).

pub(crate) mod globals;
pub(crate) mod media;
pub(crate) mod state;

pub(crate) use globals::install_webrtc_globals;
pub(crate) use state::WebRtcStore;
