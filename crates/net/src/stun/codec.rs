//! STUN wire helpers: TLV attributes, XOR addresses, HMAC-SHA1, CRC-32.

use super::*;
use crate::integrity::sha1;

pub(super) fn encode_attribute(out: &mut Vec<u8>, attribute: &Attribute) {
    let length = attribute.value.len() as u16;
    out.extend_from_slice(&attribute.kind.to_be_bytes());
    out.extend_from_slice(&length.to_be_bytes());
    out.extend_from_slice(&attribute.value);
    let padding = attribute.value.len().div_ceil(4) * 4 - attribute.value.len();
    if attribute.padding.len() == padding {
        out.extend_from_slice(&attribute.padding);
    } else {
        out.extend(std::iter::repeat_n(0u8, padding));
    }
}

pub(super) fn encode_type(method: u16, class: Class) -> u16 {
    (method & 0x000F)
        | ((method & 0x0070) << 1)
        | ((method & 0x0F80) << 2)
        | ((class.bits() & 0x01) << 4)
        | ((class.bits() & 0x02) << 7)
}

pub(super) fn decode_method(message_type: u16) -> u16 {
    (message_type & 0x000F) | ((message_type & 0x00E0) >> 1) | ((message_type & 0x3E00) >> 2)
}

pub(super) fn decode_class_bits(message_type: u16) -> u16 {
    ((message_type >> 4) & 0x01) | ((message_type >> 7) & 0x02)
}

/// Encodes an IPv4/IPv6 socket address as `XOR-MAPPED-ADDRESS` value bytes.
///
/// The IPv6 form XORs the address with the magic cookie followed by the message
/// transaction ID (RFC 5389 §15.2), so the caller must pass the same ID used in the header.
pub fn xor_address(address: SocketAddr, transaction_id: &[u8; 12]) -> Vec<u8> {
    let mut value = Vec::with_capacity(20);
    match address {
        SocketAddr::V4(v4) => {
            value.push(0);
            value.push(0x01);
            let port = v4.port() ^ ((MAGIC_COOKIE >> 16) as u16);
            value.extend_from_slice(&port.to_be_bytes());
            let cookie = MAGIC_COOKIE.to_be_bytes();
            let octets = v4.ip().octets();
            for (index, octet) in octets.iter().enumerate() {
                value.push(octet ^ cookie[index]);
            }
        }
        SocketAddr::V6(v6) => {
            value.push(0);
            value.push(0x02);
            let port = v6.port() ^ ((MAGIC_COOKIE >> 16) as u16);
            value.extend_from_slice(&port.to_be_bytes());
            let mut mask = [0u8; 16];
            mask[..4].copy_from_slice(&MAGIC_COOKIE.to_be_bytes());
            mask[4..].copy_from_slice(transaction_id);
            for (index, octet) in v6.ip().octets().iter().enumerate() {
                value.push(octet ^ mask[index]);
            }
        }
    }
    value
}

/// Decodes `XOR-MAPPED-ADDRESS` value bytes (IPv4, or IPv6 with `transaction_id`).
pub fn decode_xor_address(value: &[u8], transaction_id: &[u8; 12]) -> Option<SocketAddr> {
    decode_address_with_mask(value, true, transaction_id)
}

/// Decodes legacy `MAPPED-ADDRESS` value bytes.
pub fn decode_address(value: &[u8]) -> Option<SocketAddr> {
    decode_address_with_mask(value, false, &[0u8; 12])
}

fn decode_address_with_mask(
    value: &[u8],
    xored: bool,
    transaction_id: &[u8; 12],
) -> Option<SocketAddr> {
    if value.len() < 4 {
        return None;
    }
    let family = value[1];
    let raw_port = u16::from_be_bytes([value[2], value[3]]);
    let port = if xored {
        raw_port ^ ((MAGIC_COOKIE >> 16) as u16)
    } else {
        raw_port
    };
    match family {
        0x01 if value.len() >= 8 => {
            let cookie = MAGIC_COOKIE.to_be_bytes();
            let mut octets = [0u8; 4];
            for (index, octet) in octets.iter_mut().enumerate() {
                *octet = value[4 + index] ^ if xored { cookie[index] } else { 0 };
            }
            Some(SocketAddr::from((octets, port)))
        }
        0x02 if value.len() >= 20 => {
            let mut mask = [0u8; 16];
            mask[..4].copy_from_slice(&MAGIC_COOKIE.to_be_bytes());
            mask[4..].copy_from_slice(transaction_id);
            let mut octets = [0u8; 16];
            for (index, octet) in octets.iter_mut().enumerate() {
                *octet = value[4 + index] ^ if xored { mask[index] } else { 0 };
            }
            Some(SocketAddr::from((octets, port)))
        }
        _ => None,
    }
}

pub(super) fn decode_error_code(value: &[u8]) -> Option<(u16, String)> {
    if value.len() < 4 {
        return None;
    }
    let class = (value[2] & 0x07) as u16;
    let number = value[3] as u16;
    let code = class * 100 + number;
    let reason = String::from_utf8_lossy(&value[4..]).into_owned();
    Some((code, reason))
}

pub(super) fn hmac_sha1(key: &[u8], data: &[u8]) -> [u8; 20] {
    const BLOCK: usize = 64;
    let mut normalized = [0u8; BLOCK];
    if key.len() > BLOCK {
        normalized[..20].copy_from_slice(&sha1(key));
    } else {
        normalized[..key.len()].copy_from_slice(key);
    }
    let mut inner = Vec::with_capacity(BLOCK + data.len());
    let mut outer = Vec::with_capacity(BLOCK + 20);
    for byte in normalized {
        inner.push(byte ^ 0x36);
        outer.push(byte ^ 0x5C);
    }
    inner.extend_from_slice(data);
    outer.extend_from_slice(&sha1(&inner));
    sha1(&outer)
}

pub(super) fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}
