//! The pooled navigation path must honour `FetchOptions::allow_https_downgrade`.
//!
//! `fetch_pooled_following_redirects` hard-coded `false` in its redirect hop, so the document
//! fetch ignored the opt-in that [`megi_net::fetch`] honours: `https://68k.news/` answers 301 to
//! `http://frogfind.com/news` and the whole visit failed with "blocked mixed content".
#![cfg(feature = "tls")]

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use megi_net::{FetchError, FetchOptions, Url};

fn read_head(stream: &mut impl Read) -> Vec<u8> {
    let mut request = Vec::new();
    let mut buf = [0u8; 1024];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                request.extend_from_slice(&buf[..n]);
                if request.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    request
}

fn spawn_sequence(responses: Vec<Vec<u8>>) -> (u16, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind listener");
    let port = listener.local_addr().expect("local addr").port();
    let handle = std::thread::spawn(move || {
        let mut received = Vec::with_capacity(responses.len());
        for body in responses {
            let (mut tcp, _) = listener.accept().expect("accept");
            let req = read_head(&mut tcp);
            received.push(String::from_utf8_lossy(&req).into_owned());
            let _ = tcp.write_all(&body);
            let _ = tcp.flush();
            let _ = tcp.shutdown(Shutdown::Write);
        }
        received
    });
    (port, handle)
}

fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

fn cert_and_client() -> (
    rustls::pki_types::CertificateDer<'static>,
    rustls::pki_types::PrivateKeyDer<'static>,
    Arc<rustls::ClientConfig>,
) {
    use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};

    let generated =
        rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).expect("test certificate");
    let cert = generated.cert.der().clone();
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
        generated.signing_key.serialize_der(),
    ));
    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert.clone()).expect("add cert");
    let client = Arc::new(
        rustls::ClientConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .expect("TLS versions")
            .with_root_certificates(roots)
            .with_no_client_auth(),
    );
    (cert, key, client)
}

fn spawn_tls_sequence(
    cert: rustls::pki_types::CertificateDer<'static>,
    key: rustls::pki_types::PrivateKeyDer<'static>,
    responses: Vec<Vec<u8>>,
) -> (u16, JoinHandle<()>) {
    let server_config = Arc::new(
        rustls::ServerConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .expect("TLS versions")
            .with_no_client_auth()
            .with_single_cert(vec![cert], key)
            .expect("server config"),
    );
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind TLS");
    let port = listener.local_addr().expect("addr").port();
    let handle = std::thread::spawn(move || {
        for response in responses {
            let Ok((tcp, _)) = listener.accept() else {
                return;
            };
            let Ok(conn) = rustls::ServerConnection::new(Arc::clone(&server_config)) else {
                return;
            };
            let mut stream = rustls::StreamOwned::new(conn, tcp);
            let _ = read_head(&mut stream);
            let _ = stream.write_all(&response);
            let _ = stream.flush();
            let _ = stream.sock.shutdown(Shutdown::Write);
        }
    });
    (port, handle)
}

fn options() -> FetchOptions {
    FetchOptions {
        connect_timeout: Duration::from_secs(2),
        read_timeout: Duration::from_secs(2),
        ..FetchOptions::default()
    }
}

#[test]
fn the_pooled_navigation_path_honours_the_downgrade_opt_in() {
    megi_net::hsts::clear();
    let (cert, key, client) = cert_and_client();
    let (http_port, http_server) = spawn_sequence(vec![
        b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\npooled OK".to_vec(),
    ]);
    let redir = format!(
        "HTTP/1.1 301 Moved Permanently\r\nLocation: http://127.0.0.1:{http_port}/plain\r\nContent-Length: 0\r\n\r\n"
    )
    .into_bytes();
    // One TLS listener accepts a single connection per response: the blocked attempt and
    // the allowed one each need their own.
    let (tls_port, tls_server) = spawn_tls_sequence(cert, key, vec![redir.clone(), redir]);
    let url = Url::parse(&format!("https://localhost:{tls_port}/start")).expect("https url");

    let blocked = FetchOptions {
        tls_config: Some(Arc::clone(&client)),
        ..options()
    };
    let mut pool = megi_net::http::H1Pool::new(4, Duration::from_secs(30));
    let err = megi_net::http::fetch_pooled_following_redirects(&url, &blocked, &mut pool)
        .expect_err("the downgrade stays blocked while the option is false");
    assert!(
        matches!(err, FetchError::HttpsDowngradeBlocked(_)),
        "expected HttpsDowngradeBlocked, got {err}"
    );

    let allowed = FetchOptions {
        tls_config: Some(client),
        allow_https_downgrade: true,
        ..options()
    };
    let response = megi_net::http::fetch_pooled_following_redirects(&url, &allowed, &mut pool)
        .expect("the opt-in must be honoured on the pooled path");
    assert_eq!(response.status, 200);
    assert_eq!(response.body, b"pooled OK");

    tls_server.join().expect("tls server");
    http_server.join().expect("http server");
}
