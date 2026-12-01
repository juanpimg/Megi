//! TDD tests for WebM container bounds (RFC 8794 §2.2: an element's size is bounded by
//! its parent's payload, so a declared size past the end is a truncated container, not a
//! shorter element).

use megi_image::media::{MediaError, MediaLimits, decode_media};

/// One-byte-size EBML element: `id` + size vint + `body`.
fn elem(id: &[u8], body: &[u8]) -> Vec<u8> {
    assert!(body.len() < 0x7F, "helper only encodes one-byte sizes");
    let mut out = Vec::with_capacity(id.len() + 1 + body.len());
    out.extend_from_slice(id);
    out.push(0x80 | body.len() as u8);
    out.extend_from_slice(body);
    out
}

fn ebml_header() -> Vec<u8> {
    elem(&[0x1A, 0x45, 0xDF, 0xA3], &[])
}

#[test]
fn webm_segment_size_past_end_is_truncated() {
    let mut file = ebml_header();
    file.extend_from_slice(&[0x18, 0x53, 0x80, 0x67, 0x80 | 10]); // Segment claims 10 bytes
    file.extend_from_slice(&elem(&[0x15, 0x49, 0xA9, 0x66], &[])); // only 5 bytes present

    let error = decode_media(&file, &MediaLimits::default()).expect_err("segment overruns file");
    assert!(
        matches!(error, MediaError::Truncated(_)),
        "expected Truncated, got {error:?}"
    );
}

#[test]
fn webm_child_size_past_parent_is_truncated() {
    // Info declares 10 payload bytes but only the 5-byte TimestampScale child is present.
    // The bytes that do exist parse cleanly, so clamping with `.min(len)` silently accepts
    // a corrupt container (RFC 8794 §2.2 bounds every element by its parent's payload).
    let info = [
        0x15,
        0x49,
        0xA9,
        0x66,
        0x80 | 10,
        0x2A,
        0xD7,
        0xB1,
        0x84,
        0x0F,
        0x42,
        0x40,
    ];
    let mut file = ebml_header();
    file.extend_from_slice(&elem(&[0x18, 0x53, 0x80, 0x67], &info));

    let error = decode_media(&file, &MediaLimits::default()).expect_err("child overruns parent");
    assert!(
        matches!(error, MediaError::Truncated(_)),
        "expected Truncated, got {error:?}"
    );
}
