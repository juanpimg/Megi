//! Public HTTP/2 request/response types, priorities and client limits.

use crate::body::RequestBody;
use crate::error::FetchError;

use super::{DEFAULT_MAX_FRAME_SIZE, h2_error};

/// A minimal HTTP/2 response: status, headers (lowercased) and buffered body.
#[derive(Debug)]
pub struct H2Response {
    pub status: u16,
    pub reason: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,

    pub trailers: Vec<(String, String)>,

    pub pushed: Vec<H2PushedResponse>,
}

/// One server-pushed HTTP/2 response (RFC 9113 §8.4).
#[derive(Clone, Debug)]
pub struct H2PushedResponse {
    /// Absolute URL reconstructed from the `PUSH_PROMISE` pseudo-headers
    /// (`:scheme://:authority:path`).
    pub url: String,

    pub status: u16,

    pub reason: String,

    pub headers: Vec<(String, String)>,

    pub body: Vec<u8>,
    /// Effective push weight (1..=256): explicit PUSH_PROMISE PRIORITY weight when
    /// present, otherwise the HTTP default (16). Results are ordered by descending
    /// weight (FIFO for equal weights) when [`PushPriority::ServerWeights`] is used.
    pub weight: u16,

    pub promise_order: usize,
}

pub type DataCallback<'a> = &'a mut dyn FnMut(&[u8]) -> Result<(), FetchError>;

/// Stream priority (RFC 9113 §5.3): weight 1..=256, `depends_on` stream id
/// (0 = root) and the exclusive bit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Priority {
    pub depends_on: u32,
    pub weight: u16,
    pub exclusive: bool,
}

/// One multiplexable HTTP/2 request (GET/POST/PUT/... with an optional body).
pub struct H2Request {
    /// HTTP method (sent as `:method`; uppercased and token-validated).
    pub method: String,

    pub scheme: String,

    pub authority: String,

    pub target: String,

    pub extra_headers: Vec<(String, String)>,

    pub body: Option<RequestBody>,

    pub priority: Option<Priority>,

    pub trailers: Vec<(String, String)>,
}

impl H2Request {
    pub fn get(
        scheme: &str,
        authority: &str,
        target: &str,
        extra_headers: &[(String, String)],
    ) -> Self {
        Self::new("GET", scheme, authority, target, extra_headers, None)
    }

    pub fn new(
        method: &str,
        scheme: &str,
        authority: &str,
        target: &str,
        extra_headers: &[(String, String)],
        body: Option<Vec<u8>>,
    ) -> Self {
        Self::new_with_body(
            method,
            scheme,
            authority,
            target,
            extra_headers,
            body.map(RequestBody::Bytes),
        )
    }

    pub fn new_with_body(
        method: &str,
        scheme: &str,
        authority: &str,
        target: &str,
        extra_headers: &[(String, String)],
        body: Option<RequestBody>,
    ) -> Self {
        Self {
            method: method.to_owned(),
            scheme: scheme.to_owned(),
            authority: authority.to_owned(),
            target: target.to_owned(),
            extra_headers: extra_headers.to_vec(),
            body,
            priority: None,
            trailers: Vec::new(),
        }
    }

    pub fn with_body(mut self, body: RequestBody) -> Self {
        self.body = Some(body);
        self
    }

    /// Sets the stream priority (weight 1..=256; invalid values fail the request
    /// with a typed HTTP/2 error).
    pub fn with_priority(mut self, priority: Priority) -> Self {
        self.priority = Some(priority);
        self
    }

    pub fn with_trailers(mut self, trailers: &[(String, String)]) -> Self {
        self.trailers = trailers.to_vec();
        self
    }

    pub(super) fn clone_bytes_only(&self) -> Result<Self, FetchError> {
        let body =
            match &self.body {
                Some(body) => Some(body.try_clone().ok_or_else(|| {
                    h2_error("streaming request bodies require request_many_owned")
                })?),
                None => None,
            };
        Ok(Self {
            method: self.method.clone(),
            scheme: self.scheme.clone(),
            authority: self.authority.clone(),
            target: self.target.clone(),
            extra_headers: self.extra_headers.clone(),
            body,
            priority: self.priority,
            trailers: self.trailers.clone(),
        })
    }
}

impl std::fmt::Debug for H2Request {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("H2Request")
            .field("method", &self.method)
            .field("scheme", &self.scheme)
            .field("authority", &self.authority)
            .field("target", &self.target)
            .field("body", &self.body)
            .field("priority", &self.priority)
            .field("trailers", &self.trailers)
            .finish()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PushPriority {
    #[default]
    ServerWeights,

    Fifo,
}

/// Client-side limits for HTTP/2 exchanges.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_frame_size: u32,

    pub max_header_block: usize,

    pub max_header_list_size: usize,

    pub max_body: usize,

    pub max_concurrent_streams: usize,

    pub initial_window_size: u32,

    pub max_request_body: usize,

    pub enable_server_push: bool,

    pub max_pushed_resources: usize,

    pub max_pushed_body: usize,

    pub max_pushed_total: usize,

    pub pushed_priority: PushPriority,
    /// Allow the HTTP/1.1 `Upgrade: h2c` handshake in `h2c_request`.
    pub allow_h2c: bool,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_frame_size: DEFAULT_MAX_FRAME_SIZE,
            max_header_block: crate::h2::MAX_HEADER_BLOCK_BYTES,
            max_header_list_size: crate::h2::hpack::DEFAULT_MAX_HEADER_LIST_SIZE,
            max_body: 16 * 1024 * 1024,
            max_concurrent_streams: 8,
            initial_window_size: 65_535,
            max_request_body: 16 * 1024 * 1024,
            enable_server_push: false,
            max_pushed_resources: 8,
            max_pushed_body: 1024 * 1024,
            max_pushed_total: 4 * 1024 * 1024,
            pushed_priority: PushPriority::default(),
            allow_h2c: false,
        }
    }
}
