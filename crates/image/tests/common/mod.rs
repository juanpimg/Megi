//! Shared helpers for hand-built WebM containers in the media integration tests.
//!
//! The production muxer (`mux_webm_vp8`) always writes track 1 and no lacing, so tests that
//! need another track number or another lacing mode assemble the EBML themselves.

#![allow(dead_code)]

const WEBP_FIXTURE: &[u8] = include_bytes!("../fixtures/webp/lossy.webp");

/// The VP8 keyframe payload of the lossy WebP fixture: a real decodable keyframe.
pub fn vp8_keyframe() -> Vec<u8> {
    assert_eq!(&WEBP_FIXTURE[..4], b"RIFF");
    assert_eq!(&WEBP_FIXTURE[8..12], b"WEBP");
    let mut pos = 12usize;
    while pos + 8 <= WEBP_FIXTURE.len() {
        let tag = &WEBP_FIXTURE[pos..pos + 4];
        let size = u32::from_le_bytes(WEBP_FIXTURE[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let data = &WEBP_FIXTURE[pos + 8..pos + 8 + size];
        if tag == b"VP8 " {
            return data.to_vec();
        }
        pos += 8 + size + (size & 1);
    }
    panic!("missing VP8 chunk in webp fixture");
}

/// One EBML element: `id` + VINT size (RFC 8794 §4.1/§4.2) + `body`.
pub fn push_elem(out: &mut Vec<u8>, id: &[u8], body: &[u8]) {
    out.extend_from_slice(id);
    let len = body.len() as u64;
    if len < 0x7f {
        out.push((len as u8) | 0x80);
    } else if len < 0x3fff {
        out.extend_from_slice(&((len as u16) | 0x4000).to_be_bytes());
    } else {
        out.extend_from_slice(&((len as u32) | 0x1000_0000).to_be_bytes());
    }
    out.extend_from_slice(body);
}

/// EBML VINT data encoding (RFC 8794 §4.2) for a one- or two-octet unsigned value.
pub fn push_vint(out: &mut Vec<u8>, value: usize) {
    if value < 0x7F {
        out.push((value as u8) | 0x80);
    } else {
        assert!(
            value < 0x3FFF,
            "helper only encodes one- and two-octet vints"
        );
        out.extend_from_slice(&((value as u16) | 0x4000).to_be_bytes());
    }
}

fn ebml_header() -> Vec<u8> {
    let mut ebml = Vec::new();
    push_elem(&mut ebml, &[0x42, 0x86], &[1]);
    push_elem(&mut ebml, &[0x42, 0xF7], &[1]);
    push_elem(&mut ebml, &[0x42, 0xF2], &[4]);
    push_elem(&mut ebml, &[0x42, 0xF3], &[8]);
    push_elem(&mut ebml, &[0x42, 0x82], b"webm");
    push_elem(&mut ebml, &[0x42, 0x87], &[4]);
    push_elem(&mut ebml, &[0x42, 0x85], &[2]);
    ebml
}

fn tracks(track_number: u64) -> Vec<u8> {
    let mut video = Vec::new();
    push_elem(&mut video, &[0xB0], &64u32.to_be_bytes());
    push_elem(&mut video, &[0xBA], &64u32.to_be_bytes());
    let mut entry = Vec::new();
    push_elem(&mut entry, &[0xD7], &track_number.to_be_bytes());
    push_elem(&mut entry, &[0x73, 0xC5], &[1]);
    push_elem(&mut entry, &[0x83], &[1]); // TrackType = Video
    push_elem(&mut entry, &[0x86], b"V_VP8");
    push_elem(&mut entry, &[0xE0], &video);
    let mut out = Vec::new();
    push_elem(&mut out, &[0xAE], &entry);
    out
}

/// Wraps raw `SimpleBlock` payloads into one cluster inside a complete WebM file.
pub fn webm_with_blocks(track_number: u64, blocks: &[Vec<u8>]) -> Vec<u8> {
    let mut cluster = Vec::new();
    push_elem(&mut cluster, &[0xE7], &0u16.to_be_bytes());
    for block in blocks {
        push_elem(&mut cluster, &[0xA3], block);
    }
    let mut segment = Vec::new();
    let mut info = Vec::new();
    push_elem(&mut info, &[0x2A, 0xD7, 0xB1], &1_000_000u32.to_be_bytes());
    push_elem(&mut segment, &[0x15, 0x49, 0xA9, 0x66], &info);
    push_elem(
        &mut segment,
        &[0x16, 0x54, 0xAE, 0x6B],
        &tracks(track_number),
    );
    push_elem(&mut segment, &[0x1F, 0x43, 0xB6, 0x75], &cluster);

    let mut out = Vec::new();
    push_elem(&mut out, &[0x1A, 0x45, 0xDF, 0xA3], &ebml_header());
    push_elem(&mut out, &[0x18, 0x53, 0x80, 0x67], &segment);
    out
}

/// `SimpleBlock` header (RFC 9559 §10.2) for `track_number`, timestamp 0, keyframe bit set,
/// plus the `lacing_bits` of the flags octet (`0x02` Xiph, `0x04` fixed-size, `0x06` EBML).
pub fn block_with(track_number: u64, lacing_bits: u8, lacing: &[u8], frames: &[&[u8]]) -> Vec<u8> {
    let mut block = Vec::new();
    push_vint(&mut block, track_number as usize);
    block.extend_from_slice(&0i16.to_be_bytes());
    block.push(0x80 | lacing_bits);
    block.extend_from_slice(lacing);
    for frame in frames {
        block.extend_from_slice(frame);
    }
    block
}

/// Xiph size coding (RFC 3533 §6): sum of 0xFF octets terminated by one octet below 0xFF.
pub fn xiph_size(out: &mut Vec<u8>, size: usize) {
    for _ in 0..size / 255 {
        out.push(0xFF);
    }
    out.push((size % 255) as u8);
}
