//! Public HTTP/3 request client entry points and configuration types (M8).
//!
//! Leaf layer: never imports `crate::http` so `megi_net`'s internal module graph remains acyclic.

use std::time::Duration;

#[cfg(not(feature = "tls"))]
use crate::error::FetchError;

/// Header list alias `(lowercase_name, value)` for HTTP/3 requests and responses.
pub type H3Headers = Vec<(String, String)>;

/// Size and timeout limits for HTTP/3 requests.
#[derive(Clone, Debug)]
pub struct H3Limits {
    pub connect_timeout: Duration,
    pub read_timeout: Duration,
    pub max_header_bytes: usize,
    pub max_body_bytes: usize,
    pub max_concurrent_streams: usize,
}

impl Default for H3Limits {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_secs(3),
            read_timeout: Duration::from_secs(10),
            max_header_bytes: 64 * 1024,
            max_body_bytes: 16 * 1024 * 1024,
            max_concurrent_streams: 32,
        }
    }
}

/// One outgoing HTTP/3 request over QUIC v1.
#[derive(Clone, Debug)]
pub struct H3Request {
    pub method: String,
    pub scheme: String,
    pub authority: String,
    pub path: String,
    pub headers: H3Headers,
    pub body: Vec<u8>,
}

/// One decoded HTTP/3 response.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct H3Response {
    pub status: u16,
    pub headers: H3Headers,
    pub body: Vec<u8>,
}

#[cfg(feature = "tls")]
mod tls_impl {
    use std::net::{SocketAddr, ToSocketAddrs};
    use std::sync::Arc;

    use rustls::ClientConfig;
    use rustls::pki_types::ServerName;

    use super::{H3Headers, H3Limits, H3Request, H3Response};
    use crate::error::FetchError;
    use crate::h3::frame::{decode_response_stream, encode_request_stream};
    use crate::h3::quic_client::QuicClient;

    /// Executes a single HTTP/3 request over QUIC v1 UDP and waits for completion.
    pub fn request_h3(
        addr: SocketAddr,
        server_name: ServerName<'static>,
        tls_config: Arc<ClientConfig>,
        request: H3Request,
        limits: &H3Limits,
    ) -> Result<H3Response, FetchError> {
        let mut responses = request_many_h3(addr, server_name, tls_config, vec![request], limits)?;
        responses
            .pop()
            .ok_or_else(|| FetchError::Http3("missing HTTP/3 response".into()))
    }

    /// Multiplexes multiple HTTP/3 requests over one QUIC v1 UDP connection.
    pub fn request_many_h3(
        addr: SocketAddr,
        server_name: ServerName<'static>,
        tls_config: Arc<ClientConfig>,
        requests: Vec<H3Request>,
        limits: &H3Limits,
    ) -> Result<Vec<H3Response>, FetchError> {
        if requests.is_empty() {
            return Ok(Vec::new());
        }
        if requests.len() > limits.max_concurrent_streams {
            return Err(FetchError::Http3(
                "HTTP/3 batch exceeds max_concurrent_streams".into(),
            ));
        }

        let mut encoded_streams = Vec::with_capacity(requests.len());
        for req in &requests {
            encoded_streams.push(encode_request_stream(
                &req.method,
                &req.scheme,
                &req.authority,
                &req.path,
                &req.headers,
                &req.body,
            )?);
        }

        let mut client =
            QuicClient::connect(addr, server_name, tls_config, limits.connect_timeout)?;
        let raw_streams = client.exchange_h3(
            &encoded_streams,
            limits.max_header_bytes,
            limits
                .max_body_bytes
                .saturating_add(limits.max_header_bytes)
                .saturating_add(4096),
            limits.read_timeout,
        )?;

        let mut responses = Vec::with_capacity(raw_streams.len());
        for stream_bytes in raw_streams {
            let (status, headers, body) = decode_response_stream(
                &stream_bytes,
                limits.max_header_bytes,
                limits.max_body_bytes,
            )?;
            responses.push(H3Response {
                status,
                headers,
                body,
            });
        }
        Ok(responses)
    }

    /// Best-effort HTTPS HTTP/3 helper returning `(status, headers, body)` for `http::core`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn try_fetch_h3_parts(
        host: &str,
        port: u16,
        authority: &str,
        method: &str,
        target: &str,
        headers: &H3Headers,
        body: &[u8],
        tls_config: Option<Arc<ClientConfig>>,
        limits: &H3Limits,
    ) -> Result<H3Response, FetchError> {
        let addrs: Vec<_> = (host, port)
            .to_socket_addrs()
            .map_err(|err| FetchError::Dns(err.to_string()))?
            .collect();
        if addrs.is_empty() {
            return Err(FetchError::Dns(host.to_owned()));
        }
        let server_name = ServerName::try_from(host.to_owned())
            .map_err(|_| FetchError::Tls(format!("invalid TLS server name `{host}`")))?;
        let client_tls = tls_config.unwrap_or_else(default_h3_client_config);
        let template = H3Request {
            method: method.to_owned(),
            scheme: "https".to_owned(),
            authority: authority.to_owned(),
            path: target.to_owned(),
            headers: headers.clone(),
            body: body.to_vec(),
        };

        let mut last_err = None;
        for addr in addrs {
            match request_h3(
                addr,
                server_name.clone(),
                Arc::clone(&client_tls),
                template.clone(),
                limits,
            ) {
                Ok(resp) => return Ok(resp),
                Err(err @ (FetchError::Connect(_) | FetchError::Io(_) | FetchError::Timeout)) => {
                    last_err = Some(err);
                }
                Err(err) => return Err(err),
            }
        }
        Err(last_err.unwrap_or_else(|| FetchError::Dns(host.to_owned())))
    }

    fn default_h3_client_config() -> Arc<ClientConfig> {
        let roots =
            rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let mut cfg =
            ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_safe_default_protocol_versions()
                .expect("safe TLS versions")
                .with_root_certificates(roots)
                .with_no_client_auth();
        cfg.alpn_protocols = vec![b"h3".to_vec()];
        Arc::new(cfg)
    }
}

#[cfg(feature = "tls")]
pub(crate) use tls_impl::try_fetch_h3_parts;
#[cfg(feature = "tls")]
pub use tls_impl::{request_h3, request_many_h3};

#[cfg(not(feature = "tls"))]
pub fn request_h3(
    _addr: std::net::SocketAddr,
    _server_name: (),
    _tls_config: (),
    _request: H3Request,
    _limits: &H3Limits,
) -> Result<H3Response, FetchError> {
    Err(FetchError::TlsUnsupported)
}

#[cfg(not(feature = "tls"))]
pub fn request_many_h3(
    _addr: std::net::SocketAddr,
    _server_name: (),
    _tls_config: (),
    _requests: Vec<H3Request>,
    _limits: &H3Limits,
) -> Result<Vec<H3Response>, FetchError> {
    Err(FetchError::TlsUnsupported)
}
