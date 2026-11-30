//! Offline HTTP/3 + QUIC v1 loopback server endpoint for hermetic crate tests (M8).

use std::collections::HashSet;
use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustls::ServerConfig;

use crate::error::FetchError;

use super::frame::{H3Frame, decode_frame, encode_control_stream, encode_frame};
use super::qpack::{decode_header_block, encode_header_block};
use super::quic_frame::QuicFrame;
use super::quic_packet::extract_initial_cids;
use super::quic_session::QuicSession;

/// Parsed HTTP/3 request handed to a test server callback in [`H3ServerEndpoint`].
#[derive(Clone, Debug)]
pub struct H3ServerRequest {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// Offline single-socket UDP/QUIC v1 + HTTP/3 loopback server for integration tests.
pub struct H3ServerEndpoint {
    socket: UdpSocket,
    tls_config: Arc<ServerConfig>,
}

type H3HandlerReply = (u16, Vec<(String, String)>, Vec<u8>);

impl H3ServerEndpoint {
    /// Binds an offline loopback UDP socket on `127.0.0.1:0`.
    pub fn bind_loopback(tls_config: Arc<ServerConfig>) -> Result<Self, FetchError> {
        let socket = UdpSocket::bind("127.0.0.1:0").map_err(FetchError::Io)?;
        Ok(Self { socket, tls_config })
    }

    /// Socket address this server is listening on.
    pub fn local_addr(&self) -> SocketAddr {
        self.socket.local_addr().expect("UDP server local_addr")
    }

    /// Accepts one QUIC v1 connection, serves its HTTP/3 streams until closed or `timeout`.
    pub fn serve_one<F>(&self, timeout: Duration, mut handler: F) -> Result<(), FetchError>
    where
        F: FnMut(&H3ServerRequest) -> H3HandlerReply,
    {
        let _ = self.socket.set_read_timeout(Some(timeout));
        let mut rx_buf = vec![0u8; 65_535];
        let (first_len, peer_addr) = self.socket.recv_from(&mut rx_buf).map_err(FetchError::Io)?;
        let (client_initial_dcid, client_scid) = extract_initial_cids(&rx_buf[..first_len])?;

        let mut session = QuicSession::new_server(
            Arc::clone(&self.tls_config),
            &client_initial_dcid,
            client_scid,
        )?;
        session.process_datagram(&mut rx_buf[..first_len], 8 * 1024 * 1024)?;

        let mut handshake_sent = false;
        let mut control_sent = false;
        let mut handled_streams = HashSet::new();

        let deadline = Instant::now() + timeout;
        loop {
            let mut extra = Vec::new();
            if session.has_application_keys() && !handshake_sent {
                extra.push(QuicFrame::HandshakeDone);
                handshake_sent = true;
            }
            if handshake_sent && !control_sent {
                let ctrl = encode_control_stream(256 * 1024)?;
                extra.push(QuicFrame::Stream {
                    id: 3,
                    offset: 0,
                    fin: false,
                    data: ctrl,
                });
                control_sent = true;
            }
            for pkt in session.emit_packets(&extra)? {
                self.socket
                    .send_to(&pkt, peer_addr)
                    .map_err(FetchError::Io)?;
            }

            for (stream_id, bytes) in session.drain_completed_client_streams(&mut handled_streams) {
                let req = parse_h3_request_stream(&bytes)?;
                let (status, headers, body) = handler(&req);
                let reply = encode_h3_response_stream(status, &headers, &body)?;
                for pkt in session.emit_packets(&[QuicFrame::Stream {
                    id: stream_id,
                    offset: 0,
                    fin: true,
                    data: reply,
                }])? {
                    self.socket
                        .send_to(&pkt, peer_addr)
                        .map_err(FetchError::Io)?;
                }
            }

            if session.is_peer_closed() {
                break;
            }
            if Instant::now() >= deadline {
                return Err(FetchError::Timeout);
            }
            match self.socket.recv_from(&mut rx_buf) {
                Ok((n, src)) if src == peer_addr => {
                    session.process_datagram(&mut rx_buf[..n], 8 * 1024 * 1024)?;
                }
                Ok(_) => continue,
                Err(err)
                    if matches!(
                        err.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    return Err(FetchError::Timeout);
                }
                Err(err) => return Err(FetchError::Io(err)),
            }
        }
        Ok(())
    }
}

fn parse_h3_request_stream(bytes: &[u8]) -> Result<H3ServerRequest, FetchError> {
    let mut pos = 0usize;
    let mut method = "GET".to_owned();
    let mut path = "/".to_owned();
    let mut headers = Vec::new();
    let mut body = Vec::new();
    while pos < bytes.len() {
        let (frame, c) = decode_frame(&bytes[pos..], 16 * 1024 * 1024)?;
        pos += c;
        match frame {
            H3Frame::Headers(block) => {
                for (k, v) in decode_header_block(&block, 256 * 1024)? {
                    if k == ":method" {
                        method = v;
                    } else if k == ":path" {
                        path = v;
                    } else if !k.starts_with(':') {
                        headers.push((k, v));
                    }
                }
            }
            H3Frame::Data(chunk) => body.extend_from_slice(&chunk),
            _ => {}
        }
    }
    Ok(H3ServerRequest {
        method,
        path,
        headers,
        body,
    })
}

fn encode_h3_response_stream(
    status: u16,
    extra: &[(String, String)],
    body: &[u8],
) -> Result<Vec<u8>, FetchError> {
    let mut headers = Vec::with_capacity(1 + extra.len());
    headers.push((":status".to_owned(), status.to_string()));
    for (k, v) in extra {
        headers.push((k.to_ascii_lowercase(), v.clone()));
    }
    let block = encode_header_block(&headers)?;
    let mut out = Vec::new();
    encode_frame(&H3Frame::Headers(block), &mut out)?;
    if !body.is_empty() {
        encode_frame(&H3Frame::Data(body.to_vec()), &mut out)?;
    }
    Ok(out)
}
