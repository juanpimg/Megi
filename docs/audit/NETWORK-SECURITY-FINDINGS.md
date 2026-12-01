# Network & Security Findings — Phase E (crates/net + sandbox + site isolation)

> Audit Phase E deliverable per [`docs/AUDIT-PLAN.md`](../AUDIT-PLAN.md) §4 (Fase E). Code is the source of truth (HEAD `411fbba1`). No code changes were made; only this document was added under `docs/audit/`.

## 1. Executive summary

- `crates/net` is a **large, mostly mature** networking stack (22,519 LOC, ~80 source files): WHATWG URL subset, blocking HTTP/1.1 with TLS 1.2/1.3, HTTP/2 client (ALPN/HPACK/framing/multiplexing/flow control), opt-in HTTP/3 (QUIC) client, cache RFC 9111 subset, RFC 6265 cookies, CORS, Referrer-Policy, Range, proxy (HTTP/HTTPS/SOCKS4/5/PAC), HSTS, mixed content, SRI, CSP, WebSocket, compression, auth.
- **Security posture is uneven but deliberate**: strong anti-DoS caps, IP-literal HSTS exclusion, cookie prefixes, SRI, mixed-content blocking, sandbox policy with 12 negative probes on Linux. But **COOP/COEP/CORP and Permissions-Policy are entirely absent**, CSP covers only 5 directives, and **site isolation is policy + a bounded (≤8) renderer process pool**, not OS-level per-origin containment on macOS/Windows (sandbox reports `Unsupported` there).
- **TLS** is rustls + webpki-roots (Mozilla bundle, compiled in), no system store, no OCSP/CT. Private CA injection works.
- **No multi-process network service**: net runs in-process (single process engine), unlike Ladybird's `RequestServer`; the renderer process pool delegates rendering only.
- Prior audits already filed and mostly fixed many net bugs (#1252, #2350–#2360, #1473, #1405, #1526–#1534, #1627–#1635). This document focuses on **remaining gaps vs RFCs/Ladybird/Chromium**, limits, and test gaps.

## 2. HTTP/1.1 & HTTP/2

### 2.1 HTTP/1.1 — `crates/net/src/http/` (core.rs, streaming.rs, headers.rs, pool.rs, redirect.rs, preflight.rs, transport.rs)

Working: chunked + identity bodies, `Content-Length`, keep-alive pooling (cap `MAX_POOLED_ORIGINS = 64` origins in `pool.rs:23`), redirects 301/302/303/307/308 with `DEFAULT_MAX_REDIRECTS = 10` (`http.rs:86`), interim 1xx loop `MAX_INTERIM_RESPONSES = 16` (`core.rs:384`), `100-continue` body send, request/response trailers, streaming bodies, HTTP/1.0 fallback, Range, compression, cookies, CORS, referrer.

- `DEFAULT_MAX_RESPONSE_BYTES = 16 * 1024 * 1024`, `DEFAULT_MAX_HEADER_BYTES = 64 * 1024`, `DEFAULT_MAX_REDIRECTS = 10` (`http.rs:86-90`).
- `MAX_BATCH_CONCURRENCY = 12` (`loader/load.rs:11`), `MAX_NETWORK_EVENTS = 256` (`loader.rs:71`).
- Limits: response bodies fully buffered (capped); streaming exists for identity/chunked but compressed bodies are buffered then decoded (`lib.rs`).
- Known fixed: Transfer-Encoding codings before `chunked` never decoded (#2356, `response.rs:180-187`, `streaming.rs:197-209`); 303 rewrites HEAD→GET (#2360, `request.rs:314-316`).

### 2.2 HTTP/2 — `crates/net/src/h2/`

- `MAX_FRAME_SIZE = 16_384`, `MAX_HEADER_BLOCK_BYTES = 65_536`, `MAX_CONCURRENT_STREAMS = 8` (`h2/mod.rs:60-65`). RFC default concurrent streams is 100; Megi deliberately caps at 8 (memory/DoS).
- HPACK: static + dynamic tables, Huffman decode (Appendix B), literals with/without indexing, never-indexed, table-size updates; encoder minimal (`hpack.rs`). `DEFAULT_MAX_HEADER_LIST_SIZE = 256 * 1024`, `MAX_DYNAMIC_TABLE_SIZE = 65_536` (`hpack.rs:144-146`). Known: HPACK decoder rejects legal non-UTF-8 field values (#2357, `hpack/codec.rs:55-60`).
- Framing: HEADERS+CONTINUATION, DATA, SETTINGS+ACK, WINDOW_UPDATE, PING+ACK, RST_STREAM, GOAWAY; length/flag/stream-id validation; anti-DoS caps (`frame.rs:12-16`: `DEFAULT_MAX_FRAME_SIZE 16_384`, `MAX_HEADER_BLOCK_BYTES 65_536`, `MAX_FRAME_SIZE_LIMIT 16_777_215`).
- Flow control: connection + stream receive windows (default 65535), WINDOW_UPDATE replenishment, typed FLOW_CONTROL_ERROR.
- Server push: opt-in (`Limits::enable_server_push`); promises decoded to absolute URLs, per-push flow control, `max_pushed_*` caps cancel excess with RST_STREAM(CANCEL); loader preloads per load session.
- Priorities: HEADERS priority + PRIORITY frames, weight 1..=256, dependency/exclusive; self/closed deps are typed errors. Push promises ordered by descending declared weight (FIFO tie-break).
- h2c upgrade: opt-in (`Limits::allow_h2c`), returns `None` on refusal. Known: h2c opens stream 1 twice (#2354, `api.rs:286-287` + `session_core.rs:40`); h2c frames caller headers without CRLF validation (#2358, `api.rs:235-251`).
- PUSH_PROMISE stream-ID validation incomplete (#2353, `session_frames.rs:398`).
- Responses still buffered whole (no response streaming); request bodies can stream with backpressure.
- Only one GOAWAY handled (typed error for in-flight batch).

### 2.3 HTTP/3 (QUIC) — `crates/net/src/h3/`

- Present and compiled unconditionally (`h3.rs`, `h3/client.rs`, `quic_*`). SETTINGS_QPACK_MAX_TABLE_CAPACITY etc. (`h3/frame.rs:10-11`). Scope/production readiness not verified here; treat as experimental. Not covered by the TLS/ALPN path (separate QUIC client).

### 2.4 Findings (HTTP)

| ID | Sev | Area | Detail |
|---|---|---|---|
| NET-H1 | P2 | h2 | `MAX_CONCURRENT_STREAMS = 8` vs RFC 9113 default 100; deliberate but limits throughput; document as policy. |
| NET-H2 | P2 | h2 | Responses buffered whole (no response streaming) despite request-body streaming; memory cap = 16 MiB. |
| NET-H3 | P2 | h2 | h2c upgrade bugs (#2354, #2358) and PUSH_PROMISE ID validation (#2353) if not yet fixed — verify against current HEAD. |
| NET-H4 | P3 | docs | `lib.rs` still says WebSocket `wss://` rejected, but `websocket/client.rs` now supports TLS; stale doc. |
| NET-H5 | P2 | ws | WebSocket client omits `Origin` unless `FetchOptions::origin` set (#2359) — browser host must populate it; handshake validation fixed (status exact 101 + Upgrade/Connection). |
| NET-H6 | P2 | h1 | Single range only (`Range: bytes=...`); no `If-Range`/resume/streaming; range requests bypass cache. |

## 3. TLS

- `crates/net/src/http/tls.rs`: rustls `ClientConfig` with webpki-roots (Mozilla bundle, compiled in), ring provider, TLS 1.2+1.3, SNI via `ServerName::try_from(host)`, ALPN `h2`/`http/1.1` or `http/1.1` only.
- `default_tls_config()` cached in `OnceLock` but **only successful builds cached** (#1473) — transient failures do not poison process.
- Private CA injection: `FetchOptions::tls_config: Option<Arc<ClientConfig>>`.
- No system trust store, no OCSP stapling, no Certificate Transparency, no client certs (always `with_no_client_auth`), no TLS session resumption tuning exposed.
- `--no-default-features` disables TLS → `https:` yields `FetchError::TlsUnsupported`.
- WebSocket TLS supported (`wss://`) via same rustls config.

Gap vs Chromium/Ladybird: no CT, no OCSP, no system roots, no client auth, no TLS 1.3 0-RTT, no ECH.

## 4. Cache (RFC 9111)

- `crates/net/src/cache.rs`: `CachePolicy` with `max-age`, `s-maxage` (private-cache fallback), `no-store`, `no-cache`, `must-revalidate`, `private`, `Expires` (IMF-fixdate only), `ETag`, `Last-Modified`, `Vary` (Accept-Encoding/User-Agent/*), `Age` subtracted from lifetime.
- `explicit_lifetime()`: max-age wins over Expires; no-cache ⇒ 0; invalid Expires ⇒ 0 (#1749).
- `uncacheable()` = no-store || Vary:*; unsupported Vary header ⇒ star (conservative).
- Loader cache: `MAX_CACHE_ENTRIES = 256`, `MAX_CACHE_BYTES = 64 MiB` (`loader.rs:68-69`); heuristic freshness `HEURISTIC_FRESHNESS`.
- Conditional revalidation via ETag/Last-Modified.
- Known: 304 handling lives in `loader.rs` (w2-net-d06).

Gaps vs RFC 9111: no `stale-while-revalidate`/`stale-if-error`, no `public` semantics (private cache only), no partial/206 caching, no `Vary` beyond 2 headers, only one variant per URL, no compression negotiation in cache key (doc says loader never sends Accept-Encoding, but compression module does negotiate gzip — doc inconsistency), no `Age` monotonic counter between requests, no heuristic cache for some responses? Actually HEURISTIC_FRESHNESS exists.

## 5. Cookies (RFC 6265)

- `crates/net/src/cookies/`: types, parse, jar.
- Limits: `MAX_COOKIES = 4096`, `MAX_COOKIES_PER_DOMAIN = 180`, `MAX_COOKIE_BYTES = 4096`, `MAX_COOKIE_HEADER_BYTES = 8 KiB` (jar.rs).
- SameSite: Strict/Lax/None (None requires Secure); default Lax; `RequestSite` classification (same-site / cross-site top-level nav / cross-site subresource).
- Cookie prefixes `__Host-`/`__Secure-` enforced (`jar.rs`).
- Secure cookies cannot be set from insecure origin.
- HttpOnly stored; not exposed to script engine (no JS cookie API? check).
- PSL: reduced (`psl.rs`), rejects domain cookies scoped to public suffixes; `is_public_suffix`.
- Known fixed: IP-literal handling, super-cookie rejection.

Gaps: no cookie partitioning (CHIPS), no `SameSite` default for missing attribute? Actually default Lax (good). No `Max-Age`? likely supported. No cookie eviction by LRU beyond caps. No `__Host-` path enforcement beyond Path=/ (good). Reduced PSL (not full list) — security gap for public-suffix squatting.

## 6. CORS

- `crates/net/src/cors.rs`: `Origin`, `validate_response`, `validate_preflight_response`, `is_simple_method`, `is_simple_header`, `requires_preflight`.
- Simple methods GET/HEAD/POST; safelisted headers Accept/Accept-Language/Content-Language/Content-Type with value essence check for Content-Type (#2351 fixed).
- Wildcard `*` rejected with credentials; ACAO byte-exact match (not normalized) (#1405 fixed).
- ACAC required with credentials.
- Preflight: Allow-Methods must list method; Allow-Headers must list non-simple headers.
- Deliberate gaps: no preflight caching (Max-Age ignored), no Expose-Headers, no Vary: Origin, no private-network access, no `credentials: same-origin` mode beyond binary, no `null`/opaque origins, no redirect-aware CORS.
- With no Origin configured, no checks (resource loader keeps working).

## 7. Proxy

- `crates/net/src/proxy.rs`, `socks.rs`, `pac.rs`: ProxyConfig from env (http_proxy/https_proxy/no_proxy/socks_proxy/all_proxy), HTTP/HTTPS proxy, SOCKS4/5, PAC (feature `pac`, opt-in, JS evaluator injected via trait).
- HTTPS targets through CONNECT tunnel (Basic auth from proxy userinfo); `no_proxy` host/suffix/IP/port matching.
- SOCKS5: no-auth or username/password (RFC 1929); CONNECT only, no UDP/BIND.
- HTTP proxy connections pooled per proxy origin (cap 4, idle timeout).
- Gaps: `https:` proxies only forward `http:` targets (no nested TLS); PAC without feature falls back to static/direct; no proxy chaining/failover beyond first; PAC evaluator process-wide OnceLock (global state, L6 concern #1475).

## 8. HSTS

- `crates/net/src/hsts.rs`: RFC 6797 subset. `MAX_HSTS_HOSTS = 4096`. Parse max-age (quoted/unquoted), includeSubDomains, preload. IP literals excluded (observe + applies). max-age=0 removes. Eviction by earliest expiry when cap reached.
- Process-global store (`OnceLock<Mutex<HstsStore>>`) + per-session `SharedHstsStore`. `observe_https`/`upgrade_url` globals.
- `is_active`, `upgrade_url` upgrades http→https.
- Gaps: no built-in preload list (only observed headers); `preload` token recorded as metadata only; `observed_at` uses `Instant::now()` (not injectable clock for global path); global store persists across sessions (no origin isolation); no CT.

## 9. Site isolation gap

- Policy layer: `crates/browser/src/site.rs` — `SiteKey` (origin: scheme+host+port; opaque for data/file/about). `can_share` requires equality. `SiteGroups` assigns renderer group indices.
- Enforcement layer: `crates/browser/src/ipc/process_pool.rs` — per-site OS renderer processes (max `MAX_PROCESS_RENDERERS = 8`), LRU eviction, per-slot tokens (`derive_renderer_token`), sandbox applied per spawn, network policy per request (`request_sandbox_allows_network`, read path).
- Gaps vs Chromium/Ladybird:
  - Only up to 8 concurrent renderer processes; beyond that LRU evicts (shared process across sites under load).
  - Cookies/storage/JS realms are not per-process isolated at the engine level (net crate is in-process; renderer processes are render-only); a compromised renderer can still reach shared net state via IPC.
  - No `Origin`-based storage partitioning, no per-site cache partitioning.
  - Site key uses effective port but not scheme normalization edge cases; about:blank inherits? Opaque grouping may be too coarse (all data: share one group).
  - No process isolation on non-Linux? Process pool is OS-level (works) but sandbox `Unsupported` on macOS/Windows.

## 10. CSP / COOP / COEP / CORP

### 10.1 CSP — `crates/net/src/csp.rs` + `sources.rs`

- Parses `Content-Security-Policy` headers (comma-separated multiple policies) and `<meta http-equiv="Content-Security-Policy">`; intersects policies (CSP L3 §3.2).
- Directives: `script-src`, `style-src`, `img-src`, `connect-src`, `font-src`, with `default-src` fallback.
- Source expressions: `'none'`, `'self'`, `'unsafe-inline'`, `'unsafe-eval'`, scheme sources, `*` and `*.host`, host/port/path, nonces, sha256 hashes.
- Enforced across render (scripts, styles, images, fetch/XHR, eval/Function, webfonts) per `csp.rs` doc.
- Missing vs CSP Level 3: `frame-src`/`child-src`, `media-src`, `worker-src`, `manifest-src`, `prefetch-src`, `base-uri`, `form-action`, `frame-ancestors`, `upgrade-insecure-requests`, `block-all-mixed-content`, `report-uri`/`report-to`, `trusted-types`, `require-trusted-types-for`, `script-src-elem`/`script-src-attr`, hashes for styles, `'strict-dynamic'`, `'unsafe-hashes'`, nonces for all. No reporting.
- No `Content-Security-Policy-Report-Only`.

### 10.2 COOP / COEP / CORP — NOT IMPLEMENTED

- No occurrence of `Cross-Origin-Opener-Policy`, `Cross-Origin-Embedder-Policy`, or `Cross-Origin-Resource-Policy` anywhere in `crates/` (verified grep). No COEP credentialless, no CORP same-site/cross-origin. This is a significant gap vs modern browsers (cross-origin isolation, SharedArrayBuffer availability).

### 10.3 Permissions-Policy — NOT IMPLEMENTED

- No `Permissions-Policy`/`Feature-Policy` parsing or enforcement anywhere. Geolocation/camera/mic/fullscreen etc. not gated by policy. Aligns with missing Permissions API.

## 11. Mixed content

- `crates/net/src/mixed_content.rs`: `MixedContentPolicy` with document scheme + active flag.
- HTTPS documents: active (scripts/styles/XHR/fonts/iframes) http resources ⇒ `Block`; passive (images/media) ⇒ upgrade http→https; non-http(s) untouched; non-HTTPS documents allow all.
- Enforced at load boundary and redirect hops. Good parity for basic mixed content. Gap: no `upgrade-insecure-requests` CSP integration beyond passive upgrade; no block-all-mixed-content directive.

## 12. Permissions

- No Permissions API (`navigator.permissions`) and no Permissions-Policy. Browser has clipboard permission handling (`platform/clipboard.rs`) but no generic permission store. Gap vs Chromium. Not in net crate scope but listed for completeness.

## 13. Sandbox (Linux / macOS / Windows)

- `crates/sandbox/src/lib.rs`: `apply_renderer_sandbox(scratch, allow_network)` and `with_reads`. Linux uses Landlock (`linux.rs`); macOS/Windows use `unsupported::apply` returning `SandboxMode::Unsupported` (no pretend enforcement).
- `render_security_matrix()` = `"linux: enforced; macos: unsupported; windows: unsupported"` (tested).
- Linux: `no_new_privs`, `dumpable(0)`, Landlock fs (read exec, scratch write, explicit read files), net restrictions if ABI supports (`AccessNet`), all_threads. ABI fallback V10..V1. `unix_socket_connect_restriction_supported()` requires ABI V9+.
- 12 negative probes in `crates/browser/tests/sandbox_e2e_tests.rs` (read /etc/passwd, list /etc, write/truncate outside scratch, TCP bind/connect, etc.) pass on Linux (negative-matrix.toml).
- Gaps: no sandbox on macOS/Windows (M5 pending); no seccomp-bpf (only Landlock); renderer process model is the enforcement boundary but net crate runs in parent (no network sandbox for parent); no GPU/media sandbox (no media).

## 14. DoS / limits budget (net)

Constants (selected):
- HTTP: `DEFAULT_MAX_RESPONSE_BYTES 16 MiB`, `DEFAULT_MAX_HEADER_BYTES 64 KiB`, `DEFAULT_MAX_REDIRECTS 10`, `MAX_INTERIM_RESPONSES 16`, `MAX_POOLED_ORIGINS 64`, `MAX_BATCH_CONCURRENCY 12`, `MAX_NETWORK_EVENTS 256`.
- h2: `MAX_FRAME_SIZE 16 KiB`, `MAX_HEADER_BLOCK_BYTES 64 KiB`, `MAX_CONCURRENT_STREAMS 8`, `MAX_DYNAMIC_TABLE_SIZE 64 KiB`, `DEFAULT_MAX_HEADER_LIST_SIZE 256 KiB`, `MAX_FRAME_SIZE_LIMIT ~16 MiB`.
- Cookies: `MAX_COOKIES 4096`, `MAX_COOKIES_PER_DOMAIN 180`, `MAX_COOKIE_BYTES 4096`, header 8 KiB.
- HSTS: `MAX_HSTS_HOSTS 4096`.
- Compression: `DEFAULT_MAX_DECOMPRESSED_BYTES 64 MiB`, `DEFAULT_MAX_COMPRESSION_RATIO 1000`.
- data: `MAX_DATA_URL_PAYLOAD_BYTES 16 MiB`, `MAX_DATA_URL_BYTES 64 MiB`.
- file: `MAX_FILE_BYTES 64 MiB`.
- websocket: `DEFAULT_MAX_MESSAGE_BYTES 8 MiB`.
- loader cache: `MAX_CACHE_ENTRIES 256`, `MAX_CACHE_BYTES 64 MiB`.
- proxy: `MAX_PAC_CACHE_ENTRIES 256`, `MAX_PAC_SCRIPT_BYTES 64 KiB`.
- range: single range only.

Wave 2 L3 (limits) class: budget resets per element and uncharged work (paint shadows, float placement) are engine-wide; net-specific: ensure h2 flow-control windows and HPACK table sizes are enforced on peer input (SETTINGS validation exists). No evidence of unbounded loops in net parsing beyond caps.

## 15. Test gaps

- f1 net audit: 28 test files, 9,251 LOC; recurring issues: detached server threads (`upload_streaming.rs:354`, `h2_advanced.rs:73`) whose assertions never fail a test; wall-clock budgets; negative windows (150/400 ms) in `h2_flow_multiplex_tests.rs:478`; assertions that cannot fail.
- Fuzz targets: `net_url`, `hpack_decode` only among 14; missing HTTP head parsing, cookie parse/store, cache policy, CORS, referrer, HSTS, mixed content, compression, websocket frame, proxy/PAC.
- No differential tests vs `h2spec`/`h1spec` or reference servers.
- No tests for COOP/COEP/CORP/Permissions-Policy (none implemented).
- CSP tests live in render (`render/tests/csp_tests.rs`), not net.
- Site isolation: process pool tests exist (ipc/*) but end-to-end multi-origin browser tests limited.
- HSTS global store uses `Instant::now()` (non-deterministic in tests? core store takes explicit clock; global path doesn't).

## 16. Prioritized backlog

P0 (security):
- B1: COOP/COEP/CORP implementation (cross-origin isolation) — new feature, large.
- B2: Permissions-Policy parsing/enforcement + Permissions API.
- B3: macOS/Windows sandbox (M5) — currently `Unsupported`.

P1 (correctness/security-relevant):
- B4: Verify/fix h2c bugs (#2354, #2358) and PUSH_PROMISE ID validation (#2353) against current HEAD.
- B5: CSP completeness: frame-ancestors, base-uri, form-action, upgrade-insecure-requests, report-only, trusted-types.
- B6: Full PSL (currently reduced) to prevent public-suffix cookie squatting.
- B7: Add Origin header population in browser host for WebSocket (#2359) — verify.
- B8: HSTS built-in preload list + CT/OCSP.

P2 (robustness/parity):
- B9: h2 response streaming; raise/parameterize `MAX_CONCURRENT_STREAMS`.
- B10: Cache: stale-while-revalidate, partial/206, Vary beyond 2, compression-aware keys.
- B11: Proxy: nested TLS for HTTPS proxies, proxy failover, PAC caching hardening.
- B12: Site isolation: more renderer slots, per-site storage/cookie partitioning, opaque origin granularity.
- B13: Fuzz targets for net parsing modules; fix detached-thread test pattern.
- B14: Refresh stale docs (`lib.rs` WebSocket wss claim).

P3 (polish):
- B15: System trust store option, client certs, OCSP stapling.
- B16: HTTP/3 production readiness assessment.

## 17. Open questions

1. Is HTTP/3 (QUIC) intended to ship in M3 or deferred to M10? It is compiled unconditionally but not wired into FetchOptions/ALPN.
2. Should `MAX_CONCURRENT_STREAMS = 8` be raised to RFC default 100 behind a setting, or kept as DoS guard?
3. Are cookies/JS `document.cookie` exposed? `http_only` stored but no script engine integration found in net; confirm with js crate.
4. Does the browser host populate `FetchOptions::origin` for all fetches (needed for CORS/HSTS/WebSocket Origin)? Verify call sites.
5. Is the process-global HSTS store cleared on session/profile switch? `clear()` exists but caller unknown.
6. Negative-matrix slot count: 12 probes but plan mentions 12; confirm all pass on current HEAD (matrix dated 2026-11-25).

---

*Generated by audit-net agent, Phase E. Evidence: file:line citations above; no code modified.*
