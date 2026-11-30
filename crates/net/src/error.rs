//! Typed error types for the `net` crate.
//!
//! The crate never panics on malformed input: every fallible operation returns one of the
//! enums below ([`UrlError`], [`FetchError`], [`LoadError`]). Callers can pattern-match to
//! decide between retrying, falling back or surfacing a network error to the page.

use std::fmt;
use std::io;
use std::path::PathBuf;

/// Errors produced while parsing or resolving a URL (WHATWG URL subset).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UrlError {
    /// The input was empty after stripping ASCII whitespace and C0 controls.
    EmptyInput,
    /// The input has no `scheme:` prefix and cannot be parsed as an absolute URL.
    MissingScheme,
    /// A special-scheme URL (`http`/`https`) had no host.
    MissingHost,
    /// The scheme is syntactically valid but not supported by this crate subset.
    UnsupportedScheme(String),
    /// The host is malformed or contains forbidden characters / non-ASCII labels.
    InvalidHost(String),
    /// The port is not a decimal number in `0..=65535`, or is used with `file:`.
    InvalidPort(String),
}

impl fmt::Display for UrlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyInput => write!(f, "URL is empty"),
            Self::MissingScheme => write!(f, "URL has no scheme"),
            Self::MissingHost => write!(f, "URL has no host"),
            Self::UnsupportedScheme(scheme) => write!(f, "unsupported URL scheme `{scheme}`"),
            Self::InvalidHost(host) => write!(f, "invalid URL host `{host}`"),
            Self::InvalidPort(port) => write!(f, "invalid URL port `{port}`"),
        }
    }
}

impl std::error::Error for UrlError {}

/// Errors produced while fetching a resource over the network or the filesystem.
#[derive(Debug)]
pub enum FetchError {
    /// The URL scheme cannot be fetched by this crate (`ftp:`, `blob:`, ...).
    UnsupportedScheme(String),
    /// The URL is `https:` but this crate was built without the `tls` feature.
    ///
    /// The default feature set enables TLS; this variant is only produced by
    /// `cargo build --no-default-features`.
    TlsUnsupported,
    /// The TLS handshake failed: certificate validation (unknown issuer, expired,
    /// hostname mismatch), protocol negotiation or record-layer I/O.
    ///
    /// The payload is a human-readable reason produced by `rustls`; it is for
    /// diagnostics, not for programmatic matching.
    Tls(String),
    /// DNS resolution of the host failed.
    Dns(String),
    /// The TCP connection could not be established (all resolved addresses failed).
    Connect(io::Error),
    /// Reading/writing the TCP stream failed.
    Io(io::Error),
    /// The socket timed out (connect or read).
    Timeout,
    /// The HTTP response is malformed (status line, header syntax, chunk framing, ...).
    InvalidResponse(String),
    /// An HTTP/2 protocol error: bad frame, invalid HPACK block, unexpected stream
    /// state, GOAWAY/RST_STREAM with an error code, or a connection that ended
    /// before the response was complete.
    Http2(String),
    /// An HTTP/3 or QUIC v1 transport/framing protocol error (RFC 9000/9001/9114/9204).
    Http3(String),
    /// The request body exceeded the configured cap.
    RequestBodyTooLarge,
    /// Request-body producer / streaming failure (aborts the upload).
    RequestBody(String),
    /// A caller-supplied request header is malformed or owned by the browser (for example
    /// `Host`, `Content-Length` or a value containing CR/LF). The request is not sent.
    InvalidRequestHeader(String),
    /// The response headers exceeded [`crate::http::FetchOptions::max_header_bytes`].
    HeadersTooLarge,
    /// The response body exceeded [`crate::http::FetchOptions::max_response_bytes`].
    ResponseTooLarge,
    /// The peer closed the connection before the declared body was complete.
    BodyIncomplete,
    /// The redirect chain exceeded [`crate::http::FetchOptions::max_redirects`].
    TooManyRedirects,
    /// A redirect response had no usable `Location` header.
    RedirectWithoutLocation,
    /// The `Location` header could not be resolved against the current URL.
    InvalidRedirect(UrlError),
    /// A `3xx` redirect was encountered when [`crate::RedirectMode::Error`] was configured (#1536).
    RedirectDisallowed(u16),
    /// A redirect attempted to downgrade `https:` to `http:` (#1536).
    HttpsDowngradeBlocked(String),
    /// A `file:` URL pointed at a path that does not exist.
    FileNotFound(PathBuf),
    /// A `file:` URL pointed at a path without read permission.
    FilePermissionDenied(PathBuf),
    /// A `file:` URL pointed at something that is not a regular file (directory, FIFO,
    /// device, socket). Opening a FIFO blocks until a writer appears and a device never
    /// reaches end-of-file, so such paths are rejected before they are read (#307).
    FileNotRegular(PathBuf),
    /// Reading the local file failed for another I/O reason.
    FileIo(io::Error),
    /// A `file:` URL was requested by a loader that may not read local files.
    ///
    /// The renderer disables local-file access for documents that are not themselves
    /// `file:`, so a remote page cannot read the filesystem through a subresource.
    FileAccessBlocked,
    /// An insecure `http:` subresource was blocked because the document is `https:`
    /// (mixed content, #1528).
    MixedContentBlocked(String),
    /// A `file:` URL used a non-local host (only `file:///...` is supported).
    UnsupportedFileHost(String),
    /// A `data:` URL is malformed (bad mediatype, invalid base64, ...).
    InvalidDataUrl(String),
    /// A `Range`/`Content-Range` operation failed (invalid or unsatisfiable range).
    InvalidRange(String),
    /// A `304 Not Modified` response arrived without a cached representation to
    /// revalidate (e.g. the cache was cleared, or the server misbehaves).
    UnconditionalNotModified,
    /// A CORS check failed: the response is cross-origin and its
    /// `Access-Control-Allow-Origin`/`Access-Control-Allow-Credentials` (or a preflight's
    /// `Access-Control-Allow-Methods`/`Access-Control-Allow-Headers`) does not authorize
    /// the request. The payload is a human-readable reason.
    Cors(String),
    /// The response declared a `Content-Encoding` this crate does not support (e.g. `br`,
    /// `zstd`) or stacked encodings (`gzip, br`).
    ContentEncoding(String),
    /// Decoding a compressed response body failed: malformed gzip/DEFLATE stream,
    /// CRC-32/ISIZE mismatch or invalid zlib trailer.
    Decompression(String),
    /// Decompression exceeded the anti-bomb caps configured in
    /// [`crate::http::FetchOptions`] (decompressed size and/or compression ratio).
    DecompressionLimit {
        /// Configured maximum decompressed size in bytes.
        max_output: usize,
        /// Configured maximum compression ratio (`decompressed / compressed`).
        max_ratio: u64,
    },
    /// A proxy answered `407 Proxy Authentication Required` (wrong/missing credentials).
    ProxyAuthRequired(String),
    /// The proxy refused or malformed a `CONNECT` tunnel (non-200 status or bad reply).
    ProxyConnect(String),
    /// The proxy tunnel broke after `CONNECT` succeeded (closed/broken TLS-over-tunnel).
    ProxyTunnel(String),
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedScheme(scheme) => write!(f, "unsupported fetch scheme `{scheme}`"),
            Self::TlsUnsupported => {
                write!(
                    f,
                    "https requires the `tls` feature (build with --features tls)"
                )
            }
            Self::Tls(reason) => write!(f, "TLS failure: {reason}"),
            Self::Dns(host) => write!(f, "DNS resolution failed for `{host}`"),
            Self::Connect(err) => write!(f, "TCP connect failed: {err}"),
            Self::Io(err) => write!(f, "HTTP I/O error: {err}"),
            Self::Timeout => write!(f, "network operation timed out"),
            Self::InvalidResponse(reason) => write!(f, "malformed HTTP response: {reason}"),
            Self::Http2(reason) => write!(f, "HTTP/2 error: {reason}"),
            Self::Http3(reason) => write!(f, "HTTP/3 error: {reason}"),
            Self::RequestBodyTooLarge => write!(f, "request body too large"),
            Self::RequestBody(reason) => write!(f, "request body failed: {reason}"),
            Self::InvalidRequestHeader(reason) => {
                write!(f, "invalid request header: {reason}")
            }
            Self::HeadersTooLarge => write!(f, "HTTP response headers are too large"),
            Self::ResponseTooLarge => write!(f, "HTTP response body is too large"),
            Self::BodyIncomplete => write!(f, "HTTP response body ended prematurely"),
            Self::TooManyRedirects => write!(f, "too many HTTP redirects"),
            Self::RedirectWithoutLocation => {
                write!(f, "redirect response without a Location header")
            }
            Self::InvalidRedirect(err) => write!(f, "invalid redirect target: {err}"),
            Self::RedirectDisallowed(status) => {
                write!(f, "redirect ({status}) disallowed by redirect policy")
            }
            Self::HttpsDowngradeBlocked(url) => {
                write!(
                    f,
                    "blocked mixed content: insecure HTTPS-to-HTTP redirect to `{url}`"
                )
            }
            Self::FileNotFound(path) => write!(f, "file not found: {}", path.display()),
            Self::FilePermissionDenied(path) => {
                write!(f, "permission denied reading file: {}", path.display())
            }
            Self::FileNotRegular(path) => {
                write!(
                    f,
                    "file URL does not name a regular file: {}",
                    path.display()
                )
            }
            Self::FileIo(err) => write!(f, "file I/O error: {err}"),
            Self::FileAccessBlocked => {
                f.write_str("local file access is blocked for this document")
            }
            Self::MixedContentBlocked(url) => {
                write!(f, "mixed content: blocked insecure request to `{url}`")
            }
            Self::UnsupportedFileHost(host) => {
                write!(f, "file: URLs can only name the local host, got `{host}`")
            }
            Self::InvalidDataUrl(reason) => write!(f, "invalid data: URL: {reason}"),
            Self::InvalidRange(reason) => write!(f, "invalid byte range: {reason}"),
            Self::UnconditionalNotModified => {
                write!(f, "received 304 Not Modified without a cached response")
            }
            Self::Cors(reason) => write!(f, "CORS check failed: {reason}"),
            Self::ContentEncoding(reason) => write!(f, "unsupported content encoding: {reason}"),
            Self::Decompression(reason) => write!(f, "decompression failed: {reason}"),
            Self::DecompressionLimit {
                max_output,
                max_ratio,
            } => write!(
                f,
                "decompression exceeded anti-bomb limits (max {max_output} bytes, ratio {max_ratio}:1)"
            ),
            Self::ProxyAuthRequired(proxy) => {
                write!(f, "proxy `{proxy}` requires authentication (407)")
            }
            Self::ProxyConnect(reason) => write!(f, "proxy CONNECT failed: {reason}"),
            Self::ProxyTunnel(reason) => write!(f, "proxy tunnel failed: {reason}"),
        }
    }
}

impl std::error::Error for FetchError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Connect(err) | Self::Io(err) | Self::FileIo(err) => Some(err),
            Self::InvalidRedirect(err) => Some(err),
            _ => None,
        }
    }
}

/// Errors produced by [`crate::ResourceLoader::load`].
#[derive(Debug)]
pub enum LoadError {
    /// The input string could not be parsed as a URL.
    Url(UrlError),
    /// Fetching the resource (network, filesystem or decoding) failed.
    Fetch(FetchError),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Url(err) => write!(f, "{err}"),
            Self::Fetch(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for LoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Url(err) => Some(err),
            Self::Fetch(err) => Some(err),
        }
    }
}

impl From<UrlError> for LoadError {
    fn from(err: UrlError) -> Self {
        Self::Url(err)
    }
}

impl From<FetchError> for LoadError {
    fn from(err: FetchError) -> Self {
        Self::Fetch(err)
    }
}
