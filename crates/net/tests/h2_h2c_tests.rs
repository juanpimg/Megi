//! Offline h2c-upgrade tests (RFC 7540 §3.2 / RFC 9113 §3.1).
//!
//! Split out of `h2_advanced.rs` to keep both files under the architecture
//! size cap; the helpers mirror the ones used there.

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::time::Duration;

use megi_net::FetchError;
use megi_net::h2::client::{Limits, h2c_request};
use megi_net::h2::frame::{CONNECTION_PREFACE, Frame, FrameReader, flags, kind};

fn listener() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = listener.local_addr().expect("addr");
    (listener, format!("127.0.0.1:{}", address.port()))
}

fn accept(listener: &TcpListener) -> TcpStream {
    let (stream, _) = listener.accept().expect("accept");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    stream
}

fn read_preface(stream: &mut TcpStream) {
    let mut preface = [0u8; CONNECTION_PREFACE.len()];
    stream.read_exact(&mut preface).expect("preface");
    assert_eq!(&preface, CONNECTION_PREFACE);
}

fn read_frame(stream: &mut TcpStream) -> Frame {
    FrameReader::new(&mut *stream, 1 << 20)
        .read_frame()
        .expect("frame read")
        .expect("frame present")
}

fn send_frame(stream: &mut TcpStream, frame: &Frame) {
    let mut bytes = Vec::new();
    frame.write_to(&mut bytes);
    stream.write_all(&bytes).expect("write");
    stream.flush().expect("flush");
}

fn response_headers(stream: &mut TcpStream, id: u32, end_stream: bool) {
    let block =
        megi_net::h2::hpack::Encoder::new().encode(&[(":status".to_owned(), "200".to_owned())]);
    send_frame(stream, &Frame::headers(id, &block, end_stream));
}

fn read_until_head_end(stream: &mut TcpStream) -> String {
    let mut bytes = Vec::new();
    let mut byte = [0u8; 1];
    while !bytes.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte).expect("head byte");
        bytes.push(byte[0]);
        assert!(bytes.len() < 64 * 1024);
    }
    String::from_utf8(bytes).expect("ASCII head")
}

#[test]
fn h2c_upgrade_succeeds_and_uses_stream_one() {
    let (listener, authority) = listener();
    let handle = std::thread::spawn(move || {
        let mut stream = accept(&listener);
        let head = read_until_head_end(&mut stream);
        assert!(head.starts_with("GET /h2c HTTP/1.1\r\n"), "{head}");
        assert!(head.to_ascii_lowercase().contains("upgrade: h2c"), "{head}");
        assert!(
            head.to_ascii_lowercase().contains("http2-settings:"),
            "{head}"
        );
        stream
            .write_all(
                b"HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: h2c\r\n\r\n",
            )
            .expect("101");
        stream.flush().expect("flush");
        read_preface(&mut stream);
        // #2354: stream 1 is the HTTP/1.1 GET, already half-closed(local). The client
        // must send only SETTINGS after the preface, never a second HEADERS on stream 1.
        let mut saw_settings = false;
        loop {
            let frame = read_frame(&mut stream);
            match frame.header.kind {
                kind::SETTINGS => {
                    if frame.header.flags & flags::ACK == 0 {
                        saw_settings = true;
                        send_frame(&mut stream, &Frame::settings(&[]));
                    }
                }
                kind::HEADERS => {
                    panic!(
                        "client reopened stream {} after h2c upgrade",
                        frame.header.stream_id
                    )
                }
                kind::WINDOW_UPDATE => {}
                other => panic!("unexpected frame {other} after h2c upgrade"),
            }
            if saw_settings {
                // Old h2c clients reopened stream 1 right after SETTINGS; anything
                // readable here (before the response) that is HEADERS is the bug.
                stream
                    .set_read_timeout(Some(Duration::from_millis(300)))
                    .expect("timeout");
                if let Ok(Some(frame)) = FrameReader::new(&mut stream, 1 << 20).read_frame()
                    && frame.header.kind == kind::HEADERS
                {
                    panic!(
                        "client reopened stream {} after h2c upgrade",
                        frame.header.stream_id
                    );
                }
                break;
            }
        }
        response_headers(&mut stream, 1, true);
        let _ = stream.shutdown(Shutdown::Write);
        // The client acknowledges our SETTINGS asynchronously: read until it closes so the
        // socket is not dropped with unread bytes (that sends RST and can discard the
        // response frame, which surfaced as a flaky ConnectionReset).
        let mut sink = [0u8; 256];
        while matches!(stream.read(&mut sink), Ok(read) if read > 0) {}
    });
    let mut stream = TcpStream::connect(&authority).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    let limits = Limits {
        allow_h2c: true,
        ..Limits::default()
    };
    let response = h2c_request(&mut stream, &authority, "/h2c", &[], &limits)
        .expect("h2c handshake")
        .expect("101 upgrade");
    assert_eq!(response.status, 200);
    // Close our side so the server's drain sees EOF before we join it.
    drop(stream);
    let _ = handle.join();
}

#[test]
fn h2c_upgrade_falls_back_when_server_refuses() {
    let (listener, authority) = listener();
    let handle = std::thread::spawn(move || {
        let mut stream = accept(&listener);
        let head = read_until_head_end(&mut stream);
        assert!(head.to_ascii_lowercase().contains("upgrade: h2c"), "{head}");
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
            .expect("response");
        stream.flush().expect("flush");
    });
    let mut stream = TcpStream::connect(&authority).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    let limits = Limits {
        allow_h2c: true,
        ..Limits::default()
    };
    let outcome = h2c_request(&mut stream, &authority, "/no", &[], &limits).expect("handshake");
    assert!(outcome.is_none(), "non-101 must fall back");
    let _ = handle.join();
}

#[test]
fn h2c_request_rejects_crlf_in_extra_headers() {
    // RFC 9110 §5.3 / RFC 7540 §3.2: a CR/LF in an upgrade header would frame
    // an extra header line on the wire, so it must fail before anything is sent (#2358).
    let limits = Limits {
        allow_h2c: true,
        ..Limits::default()
    };
    let (listener, authority) = listener();
    let (sender, receiver) = std::sync::mpsc::channel();
    let handle = std::thread::spawn(move || {
        let mut stream = accept(&listener);
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") && matches!(stream.read(&mut byte), Ok(1)) {
            head.push(byte[0]);
        }
        sender.send(head).expect("send observed head");
    });
    let mut stream = TcpStream::connect(&authority).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    let extra = vec![("X-Foo".to_owned(), "ok\r\nX-Injected: 1".to_owned())];
    let error = h2c_request(&mut stream, &authority, "/h2c", &extra, &limits)
        .expect_err("CRLF in an h2c extra header must be rejected before framing");
    assert!(
        matches!(error, FetchError::InvalidRequestHeader(_)),
        "{error:?}"
    );
    drop(stream);
    let head = receiver
        .recv_timeout(Duration::from_secs(5))
        .expect("observed head");
    let _ = handle.join();
    let head = String::from_utf8_lossy(&head);
    assert!(!head.contains("X-Injected"), "injected head: {head:?}");
}

#[test]
fn h2c_requires_opt_in() {
    let limits = Limits::default();
    let (listener, authority) = listener();
    let mut stream = TcpStream::connect(&authority).expect("connect");
    assert!(
        h2c_request(&mut stream, &authority, "/", &[], &limits)
            .expect("no-op")
            .is_none()
    );
    drop(listener);
}

/// RFC 9110 §5.1/§5.5: field values cannot contain CR/LF/NUL. The h2c upgrade must
/// validate caller headers before framing them, like `fetch_once` and the pooled path (#2358).
#[test]
fn h2c_request_rejects_crlf_injection_before_writing_any_bytes() {
    let (listener, authority) = listener();
    let server = std::thread::spawn(move || {
        let mut stream = accept(&listener);
        stream
            .set_read_timeout(Some(Duration::from_millis(200)))
            .expect("timeout");
        let mut wire = Vec::new();
        let mut buffer = [0u8; 1024];
        loop {
            match stream.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(count) => wire.extend_from_slice(&buffer[..count]),
            }
        }
        wire
    });
    let mut stream = TcpStream::connect(&authority).expect("connect");
    let limits = Limits {
        allow_h2c: true,
        ..Limits::default()
    };
    let headers = vec![("X-Test".to_owned(), "safe\r\nInjected: yes".to_owned())];
    let error = h2c_request(&mut stream, &authority, "/", &headers, &limits)
        .expect_err("CRLF injection must be rejected before the upgrade head is framed");
    assert!(
        matches!(error, FetchError::InvalidRequestHeader(_)),
        "expected InvalidRequestHeader, got {error:?}"
    );
    drop(stream);
    let wire = server.join().expect("server");
    assert!(
        wire.is_empty(),
        "no bytes of the injected head may reach the wire: {wire:?}"
    );
}
