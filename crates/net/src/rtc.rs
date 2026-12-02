//! Pure-Rust WebRTC network building blocks (M10#3): STUN/TURN (RFC 5389/5766), SDP, SRTP.

pub mod error;
pub mod sdp;
pub mod stun;
pub mod transport;

pub use error::RtcNetError;
pub use sdp::{IceCandidateDesc, MediaSection, SdpType, SessionDescription};
pub use stun::{STUN_MAGIC_COOKIE, StunClass, StunMessage, StunMethod, handle_stun_turn_datagram};
pub use transport::SrtpContext;
