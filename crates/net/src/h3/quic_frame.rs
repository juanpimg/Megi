//! RFC 9000 §19 QUIC transport frame encoding and decoding.

use crate::error::FetchError;

use super::varint::{decode_varint, encode_varint};

/// QUIC transport frames used for TLS 1.3 handshake and HTTP/3 streams (RFC 9000 §19).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum QuicFrame {
    #[allow(dead_code)]
    Padding,
    Ping,
    Ack {
        largest: u64,
        delay: u64,
        first_range: u64,
    },
    Crypto {
        offset: u64,
        data: Vec<u8>,
    },
    Stream {
        id: u64,
        offset: u64,
        fin: bool,
        data: Vec<u8>,
    },
    MaxData(u64),
    MaxStreamData {
        id: u64,
        max: u64,
    },
    HandshakeDone,
    ConnectionClose {
        error_code: u64,
        reason: String,
    },
}

pub(crate) fn encode_frames(frames: &[QuicFrame], out: &mut Vec<u8>) -> Result<(), FetchError> {
    for frame in frames {
        match frame {
            QuicFrame::Padding => out.push(0x00),
            QuicFrame::Ping => out.push(0x01),
            QuicFrame::Ack {
                largest,
                delay,
                first_range,
            } => {
                out.push(0x02);
                encode_varint(*largest, out)?;
                encode_varint(*delay, out)?;
                encode_varint(0, out)?; // ack_range_count
                encode_varint(*first_range, out)?;
            }
            QuicFrame::Crypto { offset, data } => {
                out.push(0x06);
                encode_varint(*offset, out)?;
                encode_varint(data.len() as u64, out)?;
                out.extend_from_slice(data);
            }
            QuicFrame::Stream {
                id,
                offset,
                fin,
                data,
            } => {
                let mut kind = 0x08 | 0x02; // always LEN bit
                if *offset > 0 {
                    kind |= 0x04;
                }
                if *fin {
                    kind |= 0x01;
                }
                out.push(kind);
                encode_varint(*id, out)?;
                if *offset > 0 {
                    encode_varint(*offset, out)?;
                }
                encode_varint(data.len() as u64, out)?;
                out.extend_from_slice(data);
            }
            QuicFrame::MaxData(max) => {
                out.push(0x10);
                encode_varint(*max, out)?;
            }
            QuicFrame::MaxStreamData { id, max } => {
                out.push(0x11);
                encode_varint(*id, out)?;
                encode_varint(*max, out)?;
            }
            QuicFrame::HandshakeDone => out.push(0x1e),
            QuicFrame::ConnectionClose { error_code, reason } => {
                out.push(0x1c);
                encode_varint(*error_code, out)?;
                encode_varint(0, out)?; // frame type
                let rb = reason.as_bytes();
                encode_varint(rb.len() as u64, out)?;
                out.extend_from_slice(rb);
            }
        }
    }
    Ok(())
}

pub(crate) fn decode_frames(mut input: &[u8]) -> Result<Vec<QuicFrame>, FetchError> {
    let mut frames = Vec::new();
    while !input.is_empty() {
        let (kind, c0) = decode_varint(input)?;
        input = &input[c0..];
        match kind {
            0x00 => {
                while input.first() == Some(&0x00) {
                    input = &input[1..];
                }
            }
            0x01 => frames.push(QuicFrame::Ping),
            0x02 | 0x03 => {
                let (largest, c1) = decode_varint(input)?;
                let (delay, c2) = decode_varint(&input[c1..])?;
                let (range_count, c3) = decode_varint(&input[c1 + c2..])?;
                let (first_range, c4) = decode_varint(&input[c1 + c2 + c3..])?;
                let mut pos = c1 + c2 + c3 + c4;
                for _ in 0..range_count {
                    let (_, cg) = decode_varint(&input[pos..])?;
                    let (_, ca) = decode_varint(&input[pos + cg..])?;
                    pos += cg + ca;
                }
                if kind == 0x03 {
                    for _ in 0..3 {
                        let (_, ce) = decode_varint(&input[pos..])?;
                        pos += ce;
                    }
                }
                input = &input[pos..];
                frames.push(QuicFrame::Ack {
                    largest,
                    delay,
                    first_range,
                });
            }
            0x06 => {
                let (offset, c1) = decode_varint(input)?;
                let (len_u64, c2) = decode_varint(&input[c1..])?;
                let len = usize::try_from(len_u64)
                    .map_err(|_| FetchError::Http3("CRYPTO len overflow".into()))?;
                let start = c1 + c2;
                let end = start + len;
                let data = input
                    .get(start..end)
                    .ok_or_else(|| FetchError::Http3("truncated CRYPTO frame".into()))?
                    .to_vec();
                input = &input[end..];
                frames.push(QuicFrame::Crypto { offset, data });
            }
            0x08..=0x0f => {
                let has_off = (kind & 0x04) != 0;
                let has_len = (kind & 0x02) != 0;
                let fin = (kind & 0x01) != 0;
                let (id, mut pos) = decode_varint(input)?;
                let offset = if has_off {
                    let (v, c) = decode_varint(&input[pos..])?;
                    pos += c;
                    v
                } else {
                    0
                };
                let (data, next_start) = if has_len {
                    let (len_u64, c) = decode_varint(&input[pos..])?;
                    pos += c;
                    let len = usize::try_from(len_u64)
                        .map_err(|_| FetchError::Http3("STREAM len overflow".into()))?;
                    let s = input
                        .get(pos..pos + len)
                        .ok_or_else(|| FetchError::Http3("truncated STREAM frame".into()))?;
                    (s.to_vec(), pos + len)
                } else {
                    (input[pos..].to_vec(), input.len())
                };
                input = &input[next_start..];
                frames.push(QuicFrame::Stream {
                    id,
                    offset,
                    fin,
                    data,
                });
            }
            0x10 => {
                let (max, c) = decode_varint(input)?;
                input = &input[c..];
                frames.push(QuicFrame::MaxData(max));
            }
            0x11 => {
                let (id, c1) = decode_varint(input)?;
                let (max, c2) = decode_varint(&input[c1..])?;
                input = &input[c1 + c2..];
                frames.push(QuicFrame::MaxStreamData { id, max });
            }
            0x12..=0x13 => {
                let (_, c) = decode_varint(input)?;
                input = &input[c..];
            }
            0x1c | 0x1d => {
                let (error_code, mut pos) = decode_varint(input)?;
                if kind == 0x1c {
                    let (_, c) = decode_varint(&input[pos..])?;
                    pos += c;
                }
                let (rlen_u64, c) = decode_varint(&input[pos..])?;
                pos += c;
                let rlen = usize::try_from(rlen_u64)
                    .unwrap_or(0)
                    .min(input.len() - pos);
                let reason = String::from_utf8_lossy(&input[pos..pos + rlen]).into_owned();
                input = &input[pos + rlen..];
                frames.push(QuicFrame::ConnectionClose { error_code, reason });
            }
            0x1e => frames.push(QuicFrame::HandshakeDone),
            other => {
                return Err(FetchError::Http3(format!(
                    "unsupported QUIC frame type 0x{other:x}"
                )));
            }
        }
    }
    Ok(frames)
}
