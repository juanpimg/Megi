//! Offline loopback verification of HTTP `Range` request forwarding and `206 Partial Content`
//! DASH segment loading (`YT-5`).

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener};

use megi_net::{ByteRange, FetchOptions, ResourceLoader, Url, http};

#[test]
fn http_range_requests_and_206_partial_content_segments() {
    let payload: Vec<u8> = (0u8..=255).cycle().take(4096).collect();
    let expected_slice = payload[100..228].to_vec();

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let addr = listener.local_addr().expect("local addr");
    let server_payload = payload.clone();

    let server = std::thread::spawn(move || {
        // Serve 2 requests: (1) http::fetch directly inspecting ContentRange, (2) ResourceLoader::load_range.
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut req_buf = [0u8; 2048];
            let n = stream.read(&mut req_buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&req_buf[..n]);
            assert!(
                req.to_ascii_lowercase().contains("range: bytes=100-227"),
                "missing expected Range header in request:\n{req}"
            );
            let header = format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Type: video/mp4\r\nAccept-Ranges: bytes\r\nContent-Range: bytes 100-227/{}\r\nContent-Length: 128\r\nConnection: close\r\n\r\n",
                server_payload.len()
            );
            stream.write_all(header.as_bytes()).expect("write hdr");
            stream
                .write_all(&server_payload[100..228])
                .expect("write slice");
            let _ = stream.shutdown(Shutdown::Both);
        }
    });

    let url = Url::parse(&format!("http://{addr}/segment.m4s")).expect("valid url");
    let range = ByteRange::FromTo {
        start: 100,
        end: 227,
    };

    let opts = FetchOptions {
        range: Some(range),
        ..Default::default()
    };
    let resp = http::fetch(&url, &opts).expect("http fetch range");
    assert_eq!(resp.status, 206);
    assert!(resp.accept_ranges);
    let cr = resp.content_range.expect("parsed Content-Range");
    assert_eq!(cr.total, Some(4096));
    assert_eq!(resp.body, expected_slice);

    let mut loader = ResourceLoader::new();
    let res = loader.load_range(&url, range).expect("load_range");
    assert_eq!(res.status, 206);
    assert_eq!(res.bytes, expected_slice);

    server.join().expect("server thread");
}
