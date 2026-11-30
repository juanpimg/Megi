//! Offline TDD & integration tests for HTTP/3 over QUIC v1 (RFC 9000/9001/9114/9204, M8#1).
//!
//! Spins up local UDP/QUIC v1 + TLS 1.3 (`rustls::quic`) loopback endpoints with `rcgen`
//! self-signed certificates and exercises varints, QPACK, Alt-Svc, single/POST requests,
//! concurrent stream multiplexing, response caps, cert validation failures, and transparent
//! TCP HTTP/2 / HTTP/1.1 fallback. No external network is accessed.

#![cfg(feature = "tls")]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use megi_net::h3::{
    H3AltSvc, H3Limits, H3Request, H3ServerEndpoint, decode_header_block, decode_varint,
    encode_header_block, encode_varint, parse_alt_svc_h3, request_h3, request_many_h3,
};
use megi_net::{FetchError, FetchOptions, Url, fetch};
use rcgen::generate_simple_self_signed;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
use rustls::{ClientConfig, RootCertStore, ServerConfig};

fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

struct TestCert {
    cert: CertificateDer<'static>,
    key: PrivateKeyDer<'static>,
}

fn test_cert(sans: &[&str]) -> TestCert {
    let generated =
        generate_simple_self_signed(sans.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>())
            .expect("self-signed test certificate");
    TestCert {
        cert: generated.cert.der().clone(),
        key: PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
            generated.signing_key.serialize_der(),
        )),
    }
}

fn client_tls_for(cert: CertificateDer<'static>, alpn: &[&[u8]]) -> Arc<ClientConfig> {
    let mut roots = RootCertStore::empty();
    roots.add(cert).expect("add root certificate");
    let mut cfg = ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .expect("TLS 1.3 versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
    cfg.alpn_protocols = alpn.iter().map(|p| p.to_vec()).collect();
    Arc::new(cfg)
}

fn server_tls_for(tc: &TestCert, alpn: &[&[u8]]) -> Arc<ServerConfig> {
    let mut cfg = ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .expect("TLS 1.3 versions")
        .with_no_client_auth()
        .with_single_cert(vec![tc.cert.clone()], tc.key.clone_key())
        .expect("server TLS config");
    cfg.alpn_protocols = alpn.iter().map(|p| p.to_vec()).collect();
    // QUIC requires max_early_data_size == 0 or u32::MAX (RFC 9001 §4.6.1).
    cfg.max_early_data_size = 0;
    Arc::new(cfg)
}

#[test]
fn h3_varint_qpack_and_alt_svc_roundtrip() {
    for &value in &[
        0u64,
        1,
        63,
        64,
        16_383,
        16_384,
        1_073_741_823,
        1_073_741_824,
        4_611_686_018_427_387_903,
    ] {
        let mut buf = Vec::new();
        encode_varint(value, &mut buf).expect("encode varint");
        let (decoded, consumed) = decode_varint(&buf).expect("decode varint");
        assert_eq!(decoded, value, "varint roundtrip mismatch");
        assert_eq!(consumed, buf.len());
    }
    assert!(encode_varint(1u64 << 62, &mut Vec::new()).is_err());

    let headers = vec![
        (":method".to_owned(), "POST".to_owned()),
        (":scheme".to_owned(), "https".to_owned()),
        (":authority".to_owned(), "localhost:8443".to_owned()),
        (":path".to_owned(), "/submit?ok=1".to_owned()),
        ("content-type".to_owned(), "application/json".to_owned()),
        ("x-megi-trace".to_owned(), "quic-v1".to_owned()),
    ];
    let encoded = encode_header_block(&headers).expect("qpack encode");
    let decoded = decode_header_block(&encoded, 16 * 1024).expect("qpack decode");
    assert_eq!(decoded, headers);

    assert_eq!(
        parse_alt_svc_h3("h2=\":443\", h3=\":8443\"; ma=3600"),
        Some(H3AltSvc {
            host: None,
            port: 8443,
            max_age_secs: Some(3600),
        })
    );
    assert_eq!(
        parse_alt_svc_h3("h3=\"quic.example:9443\"; persist=1"),
        Some(H3AltSvc {
            host: Some("quic.example".to_owned()),
            port: 9443,
            max_age_secs: None,
        })
    );
    assert_eq!(parse_alt_svc_h3("clear"), None);
    assert_eq!(parse_alt_svc_h3("h2=\":443\""), None);
}

#[test]
fn h3_single_get_and_post_over_quic_v1_udp() {
    let tc = test_cert(&["localhost"]);
    let server_tls = server_tls_for(&tc, &[b"h3"]);
    let client_tls = client_tls_for(tc.cert, &[b"h3"]);

    let endpoint = H3ServerEndpoint::bind_loopback(server_tls).expect("bind h3 UDP endpoint");
    let addr = endpoint.local_addr();
    let server_handle = thread::spawn(move || {
        // Serve 2 sequential connections (GET then POST).
        for _ in 0..2 {
            endpoint
                .serve_one(Duration::from_secs(3), |req| {
                    let body = if req.method == "POST" {
                        format!("echo:{}", String::from_utf8_lossy(&req.body)).into_bytes()
                    } else {
                        format!("get:{}", req.path).into_bytes()
                    };
                    (
                        200,
                        vec![
                            ("content-type".to_owned(), "text/plain".to_owned()),
                            ("x-proto".to_owned(), "h3".to_owned()),
                        ],
                        body,
                    )
                })
                .expect("serve h3 connection");
        }
    });

    let server_name = ServerName::try_from("localhost").unwrap().to_owned();
    let limits = H3Limits::default();

    let get_resp = request_h3(
        addr,
        server_name.clone(),
        Arc::clone(&client_tls),
        H3Request {
            method: "GET".to_owned(),
            scheme: "https".to_owned(),
            authority: format!("localhost:{}", addr.port()),
            path: "/hello-quic".to_owned(),
            headers: vec![("user-agent".to_owned(), "Megi/0.1".to_owned())],
            body: Vec::new(),
        },
        &limits,
    )
    .expect("H3 GET");
    assert_eq!(get_resp.status, 200);
    assert_eq!(get_resp.body, b"get:/hello-quic");
    assert!(
        get_resp
            .headers
            .iter()
            .any(|(k, v)| k == "x-proto" && v == "h3")
    );

    let post_resp = request_h3(
        addr,
        server_name,
        client_tls,
        H3Request {
            method: "POST".to_owned(),
            scheme: "https".to_owned(),
            authority: format!("localhost:{}", addr.port()),
            path: "/post".to_owned(),
            headers: vec![("content-type".to_owned(), "text/plain".to_owned())],
            body: b"quic-payload".to_vec(),
        },
        &limits,
    )
    .expect("H3 POST");
    assert_eq!(post_resp.status, 200);
    assert_eq!(post_resp.body, b"echo:quic-payload");

    server_handle.join().expect("server thread finished");
}

#[test]
fn h3_multiplexes_concurrent_streams_on_one_connection() {
    let tc = test_cert(&["localhost"]);
    let server_tls = server_tls_for(&tc, &[b"h3"]);
    let client_tls = client_tls_for(tc.cert, &[b"h3"]);

    let endpoint = H3ServerEndpoint::bind_loopback(server_tls).expect("bind h3 UDP endpoint");
    let addr = endpoint.local_addr();
    let server_handle = thread::spawn(move || {
        endpoint
            .serve_one(Duration::from_secs(3), |req| {
                let payload = format!("{}@{}", req.method, req.path).into_bytes();
                (200, vec![("x-stream".to_owned(), "ok".to_owned())], payload)
            })
            .expect("serve multiplexed h3");
    });

    let server_name = ServerName::try_from("localhost").unwrap().to_owned();
    let reqs = vec![
        H3Request {
            method: "GET".to_owned(),
            scheme: "https".to_owned(),
            authority: "localhost".to_owned(),
            path: "/one".to_owned(),
            headers: Vec::new(),
            body: Vec::new(),
        },
        H3Request {
            method: "GET".to_owned(),
            scheme: "https".to_owned(),
            authority: "localhost".to_owned(),
            path: "/two".to_owned(),
            headers: Vec::new(),
            body: Vec::new(),
        },
        H3Request {
            method: "POST".to_owned(),
            scheme: "https".to_owned(),
            authority: "localhost".to_owned(),
            path: "/three".to_owned(),
            headers: Vec::new(),
            body: b"body3".to_vec(),
        },
    ];

    let responses = request_many_h3(addr, server_name, client_tls, reqs, &H3Limits::default())
        .expect("multiplexed H3 responses");
    assert_eq!(responses.len(), 3);
    assert_eq!(responses[0].body, b"GET@/one");
    assert_eq!(responses[1].body, b"GET@/two");
    assert_eq!(responses[2].body, b"POST@/three");

    server_handle.join().expect("server thread finished");
}

#[test]
fn h3_falls_back_to_https_tcp_when_udp_unavailable() {
    let tc = test_cert(&["localhost", "127.0.0.1"]);
    let server_tls = server_tls_for(&tc, &[b"http/1.1"]);
    let client_tls = client_tls_for(tc.cert, &[b"h2", b"http/1.1"]);

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind TCP HTTPS");
    let port = listener.local_addr().unwrap().port();

    let server_handle = thread::spawn(move || {
        let (tcp, _) = listener.accept().expect("accept TCP fallback");
        let conn = rustls::ServerConnection::new(server_tls).expect("server TLS");
        let mut tls = rustls::StreamOwned::new(conn, tcp);
        let mut buf = [0u8; 2048];
        let _ = tls.read(&mut buf);
        let reply = b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\nAlt-Svc: h3=\":443\"\r\nConnection: close\r\n\r\nfallback-h1";
        tls.write_all(reply).expect("write HTTP/1.1 fallback");
        tls.flush().expect("flush fallback");
    });

    let url = Url::parse(&format!("https://127.0.0.1:{port}/fallback")).unwrap();
    let resp = fetch(
        &url,
        &FetchOptions {
            enable_http3: true,
            connect_timeout: Duration::from_millis(250),
            read_timeout: Duration::from_secs(2),
            tls_config: Some(client_tls),
            ..FetchOptions::default()
        },
    )
    .expect("HTTP/3 unavailable on UDP must fall back to HTTPS TCP");
    assert_eq!(resp.status, 200);
    assert_eq!(resp.body, b"fallback-h1");

    server_handle.join().expect("tcp fallback server finished");
}

#[test]
fn h3_enforces_response_caps_and_rejects_untrusted_cert() {
    let tc = test_cert(&["localhost"]);
    let server_tls = server_tls_for(&tc, &[b"h3"]);
    let trusted_tls = client_tls_for(tc.cert, &[b"h3"]);

    // Build client TLS with an unrelated root CA so the server certificate must be rejected.
    let other_tc = test_cert(&["other.invalid"]);
    let untrusted_tls = client_tls_for(other_tc.cert, &[b"h3"]);

    let untrusted_ep = H3ServerEndpoint::bind_loopback(Arc::clone(&server_tls)).expect("bind ep1");
    let untrusted_addr = untrusted_ep.local_addr();
    let t1 = thread::spawn(move || {
        let _ = untrusted_ep.serve_one(Duration::from_millis(500), |_req| {
            (200, Vec::new(), vec![b'x'; 256])
        });
    });

    let cap_ep = H3ServerEndpoint::bind_loopback(server_tls).expect("bind ep2");
    let cap_addr = cap_ep.local_addr();
    let t2 = thread::spawn(move || {
        cap_ep
            .serve_one(Duration::from_secs(3), |_req| {
                (200, Vec::new(), vec![b'y'; 256])
            })
            .expect("serve capped connection");
    });

    let server_name = ServerName::try_from("localhost").unwrap().to_owned();
    let req = H3Request {
        method: "GET".to_owned(),
        scheme: "https".to_owned(),
        authority: "localhost".to_owned(),
        path: "/cap".to_owned(),
        headers: Vec::new(),
        body: Vec::new(),
    };

    let err_tls = request_h3(
        untrusted_addr,
        server_name.clone(),
        untrusted_tls,
        req.clone(),
        &H3Limits::default(),
    )
    .unwrap_err();
    assert!(
        matches!(err_tls, FetchError::Tls(_) | FetchError::Http3(_)),
        "expected TLS/H3 rejection for untrusted cert, got {err_tls:?}"
    );

    let err_cap = request_h3(
        cap_addr,
        server_name,
        trusted_tls,
        req,
        &H3Limits {
            max_body_bytes: 64,
            ..H3Limits::default()
        },
    )
    .unwrap_err();
    assert!(
        matches!(err_cap, FetchError::ResponseTooLarge),
        "expected ResponseTooLarge when H3 body exceeds cap, got {err_cap:?}"
    );

    t1.join().expect("ep1 finished");
    t2.join().expect("ep2 finished");
}

#[test]
fn h3_fetch_executes_direct_over_udp_without_tcp_listener() {
    let tc = test_cert(&["localhost"]);
    let server_tls = server_tls_for(&tc, &[b"h3"]);
    let client_tls = client_tls_for(tc.cert, &[b"h3"]);

    let ep = H3ServerEndpoint::bind_loopback(server_tls).expect("bind h3 UDP endpoint");
    let port = ep.local_addr().port();
    let handle = thread::spawn(move || {
        ep.serve_one(Duration::from_secs(3), |req| {
            assert_eq!(req.path, "/e2e");
            (
                200,
                vec![
                    ("content-type".to_owned(), "text/plain".to_owned()),
                    (
                        "access-control-allow-origin".to_owned(),
                        "https://origin.test".to_owned(),
                    ),
                ],
                b"via-fetch-h3".to_vec(),
            )
        })
        .expect("serve direct fetch over H3");
    });

    // Bind NO TCP listener on `port`: success proves `fetch` spoke QUIC v1/HTTP/3 on UDP.
    let url = Url::parse(&format!("https://localhost:{port}/e2e")).unwrap();
    let resp = fetch(
        &url,
        &FetchOptions {
            enable_http3: true,
            origin: Some("https://origin.test".to_owned()),
            tls_config: Some(client_tls),
            ..FetchOptions::default()
        },
    )
    .expect("direct HTTPS fetch via HTTP/3 UDP");
    assert_eq!(resp.status, 200);
    assert_eq!(resp.body, b"via-fetch-h3");

    handle.join().expect("h3 e2e server finished");
}
