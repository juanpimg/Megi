//! Error types for WebRTC network protocols (M10#3).

use core::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RtcNetError {
    InvalidPacket(&'static str),
    FingerprintMismatch,
    UnsupportedMethod(u16),
    InvalidSdp(String),
    AuthFailed,
    ReplayDetected,
}

impl fmt::Display for RtcNetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPacket(msg) => write!(f, "invalid RTC packet: {msg}"),
            Self::FingerprintMismatch => f.write_str("STUN FINGERPRINT CRC32 mismatch"),
            Self::UnsupportedMethod(m) => write!(f, "unsupported STUN/TURN method: {m:#x}"),
            Self::InvalidSdp(msg) => write!(f, "invalid SDP: {msg}"),
            Self::AuthFailed => f.write_str("SRTP authentication tag mismatch"),
            Self::ReplayDetected => f.write_str("SRTP replay sequence rejected"),
        }
    }
}

impl std::error::Error for RtcNetError {}
