//! RFC 9000 / RFC 9001 QUIC v1 packet protection, framing, and transport parameters.

use rustls::Side;
use rustls::quic::{Keys, Version};

use crate::error::FetchError;

use super::varint::{decode_varint, encode_varint, encode_varint_u14};

pub(crate) const QUIC_V1_VERSION: u32 = 0x0000_0001;
const MIN_CLIENT_INITIAL_BYTES: usize = 1200;

/// QUIC encryption level / packet number space (RFC 9000 §12.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PacketSpace {
    Initial = 0,
    Handshake = 1,
    Application = 2,
}

/// Per-space TX/RX QUIC keys and packet numbers for one connection.
pub(crate) struct QuicSpaces {
    pub(crate) keys: [Option<Keys>; 3],
    pub(crate) next_pn: [u64; 3],
    pub(crate) largest_rx_pn: [u64; 3],
}

impl QuicSpaces {
    pub(crate) fn new(client_dcid: &[u8], side: Side) -> Self {
        Self {
            keys: [Some(initial_keys(client_dcid, side)), None, None],
            next_pn: [0, 0, 0],
            largest_rx_pn: [0, 0, 0],
        }
    }
}

pub(crate) fn initial_keys(client_dcid: &[u8], side: Side) -> Keys {
    let suite = rustls::crypto::ring::cipher_suite::TLS13_AES_128_GCM_SHA256
        .tls13()
        .expect("AES-128-GCM-SHA256 is TLS 1.3");
    let quic = suite.quic.expect("AES-128-GCM-SHA256 supports QUIC");
    Keys::initial(Version::V1, suite, quic, client_dcid, side)
}

/// Encodes RFC 9000 §18.2 TLS transport parameters extension payload.
pub(crate) fn encode_transport_params(
    scid: &[u8],
    initial_max_data: u64,
    initial_max_stream_data: u64,
    max_bidi_streams: u64,
    max_uni_streams: u64,
) -> Result<Vec<u8>, FetchError> {
    let mut out = Vec::new();
    let push_varint_param = |out: &mut Vec<u8>, id: u64, val: u64| -> Result<(), FetchError> {
        let mut tmp = Vec::new();
        encode_varint(val, &mut tmp)?;
        encode_varint(id, out)?;
        encode_varint(tmp.len() as u64, out)?;
        out.extend_from_slice(&tmp);
        Ok(())
    };
    push_varint_param(&mut out, 0x01, 10_000)?; // max_idle_timeout (ms)
    push_varint_param(&mut out, 0x03, 1472)?; // max_udp_payload_size
    push_varint_param(&mut out, 0x04, initial_max_data)?;
    push_varint_param(&mut out, 0x05, initial_max_stream_data)?; // bidi_local
    push_varint_param(&mut out, 0x06, initial_max_stream_data)?; // bidi_remote
    push_varint_param(&mut out, 0x07, initial_max_stream_data)?; // uni
    push_varint_param(&mut out, 0x08, max_bidi_streams)?;
    push_varint_param(&mut out, 0x09, max_uni_streams)?;
    // initial_source_connection_id (0x0f)
    encode_varint(0x0f, &mut out)?;
    encode_varint(scid.len() as u64, &mut out)?;
    out.extend_from_slice(scid);
    Ok(out)
}

pub(crate) fn encrypt_packet(
    spaces: &mut QuicSpaces,
    space: PacketSpace,
    dcid: &[u8],
    scid: &[u8],
    plain: &[u8],
    pad_to_initial: bool,
) -> Result<Vec<u8>, FetchError> {
    let pn = spaces.next_pn[space as usize];
    spaces.next_pn[space as usize] = pn.saturating_add(1);
    let keys = spaces.keys[space as usize]
        .as_ref()
        .ok_or_else(|| FetchError::Http3("missing QUIC TX keys for space".into()))?;
    let tag_len = keys.local.packet.tag_len();

    let mut pkt = Vec::with_capacity(plain.len() + 64);
    let mut payload = plain.to_vec();
    if payload.len() < 4 {
        payload.resize(4, 0);
    }

    match space {
        PacketSpace::Initial | PacketSpace::Handshake => {
            let ltype = if space == PacketSpace::Initial {
                0x00
            } else {
                0x02
            };
            pkt.push(0xc0 | (ltype << 4) | 0x03);
            pkt.extend_from_slice(&QUIC_V1_VERSION.to_be_bytes());
            pkt.push(dcid.len() as u8);
            pkt.extend_from_slice(dcid);
            pkt.push(scid.len() as u8);
            pkt.extend_from_slice(scid);
            if space == PacketSpace::Initial {
                pkt.push(0x00); // zero token length
                if pad_to_initial {
                    let target_total = MIN_CLIENT_INITIAL_BYTES;
                    let overhead = pkt.len() + 2 + 4 + tag_len;
                    if overhead + payload.len() < target_total {
                        payload.resize(target_total - overhead, 0);
                    }
                }
            }
            let len_field = u16::try_from(4 + payload.len() + tag_len)
                .map_err(|_| FetchError::Http3("QUIC packet exceeds 14-bit length".into()))?;
            encode_varint_u14(len_field, &mut pkt)?;
        }
        PacketSpace::Application => {
            pkt.push(0x43); // Short Header, fixed bit=1, 4-byte PN
            pkt.extend_from_slice(dcid);
        }
    }

    let pn_offset = pkt.len();
    pkt.extend_from_slice(&(pn as u32).to_be_bytes());
    let header_len = pkt.len();
    pkt.extend_from_slice(&payload);

    let (aad_slice, body_slice) = pkt.split_at_mut(header_len);
    let tag = keys
        .local
        .packet
        .encrypt_in_place(pn, aad_slice, body_slice)
        .map_err(|_| FetchError::Http3("QUIC packet encryption failed".into()))?;
    pkt.extend_from_slice(tag.as_ref());

    let sample_len = keys.local.header.sample_len();
    let sample_end = pn_offset + 4 + sample_len;
    let mut sample = [0u8; 32];
    sample[..sample_len].copy_from_slice(&pkt[pn_offset + 4..sample_end]);
    let (hdr_first, hdr_rest) = pkt.split_at_mut(pn_offset);
    keys.local
        .header
        .encrypt_in_place(&sample[..sample_len], &mut hdr_first[0], &mut hdr_rest[..4])
        .map_err(|_| FetchError::Http3("QUIC header protection failed".into()))?;

    Ok(pkt)
}

fn decode_pn(largest_rx: u64, truncated: u64, pn_bits: u32) -> u64 {
    let expected = largest_rx.saturating_add(1);
    let win = 1u64 << pn_bits;
    let half = win / 2;
    let mask = win - 1;
    let cand = (expected & !mask) | truncated;
    if cand + half <= expected && cand < (1u64 << 62) - win {
        cand + win
    } else if cand > expected + half && cand >= win {
        cand - win
    } else {
        cand
    }
}

/// Extracts `(dcid, scid)` from an incoming QUIC Initial datagram before decryption.
pub(crate) fn extract_initial_cids(buf: &[u8]) -> Result<(Vec<u8>, Vec<u8>), FetchError> {
    if buf.len() < 7 || (buf[0] & 0x80) == 0 {
        return Err(FetchError::Http3("expected QUIC long header packet".into()));
    }
    let mut pos = 5;
    let dlen = usize::from(
        *buf.get(pos)
            .ok_or_else(|| FetchError::Http3("EOF".into()))?,
    );
    pos += 1;
    let dcid = buf
        .get(pos..pos + dlen)
        .ok_or_else(|| FetchError::Http3("truncated DCID".into()))?
        .to_vec();
    pos += dlen;
    let slen = usize::from(
        *buf.get(pos)
            .ok_or_else(|| FetchError::Http3("EOF".into()))?,
    );
    pos += 1;
    let scid = buf
        .get(pos..pos + slen)
        .ok_or_else(|| FetchError::Http3("truncated SCID".into()))?
        .to_vec();
    Ok((dcid, scid))
}

/// Decodes one QUIC v1 packet starting at `offset` in `buf`, returning
/// `Some((space, pn, plaintext, peer_scid, next_offset))` or `None` if keys are not ready yet.
#[allow(clippy::type_complexity)]
pub(crate) fn decrypt_next_packet(
    buf: &mut [u8],
    offset: usize,
    local_cid_len: usize,
    spaces: &mut QuicSpaces,
) -> Result<(Option<(PacketSpace, u64, Vec<u8>, Option<Vec<u8>>)>, usize), FetchError> {
    if offset >= buf.len() {
        return Ok((None, buf.len()));
    }
    let first = buf[offset];
    let (space, pn_offset, pkt_end, peer_scid) = if (first & 0x80) != 0 {
        if offset + 7 > buf.len() {
            return Ok((None, buf.len()));
        }
        let ltype = (first >> 4) & 0x03;
        let space = match ltype {
            0x00 => PacketSpace::Initial,
            0x02 => PacketSpace::Handshake,
            _ => {
                return Err(FetchError::Http3(format!(
                    "unsupported QUIC long packet type {ltype}"
                )));
            }
        };
        let mut pos = offset + 5;
        let dlen = usize::from(
            *buf.get(pos)
                .ok_or_else(|| FetchError::Http3("EOF".into()))?,
        );
        pos += 1 + dlen;
        let slen = usize::from(
            *buf.get(pos)
                .ok_or_else(|| FetchError::Http3("EOF".into()))?,
        );
        pos += 1;
        let scid = buf
            .get(pos..pos + slen)
            .ok_or_else(|| FetchError::Http3("truncated SCID".into()))?
            .to_vec();
        pos += slen;
        if space == PacketSpace::Initial {
            let (tlen, ct) = decode_varint(&buf[pos..])?;
            pos += ct + (tlen as usize);
        }
        let (plen, cl) = decode_varint(&buf[pos..])?;
        pos += cl;
        let end = (pos + plen as usize).min(buf.len());
        (space, pos, end, Some(scid))
    } else {
        (
            PacketSpace::Application,
            offset + 1 + local_cid_len,
            buf.len(),
            None,
        )
    };

    let Some(keys) = spaces.keys[space as usize].as_ref() else {
        return Ok((None, pkt_end));
    };
    let slen = keys.remote.header.sample_len();
    if pn_offset + 4 + slen > pkt_end {
        return Err(FetchError::Http3("QUIC packet too short for sample".into()));
    }
    let mut sample = [0u8; 32];
    sample[..slen].copy_from_slice(&buf[pn_offset + 4..pn_offset + 4 + slen]);

    let pkt_slice = &mut buf[offset..pkt_end];
    let rel_pn = pn_offset - offset;
    let (hdr_part, pn_and_rest) = pkt_slice.split_at_mut(rel_pn);
    keys.remote
        .header
        .decrypt_in_place(&sample[..slen], &mut hdr_part[0], &mut pn_and_rest[..4])
        .map_err(|_| FetchError::Http3("QUIC header unprotect failed".into()))?;

    let pn_len = ((pkt_slice[0] & 0x03) + 1) as usize;
    let mut pn_bytes = 0u64;
    for &b in &pkt_slice[rel_pn..rel_pn + pn_len] {
        pn_bytes = (pn_bytes << 8) | u64::from(b);
    }
    let pn = decode_pn(
        spaces.largest_rx_pn[space as usize],
        pn_bytes,
        (pn_len as u32) * 8,
    );
    if pn > spaces.largest_rx_pn[space as usize] {
        spaces.largest_rx_pn[space as usize] = pn;
    }

    let (aad, cipher_and_tag) = pkt_slice.split_at_mut(rel_pn + pn_len);
    let plain = keys
        .remote
        .packet
        .decrypt_in_place(pn, aad, cipher_and_tag)
        .map_err(|err| FetchError::Tls(format!("QUIC decrypt failed: {err}")))?;
    Ok((Some((space, pn, plain.to_vec(), peer_scid)), pkt_end))
}
