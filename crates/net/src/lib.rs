//! # Megi Network (`net`) — Phase 5 bootstrap
//!
//! WHATWG Fetch / resource-loading pipeline slice: URL parsing, HTTP/1.1 with TLS
//! 1.2/1.3 (`https:`), a real HTTP cache, `data:` URLs, `file://` access, MIME type
//! sniffing and a [`ResourceLoader`]. A minimal `ws://` WebSocket client (HTTP Upgrade +
//! masked text frames) is available through [`WebSocket`] (#1534).
//!
//! ## Scope (what this crate does today)
//!
//! - **[`url`]**: WHATWG URL *subset* parser: `http`, `https` and `file` schemes;
//!   userinfo, domain / IPv4 / bracketed IPv6 hosts, default ports, path normalization
//!   (`.` / `..`), query and fragment, percent-encoding for the WHATWG encode sets, and
//!   [`Url::join`] relative resolution.
//! - **[`http`]**: blocking HTTP/1.1 `GET` over [`std::net::TcpStream`], **TLS 1.2/1.3**
//!   for `https:` with `rustls` + `webpki-roots` (feature `tls`, default on; SNI and
//!   certificate/hostname validation, [`FetchError::Tls`] on failure), connect/read
//!   timeouts, `Content-Length` and `Transfer-Encoding: chunked` bodies, redirects
//!   (301/302/303/307/308) with a limit, response/header size caps.
//! - **[`data`]**: RFC 2397 `data:` URL decoding (mediatype defaults, `;base64` via the
//!   crate's own codec, percent-decoding of raw payloads).
//! - **[`cache`]**: RFC 9111-subset cache policy (`Cache-Control` `max-age`/`no-store`/
//!   `no-cache`, `Expires`, `ETag`/`Last-Modified`, `Vary`, `304` revalidation).
//! - **[`mod@file`]**: `file://` URL → local file bytes (percent-decoded path).
//! - **[`mime`]**: WHATWG MIME Sniffing §5 subset (HTML sniffing, common image/document
//!   signatures, SVG/XML/CSS/JSON heuristics, binary-vs-text fallback) and
//!   [`mime::resolve_content_type`].
//! - **[`h2`]**: **HTTP/2 MVP client** (feature `tls`): ALPN `h2` negotiation on
//!   the existing `rustls` transport, HPACK (static/dynamic tables, Huffman),
//!   framing (HEADERS/CONTINUATION, DATA, SETTINGS, WINDOW_UPDATE, PING,
//!   RST_STREAM, GOAWAY), one GET at a time, with a transparent fallback to the
//!   HTTP/1.1 client when the server negotiates `http/1.1` (or for non-GET
//!   methods). Limits: no multiplexing, no server push, no full flow control.
//! - **[`stun`]**: STUN (RFC 5389/8489) message codec — method/class encoding, transaction
//!   IDs, padded attributes, `XOR-MAPPED-ADDRESS` (IPv4/IPv6), `MESSAGE-INTEGRITY`
//!   (HMAC-SHA1), `FINGERPRINT` (CRC-32) and a UDP Binding client. It is the ICE/WebRTC
//!   foundation for M10; tests include the RFC 5769 sample request/response and a loopback
//!   Binding exchange.
//! - **[`loader`]**: [`ResourceLoader`] with the HTTP cache (freshness, conditional
//!   revalidation, `Vary`) that dispatches to `http`/`https`/`file`/`data`, returning
//!   [`loader::Resource`] values (URL + bytes + resolved content type).
//! - **[`cookies`]**: RFC 6265 subset [`CookieJar`] (domain/path/secure/httpOnly/expiry,
//!   `Set-Cookie` parsing, `Cookie` request header) integrated optionally through
//!   [`FetchOptions::cookie_jar`](http::FetchOptions::cookie_jar). `SameSite` enforcement
//!   and a reduced Public Suffix List are covered in the "Browser features" section below.
//! - **[`cors`]**: CORS subset: [`Origin`], response validation with
//!   `Access-Control-Allow-Origin`/`-Credentials`, preflight (`OPTIONS`) validation and
//!   [`http::preflight`], enabled by [`FetchOptions::origin`](http::FetchOptions::origin).
//!   Same-origin/absent-origin requests keep the previous no-policy behaviour.
//! - **[`compression`]**: `Content-Encoding: gzip`/`deflate` decoding (RFC 1952 /
//!   RFC 1950/1951) on top of the shared, dependency-free inflater from the `image`
//!   crate, with anti-bomb caps on the decompressed size (64 MiB) and compression ratio
//!   (1000:1), typed errors, and `Accept-Encoding: gzip` negotiation enabled by default
//!   (disable with [`AcceptEncoding::Identity`]).
//!
//! ## TLS policy (feature `tls`, default on)
//!
//! The trust anchors are the **webpki-roots** Mozilla bundle (compiled in, no system
//! store, no network at startup). Servers are validated against the URL hostname and
//! chain; failures map to [`FetchError::Tls`]. Applications with a private CA inject a
//! `rustls::ClientConfig` through [`http::FetchOptions::tls_config`]. With
//! `--no-default-features` the `tls` feature is off and `https:` yields
//! [`FetchError::TlsUnsupported`].
//!
//! ## Deliberate limitations / next steps (Phase 5 continuation)
//!
//! - HTTP/2 (`h2`) supports multiplexed requests with connection/stream flow control,
//!   SETTINGS, request bodies (bytes or streaming with backpressure), response trailers,
//!   interim `100 Continue`, stream priorities and opt-in server-push cancellation; `h2c`
//!   upgrade is opt-in (`Limits::allow_h2c`) and HTTP/1.1 remains the fallback. Streaming
//!   uploads for h1 use chunked transfer (`fetch_with_request_body`); streaming bodies are
//!   single-shot (a 307/308 redirect cannot replay them).
//!   CORS is the subset described in [`cors`] (no preflight caching, no
//!   `Access-Control-Expose-Headers`).
//! - Compression covers only single `gzip`/`deflate` codings (no `br`/`zstd`, no stacked
//!   encodings) and buffers the whole body before decoding. The inflater is the `image`
//!   crate's std-only codec; extracting it into a dedicated crate is a documented
//!   follow-up. No IDNA / non-ASCII host names (rejected with
//!   [`UrlError::InvalidHost`]), no `ftp:`/`blob:` schemes. WebSocket (`ws://`,
//!   RFC 6455 framing/handshake, JS `WebSocket` class over a host transport; `wss://`
//!   rejected until TLS is wired, #1534) is partial.
//! - The URL parser is a *subset*: `` and whitespace handling follow the spec, but odd
//!   legacy forms (e.g. `http:/foo`, Windows `file:` drive letters, octal/hex IPv4) are
//!   rejected or simplified. Existing percent-escape sequences are preserved verbatim
//!   rather than re-encoded.
//! - `file://` paths are treated as UTF-8 Unix paths.
//! - HTTP response bodies are buffered fully in memory (capped by
//!   [`http::FetchOptions::max_response_bytes`]); streaming will arrive with the tile/
//!   image pipeline.
//!
//! ## Tests and network policy
//!
//! The test suite is **fully offline**: every HTTP test starts its own
//! `TcpListener` on `127.0.0.1:0` and serves hand-written HTTP responses, and `file://`
//! tests use temporary files. There are no sleeps (beyond short socket timeouts used as a
//! safety net) and no external connections, so `cargo test -p megi-net` passes in CI without
//! network access.
//!
//! ## Browser features (R109)
//!
//! - **Cookies**: `SameSite=Strict|Lax|None` (None requires `Secure`), enforced through an
//!   approximate [`RequestSite`] model (same-site / cross-site top-level navigation /
//!   cross-site subresource) using a **reduced PSL** ([`psl`]) that also rejects domain
//!   cookies scoped to public suffixes; missing `SameSite` defaults to `Lax`.
//! - **Referrer policy**: all eight [`ReferrerPolicy`] variants, parsed from the response
//!   header ([`Response::referrer_policy`]) or `<meta name="referrer">`
//!   ([`ReferrerPolicy::from_meta_html`]); [`ReferrerConfig`] on [`FetchOptions::referrer`]
//!   makes every HTTP(S) hop send a policy-computed `Referer` (`https`→`http` downgrades
//!   blocked per policy; render should install it once the document is fetched).
//! - **Streaming and push priority**: [`http::fetch_streaming`] delivers identity /
//!   chunked bodies incrementally (redirects/cookies resolved first; compressed bodies
//!   are buffered then decoded); HTTP/2 pushes are ordered by PUSH_PROMISE PRIORITY
//!   weight with the cap keeping the best ones (`h2::client::PushPriority`).
//! - **Proxies**: [`ProxyConfig`] (+ [`ProxyConfig::from_env`]) and
//!   [`http::FetchOptions::proxy`] route `http:` targets through absolute-form requests
//!   and `https:` targets through a validated `CONNECT` tunnel (Basic auth from proxy
//!   URL userinfo, `no_proxy` host/suffix/IP/port matching). Additionally:
//!   **SOCKS5** (`ProxyConfig::socks`, RFC 1928 CONNECT, no-auth or username/password
//!   RFC 1929) and **PAC** (`ProxyConfig::pac_url`, feature `pac`: evaluates
//!   `FindProxyForURL(url, host)` with the JS runtime and caches per full target URL for 5 min).
//!   HTTP proxy connections are pooled per proxy origin (cap 4, idle timeout).
//!   `https:` proxies still only forward `http:` targets (no nested TLS); PAC without
//!   the feature falls back to the static proxy/direct connection.
//! - **HTTP/1.0**: responses may be `HTTP/1.0` (version detected from the status line);
//!   keep-alive is off by default and requires an explicit `Connection: keep-alive`
//!   (only then is the connection pooled); request lines can be forced to HTTP/1.0
//!   with [`http::FetchOptions::force_http10`] (no chunked request bodies/trailers).
//! - **Ranges**: [`ByteRange`] parsing/serialization and [`ContentRange`] response parsing;
//!   [`FetchOptions::range`] sends `Range: bytes=...` (single range only) and
//!   [`ResourceLoader::load_range`] performs a one-shot partial load (HTTP `206`, plus
//!   local slicing of `file:`/`data:` resources; no `If-Range`/resume/streaming).
//! - **Cache-Control**: `no-cache` vs `must-revalidate` are distinguished,
//!   `s-maxage`/`Age`/`Expires` feed [`CachePolicy::freshness_lifetime`] (Age subtracted),
//!   and conditional revalidation (`ETag`/`Last-Modified`) keeps working unchanged.
//!
//! Limits: the PSL is curated (not the full list), the top-level navigation model is
//! approximate, no HTTP/2 or streaming, and range requests bypass the HTTP cache.

#![forbid(unsafe_code)]

pub mod auth;
pub mod body;
pub mod cache;
pub mod compression;
pub mod cookies;
pub mod cors;
pub mod csp;
pub mod dash;
pub mod data;
pub mod error;
pub mod file;
pub mod h2;
pub mod h3;
pub mod hsts;
pub mod http;
pub mod integrity;
pub mod loader;
pub mod mime;
pub mod mixed_content;
#[cfg(feature = "pac")]
pub mod pac;
pub mod stun;

/// Evaluates a PAC script's `FindProxyForURL` function.
///
/// Defined here so the network crate never depends on a JavaScript engine:
/// the host injects an implementation (e.g. backed by `megi-js`) when it wants
/// proxy auto-configuration.
#[cfg(feature = "pac")]
pub trait PacEvaluator: Send + Sync {
    /// Returns the raw PAC result string (`DIRECT`, `PROXY host:port`, ...).
    fn evaluate(&self, script: &str, url: &str, host: &str) -> Result<String, String>;
}

#[cfg(feature = "pac")]
static PAC_EVALUATOR: std::sync::OnceLock<std::sync::Arc<dyn PacEvaluator>> =
    std::sync::OnceLock::new();

/// Installs the process-wide PAC evaluator. The first call wins; later calls are ignored.
#[cfg(feature = "pac")]
pub fn set_pac_evaluator<E: PacEvaluator + Send + Sync + 'static>(evaluator: E) {
    let _ = PAC_EVALUATOR.set(std::sync::Arc::new(evaluator));
}

/// Returns the installed PAC evaluator, if any. Without one, PAC falls back to
/// static/direct proxy configuration (the page must not fail because of PAC).
#[cfg(feature = "pac")]
pub fn pac_evaluator() -> Option<&'static dyn PacEvaluator> {
    PAC_EVALUATOR.get().map(|e| e.as_ref() as &dyn PacEvaluator)
}
pub mod proxy;
pub mod psl;
pub mod range;
pub mod referrer;
pub mod rtc;
pub mod socks;
pub mod url;
pub mod websocket;
pub mod youtube;

pub use auth::{
    AuthChallenge, CredentialStore, SharedCredentialStore, basic_authorization, parse_challenge,
    proxy_authenticate, www_authenticate,
};
pub use body::{BodyProducer, RequestBody};
pub use cache::{CachePolicy, parse_cache_policy, parse_http_date};
pub use compression::{
    AcceptEncoding, CompressionLimits, ContentEncoding, DEFAULT_MAX_COMPRESSION_RATIO,
    DEFAULT_MAX_DECOMPRESSED_BYTES, decode_body as decode_content_encoding,
};
pub use cookies::{
    Clock, Cookie, CookieJar, ParsedSetCookie, RequestSite, SameSite, SetCookieError,
    default_cookie_path, domain_matches, is_valid_cookie_name, parse_set_cookie, path_matches,
};
pub use cors::{Origin, requires_preflight, validate_preflight_response, validate_response};
pub use data::{DataUrl, base64_decode, base64_encode, decode_data_url};
pub use error::{FetchError, LoadError, UrlError};
pub use file::{MAX_FILE_BYTES, load_file_url, load_file_url_with_limit};
pub use hsts::{HstsPolicy, HstsStore, SharedHstsStore};
pub use http::{
    FetchOptions, RedirectMode, Response, fetch, fetch_streaming, fetch_with_headers,
    fetch_with_method, preflight,
};
pub use integrity::{
    IntegrityError, IntegrityHash, matches_sha256_base64, matches_sha384_base64,
    matches_sha512_base64, parse_integrity, sha256, sha384, sha512, verify_integrity,
};
pub use loader::{
    DiskCache, HEURISTIC_FRESHNESS, MAX_BATCH_CONCURRENCY, NetworkEvent, Resource, ResourceLoader,
    SharedHttpCache,
};
pub use mime::{MimeHint, resolve_content_type, sniff};
pub use mixed_content::{MixedContentAction, MixedContentPolicy};
pub use proxy::{ProxyConfig, proxy_authorization, proxy_authorization_for};
pub use psl::{
    is_public_suffix, normalize_host, registrable_domain, same_origin, same_site, site_for_url,
};
pub use range::{ByteRange, ContentRange, RangeError};
pub use referrer::{ReferrerConfig, ReferrerPolicy, referer_value};
pub use url::{Scheme, Url};
pub use websocket::{WebSocket, WebSocketError, accept_guid};
pub use youtube::{
    ByteRangeSpec, Format, FormatPreference, PlayerResponse, QualityStream, SignatureCipher,
    VideoDetails, YoutubeError, YoutubeRoute, YtChannelPage, YtClientProfile, YtScriptEvaluator,
    YtVideoCard, YtWatchMeta, extract_initial_data_from_html, extract_player_response_from_html,
    is_youtube_host, parse_channel_page, parse_player_response, parse_start_seconds,
    parse_video_cards, parse_video_id, parse_watch_meta, parse_youtube_route, resolve_channel,
    resolve_home_feed, resolve_player, resolve_player_best, resolve_search, resolve_watch_next,
    set_yt_script_evaluator, yt_script_evaluator,
};
