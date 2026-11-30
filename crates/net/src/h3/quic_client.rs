//! UDP socket transport loop for an HTTP/3 client over QUIC v1.

use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustls::ClientConfig;
use rustls::pki_types::ServerName;

use crate::error::FetchError;

use super::frame::encode_control_stream;
use super::quic_frame::QuicFrame;
use super::quic_session::{INITIAL_MAX_STREAM_DATA, MAX_STREAM_CHUNK, QuicSession};

fn ensure_h3_tls_config(base: Arc<ClientConfig>) -> Arc<ClientConfig> {
    if base.alpn_protocols.iter().any(|p| p == b"h3") {
        return base;
    }
    let mut cloned = (*base).clone();
    cloned.alpn_protocols = vec![b"h3".to_vec()];
    Arc::new(cloned)
}

/// Connected HTTP/3-over-QUIC v1 UDP client session.
pub(crate) struct QuicClient {
    socket: UdpSocket,
    session: QuicSession,
    control_sent: bool,
}

impl QuicClient {
    pub(crate) fn connect(
        addr: SocketAddr,
        server_name: ServerName<'static>,
        tls_config: Arc<ClientConfig>,
        connect_timeout: Duration,
    ) -> Result<Self, FetchError> {
        let bind_addr = if addr.is_ipv6() {
            "[::]:0"
        } else {
            "0.0.0.0:0"
        };
        let socket = UdpSocket::bind(bind_addr).map_err(FetchError::Connect)?;
        socket.connect(addr).map_err(FetchError::Connect)?;
        let _ = socket.set_read_timeout(Some(connect_timeout));
        let _ = socket.set_write_timeout(Some(connect_timeout));

        let mut session = QuicSession::new_client(ensure_h3_tls_config(tls_config), server_name)?;
        let initial_pkts = session.emit_packets(&[])?;
        for pkt in &initial_pkts {
            socket.send(pkt).map_err(FetchError::Io)?;
        }

        let deadline = Instant::now() + connect_timeout;
        let mut rx_buf = vec![0u8; 65_535];
        while !session.is_handshake_ready() {
            if Instant::now() >= deadline {
                return Err(FetchError::Timeout);
            }
            let n = match socket.recv(&mut rx_buf) {
                Ok(n) => n,
                Err(err)
                    if matches!(
                        err.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    return Err(FetchError::Timeout);
                }
                Err(err) => return Err(FetchError::Io(err)),
            };
            session.process_datagram(&mut rx_buf[..n], INITIAL_MAX_STREAM_DATA as usize)?;
            let tx = session.emit_packets(&[])?;
            for pkt in tx {
                socket.send(&pkt).map_err(FetchError::Io)?;
            }
        }

        if session.alpn_protocol() != Some(b"h3".as_slice()) {
            return Err(FetchError::Http3(
                "QUIC server did not negotiate ALPN h3".into(),
            ));
        }

        Ok(Self {
            socket,
            session,
            control_sent: false,
        })
    }

    pub(crate) fn exchange_h3(
        &mut self,
        request_streams: &[Vec<u8>],
        max_header_bytes: usize,
        max_stream_bytes: usize,
        read_timeout: Duration,
    ) -> Result<Vec<Vec<u8>>, FetchError> {
        let _ = self.socket.set_read_timeout(Some(read_timeout));
        if !self.control_sent {
            let ctrl = encode_control_stream(max_header_bytes)?;
            let pkts = self.session.emit_packets(&[QuicFrame::Stream {
                id: 2,
                offset: 0,
                fin: false,
                data: ctrl,
            }])?;
            for pkt in pkts {
                self.socket.send(&pkt).map_err(FetchError::Io)?;
            }
            self.control_sent = true;
        }

        let mut expected_ids = Vec::with_capacity(request_streams.len());
        for (idx, body) in request_streams.iter().enumerate() {
            let id = (idx as u64) * 4;
            expected_ids.push(id);
            let mut offset = 0u64;
            let total_chunks = body.len().div_ceil(MAX_STREAM_CHUNK).max(1);
            for c_idx in 0..total_chunks {
                let start = c_idx * MAX_STREAM_CHUNK;
                let end = (start + MAX_STREAM_CHUNK).min(body.len());
                let slice = if start < body.len() {
                    &body[start..end]
                } else {
                    &[]
                };
                let fin = c_idx + 1 == total_chunks;
                let frame = QuicFrame::Stream {
                    id,
                    offset,
                    fin,
                    data: slice.to_vec(),
                };
                offset += slice.len() as u64;
                let pkts = self.session.emit_packets(&[frame])?;
                for pkt in pkts {
                    self.socket.send(&pkt).map_err(FetchError::Io)?;
                }
            }
        }

        let deadline = Instant::now() + read_timeout;
        let mut rx_buf = vec![0u8; 65_535];
        loop {
            let all_done = expected_ids
                .iter()
                .all(|&id| self.session.is_stream_complete(id));
            if all_done {
                break;
            }
            if self.session.is_peer_closed() || Instant::now() >= deadline {
                return Err(FetchError::Timeout);
            }
            let n = match self.socket.recv(&mut rx_buf) {
                Ok(n) => n,
                Err(err)
                    if matches!(
                        err.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    return Err(FetchError::Timeout);
                }
                Err(err) => return Err(FetchError::Io(err)),
            };
            self.session
                .process_datagram(&mut rx_buf[..n], max_stream_bytes)?;
            let ack_pkts = self.session.emit_packets(&[])?;
            for pkt in ack_pkts {
                let _ = self.socket.send(&pkt);
            }
        }

        if let Ok(close_pkts) = self.session.emit_packets(&[QuicFrame::ConnectionClose {
            error_code: 0,
            reason: String::new(),
        }]) {
            for pkt in close_pkts {
                let _ = self.socket.send(&pkt);
            }
        }

        let mut out = Vec::with_capacity(expected_ids.len());
        for id in expected_ids {
            out.push(self.session.take_stream(id));
        }
        Ok(out)
    }
}
