//! HTTP/3 client over QUIC v1 (RFC 9000, RFC 9001, RFC 9114, RFC 9204, M8#1).
//!
//! Pure safe Rust (`#![forbid(unsafe_code)]`, 0 new external dependencies) built over
//! `rustls::quic` and `std::net::UdpSocket`, with RFC 9000 varints, RFC 9204 static/literal
//! QPACK (`RIC = 0`), multiplexed client-initiated streams, RFC 7838 `Alt-Svc` parsing, and
//! opt-in fallback into HTTP/2 / HTTP/1.1 inside `crates/net/src/http`.

mod client;
mod frame;
mod qpack;
#[cfg(feature = "tls")]
mod quic_client;
#[cfg(feature = "tls")]
mod quic_frame;
#[cfg(feature = "tls")]
mod quic_packet;
#[cfg(feature = "tls")]
mod quic_session;
#[cfg(feature = "tls")]
mod server;
mod varint;

#[cfg(feature = "tls")]
pub(crate) use client::try_fetch_h3_parts;
pub use client::{H3Headers, H3Limits, H3Request, H3Response, request_h3, request_many_h3};
pub use frame::{H3AltSvc, parse_alt_svc_h3};
pub use qpack::{decode_header_block, encode_header_block};
#[cfg(feature = "tls")]
pub use server::{H3ServerEndpoint, H3ServerRequest};
pub use varint::{MAX_VARINT, decode_varint, encode_varint, varint_len};
