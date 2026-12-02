//! STUN UDP Binding client and its typed errors.

use super::*;
use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::time::Duration;

/// Errors produced by [`binding_request`].
#[derive(Debug)]
pub enum ClientError {
    /// The UDP socket could not be created, sent or read.
    Io(io::Error),
    /// The response was not a valid STUN message.
    Stun(StunError),
    /// The response was a STUN error response.
    Server(u16, String),
    /// The response did not carry a mapped address.
    MissingMappedAddress,
    /// The transaction ID did not match the request (RFC 5389 §7.3.3).
    TransactionMismatch,
}

impl std::fmt::Display for ClientError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "STUN UDP error: {error}"),
            Self::Stun(error) => write!(formatter, "invalid STUN response: {error}"),
            Self::Server(code, reason) => write!(formatter, "STUN error {code}: {reason}"),
            Self::MissingMappedAddress => {
                formatter.write_str("STUN response has no mapped address")
            }
            Self::TransactionMismatch => formatter.write_str("STUN transaction ID mismatch"),
        }
    }
}

impl std::error::Error for ClientError {}

/// Sends one STUN Binding request to `server` and returns the server-reflexive address.
///
/// The socket binds to an ephemeral local port and waits at most `timeout`. A loopback test
/// server can answer with [`Message::binding_success`].
pub fn binding_request(
    server: SocketAddr,
    timeout: Duration,
) -> Result<(SocketAddr, SocketAddr), ClientError> {
    let socket = UdpSocket::bind(("0.0.0.0", 0)).map_err(ClientError::Io)?;
    socket
        .set_read_timeout(Some(timeout))
        .map_err(ClientError::Io)?;
    let transaction_id = transaction_id_from_clock();
    let request = Message::binding_request(transaction_id);
    socket
        .send_to(&request.encode(), server)
        .map_err(ClientError::Io)?;
    let mut buffer = [0u8; 1500];
    let (len, _) = socket.recv_from(&mut buffer).map_err(ClientError::Io)?;
    let response = Message::decode(&buffer[..len]).map_err(ClientError::Stun)?;
    if response.transaction_id != transaction_id {
        return Err(ClientError::TransactionMismatch);
    }
    if response.class == Class::Error {
        let (code, reason) = response.error_code().unwrap_or((0, String::new()));
        return Err(ClientError::Server(code, reason));
    }
    let mapped = response
        .mapped_address()
        .ok_or(ClientError::MissingMappedAddress)?;
    let local = socket.local_addr().map_err(ClientError::Io)?;
    Ok((mapped, local))
}

fn transaction_id_from_clock() -> [u8; 12] {
    // A per-process counter plus the clock is enough for a 96-bit test/ICE transaction ID;
    // the ID only needs to be unique for the exchange.
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let counter = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or(0);
    let mut id = [0u8; 12];
    id[..8].copy_from_slice(&nanos.to_be_bytes());
    id[8..].copy_from_slice(&counter.to_be_bytes()[4..]);
    id
}
