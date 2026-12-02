//! RFC 5389 (STUN) & RFC 5766 (TURN) binary framing over UDP (M10#3).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use super::error::RtcNetError;
use crate::compression::crc32_ieee;

pub const STUN_MAGIC_COOKIE: u32 = 0x2112_A442;
const FINGERPRINT_XOR: u32 = 0x5354_554E;

const ATTR_LIFETIME: u16 = 0x000D;
const ATTR_XOR_PEER_ADDRESS: u16 = 0x0012;
const ATTR_DATA: u16 = 0x0013;
const ATTR_XOR_RELAYED_ADDRESS: u16 = 0x0016;
const ATTR_XOR_MAPPED_ADDRESS: u16 = 0x0020;
const ATTR_SOFTWARE: u16 = 0x8022;
const ATTR_FINGERPRINT: u16 = 0x8028;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StunClass {
    Request,
    Indication,
    SuccessResponse,
    ErrorResponse,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StunMethod {
    Binding,
    Allocate,
    CreatePermission,
    Send,
    Data,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StunMessage {
    pub class: StunClass,
    pub method: StunMethod,
    pub transaction_id: [u8; 12],
    pub xor_mapped_addr: Option<SocketAddr>,
    pub xor_relayed_addr: Option<SocketAddr>,
    pub xor_peer_addr: Option<SocketAddr>,
    pub data: Option<Vec<u8>>,
    pub lifetime_secs: Option<u32>,
    pub software: Option<String>,
}

impl StunMessage {
    #[must_use]
    pub fn binding_request(transaction_id: [u8; 12]) -> Self {
        Self::blank(StunClass::Request, StunMethod::Binding, transaction_id)
    }

    #[must_use]
    pub fn turn_allocate_request(transaction_id: [u8; 12], lifetime_secs: u32) -> Self {
        let mut msg = Self::blank(StunClass::Request, StunMethod::Allocate, transaction_id);
        msg.lifetime_secs = Some(lifetime_secs);
        msg
    }

    #[must_use]
    pub fn turn_send_indication(
        transaction_id: [u8; 12],
        peer: SocketAddr,
        payload: &[u8],
    ) -> Self {
        let mut msg = Self::blank(StunClass::Indication, StunMethod::Send, transaction_id);
        msg.xor_peer_addr = Some(peer);
        msg.data = Some(payload.to_vec());
        msg
    }

    fn blank(class: StunClass, method: StunMethod, transaction_id: [u8; 12]) -> Self {
        Self {
            class,
            method,
            transaction_id,
            xor_mapped_addr: None,
            xor_relayed_addr: None,
            xor_peer_addr: None,
            data: None,
            lifetime_secs: None,
            software: None,
        }
    }

    /// Encodes the STUN/TURN message and appends the RFC 5389 CRC32 `FINGERPRINT`.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut attrs = Vec::new();
        if let Some(addr) = self.xor_mapped_addr {
            push_xor_addr(
                &mut attrs,
                ATTR_XOR_MAPPED_ADDRESS,
                addr,
                self.transaction_id,
            );
        }
        if let Some(addr) = self.xor_relayed_addr {
            push_xor_addr(
                &mut attrs,
                ATTR_XOR_RELAYED_ADDRESS,
                addr,
                self.transaction_id,
            );
        }
        if let Some(addr) = self.xor_peer_addr {
            push_xor_addr(&mut attrs, ATTR_XOR_PEER_ADDRESS, addr, self.transaction_id);
        }
        if let Some(secs) = self.lifetime_secs {
            push_attr(&mut attrs, ATTR_LIFETIME, &secs.to_be_bytes());
        }
        if let Some(ref payload) = self.data {
            push_attr(&mut attrs, ATTR_DATA, payload);
        }
        if let Some(ref sw) = self.software {
            push_attr(&mut attrs, ATTR_SOFTWARE, sw.as_bytes());
        }

        let body_with_fp_len = (attrs.len() + 8) as u16;
        let msg_type = encode_msg_type(self.class, self.method);
        let mut out = Vec::with_capacity(20 + attrs.len() + 8);
        out.extend_from_slice(&msg_type.to_be_bytes());
        out.extend_from_slice(&body_with_fp_len.to_be_bytes());
        out.extend_from_slice(&STUN_MAGIC_COOKIE.to_be_bytes());
        out.extend_from_slice(&self.transaction_id);
        out.extend_from_slice(&attrs);

        let fp = crc32_ieee(&out) ^ FINGERPRINT_XOR;
        push_attr(&mut out, ATTR_FINGERPRINT, &fp.to_be_bytes());
        out
    }

    /// Decodes a STUN/TURN datagram and verifies `STUN_MAGIC_COOKIE` + `FINGERPRINT` if present.
    pub fn decode(packet: &[u8]) -> Result<Self, RtcNetError> {
        if packet.len() < 20 {
            return Err(RtcNetError::InvalidPacket("shorter than 20-byte header"));
        }
        if packet[0] & 0xC0 != 0 {
            return Err(RtcNetError::InvalidPacket("top two header bits non-zero"));
        }
        let cookie = u32::from_be_bytes([packet[4], packet[5], packet[6], packet[7]]);
        if cookie != STUN_MAGIC_COOKIE {
            return Err(RtcNetError::InvalidPacket("missing STUN magic cookie"));
        }
        let msg_len = u16::from_be_bytes([packet[2], packet[3]]) as usize;
        if !msg_len.is_multiple_of(4) || packet.len() < 20 + msg_len {
            return Err(RtcNetError::InvalidPacket("truncated or misaligned body"));
        }
        let msg_type = u16::from_be_bytes([packet[0], packet[1]]);
        let (class, method) = decode_msg_type(msg_type)?;
        let mut tx_id = [0u8; 12];
        tx_id.copy_from_slice(&packet[8..20]);

        let mut msg = Self::blank(class, method, tx_id);
        let body = &packet[20..20 + msg_len];
        let mut offset = 0;
        while offset + 4 <= body.len() {
            let attr_type = u16::from_be_bytes([body[offset], body[offset + 1]]);
            let attr_len = u16::from_be_bytes([body[offset + 2], body[offset + 3]]) as usize;
            let val_start = offset + 4;
            let val_end = val_start + attr_len;
            if val_end > body.len() {
                return Err(RtcNetError::InvalidPacket("attribute length out of bounds"));
            }
            let val = &body[val_start..val_end];
            match attr_type {
                ATTR_XOR_MAPPED_ADDRESS => {
                    msg.xor_mapped_addr = Some(decode_xor_addr(val, tx_id)?);
                }
                ATTR_XOR_RELAYED_ADDRESS => {
                    msg.xor_relayed_addr = Some(decode_xor_addr(val, tx_id)?);
                }
                ATTR_XOR_PEER_ADDRESS => {
                    msg.xor_peer_addr = Some(decode_xor_addr(val, tx_id)?);
                }
                ATTR_LIFETIME if val.len() == 4 => {
                    msg.lifetime_secs = Some(u32::from_be_bytes([val[0], val[1], val[2], val[3]]));
                }
                ATTR_DATA => msg.data = Some(val.to_vec()),
                ATTR_SOFTWARE => {
                    msg.software = Some(String::from_utf8_lossy(val).into_owned());
                }
                ATTR_FINGERPRINT if val.len() == 4 => {
                    let expected = u32::from_be_bytes([val[0], val[1], val[2], val[3]]);
                    let computed = crc32_ieee(&packet[..20 + offset]) ^ FINGERPRINT_XOR;
                    if expected != computed {
                        return Err(RtcNetError::FingerprintMismatch);
                    }
                }
                _ => {}
            }
            let padded = (attr_len + 3) & !3;
            offset = val_start + padded;
        }
        Ok(msg)
    }

    /// Converts a valid incoming request into a STUN/TURN success response for `peer`/`relay_addr`.
    #[must_use]
    pub fn into_server_response(self, peer: SocketAddr, relay_addr: SocketAddr) -> Option<Self> {
        if self.class != StunClass::Request {
            return None;
        }
        let mut resp = Self::blank(StunClass::SuccessResponse, self.method, self.transaction_id);
        resp.software = Some("Megi-RTC/1.0".to_owned());
        match self.method {
            StunMethod::Binding => resp.xor_mapped_addr = Some(peer),
            StunMethod::Allocate => {
                resp.xor_mapped_addr = Some(peer);
                resp.xor_relayed_addr = Some(relay_addr);
                resp.lifetime_secs = Some(self.lifetime_secs.unwrap_or(600).min(3600));
            }
            StunMethod::CreatePermission => resp.xor_peer_addr = self.xor_peer_addr,
            StunMethod::Send | StunMethod::Data => return None,
        }
        Some(resp)
    }
}

/// Processes a STUN/TURN request datagram from `peer` on `relay_addr`, returning an encoded response.
pub fn handle_stun_turn_datagram(
    datagram: &[u8],
    peer: SocketAddr,
    relay_addr: SocketAddr,
) -> Result<Option<Vec<u8>>, RtcNetError> {
    Ok(StunMessage::decode(datagram)?
        .into_server_response(peer, relay_addr)
        .map(|resp| resp.encode()))
}

fn encode_msg_type(class: StunClass, method: StunMethod) -> u16 {
    let c_bits = match class {
        StunClass::Request => 0x0000,
        StunClass::Indication => 0x0010,
        StunClass::SuccessResponse => 0x0100,
        StunClass::ErrorResponse => 0x0110,
    };
    let m: u16 = match method {
        StunMethod::Binding => 0x001,
        StunMethod::Allocate => 0x003,
        StunMethod::CreatePermission => 0x008,
        StunMethod::Send => 0x016,
        StunMethod::Data => 0x017,
    };
    c_bits | (m & 0x000F) | ((m & 0x0070) << 1) | ((m & 0x0F80) << 2)
}

fn decode_msg_type(raw: u16) -> Result<(StunClass, StunMethod), RtcNetError> {
    let class = match ((raw >> 8) & 1, (raw >> 4) & 1) {
        (0, 0) => StunClass::Request,
        (0, 1) => StunClass::Indication,
        (1, 0) => StunClass::SuccessResponse,
        _ => StunClass::ErrorResponse,
    };
    let m = (raw & 0x000F) | ((raw & 0x00E0) >> 1) | ((raw & 0x3E00) >> 2);
    let method = match m {
        0x001 => StunMethod::Binding,
        0x003 => StunMethod::Allocate,
        0x008 => StunMethod::CreatePermission,
        0x016 => StunMethod::Send,
        0x017 => StunMethod::Data,
        other => return Err(RtcNetError::UnsupportedMethod(other)),
    };
    Ok((class, method))
}

fn push_attr(dst: &mut Vec<u8>, kind: u16, value: &[u8]) {
    dst.extend_from_slice(&kind.to_be_bytes());
    dst.extend_from_slice(&(value.len() as u16).to_be_bytes());
    dst.extend_from_slice(value);
    let rem = value.len() % 4;
    if rem != 0 {
        dst.resize(dst.len() + (4 - rem), 0);
    }
}

fn push_xor_addr(dst: &mut Vec<u8>, kind: u16, addr: SocketAddr, tx_id: [u8; 12]) {
    let cookie = STUN_MAGIC_COOKIE.to_be_bytes();
    let xport = (addr.port() ^ ((STUN_MAGIC_COOKIE >> 16) as u16)).to_be_bytes();
    let mut val = Vec::with_capacity(20);
    val.push(0);
    match addr.ip() {
        IpAddr::V4(v4) => {
            val.push(0x01);
            val.extend_from_slice(&xport);
            for (b, c) in v4.octets().iter().zip(cookie.iter()) {
                val.push(b ^ c);
            }
        }
        IpAddr::V6(v6) => {
            val.push(0x02);
            val.extend_from_slice(&xport);
            let mut key = [0u8; 16];
            key[..4].copy_from_slice(&cookie);
            key[4..].copy_from_slice(&tx_id);
            for (b, k) in v6.octets().iter().zip(key.iter()) {
                val.push(b ^ k);
            }
        }
    }
    push_attr(dst, kind, &val);
}

fn decode_xor_addr(val: &[u8], tx_id: [u8; 12]) -> Result<SocketAddr, RtcNetError> {
    if val.len() < 4 {
        return Err(RtcNetError::InvalidPacket("short XOR address"));
    }
    let port = u16::from_be_bytes([val[2], val[3]]) ^ ((STUN_MAGIC_COOKIE >> 16) as u16);
    let cookie = STUN_MAGIC_COOKIE.to_be_bytes();
    match val[1] {
        0x01 if val.len() >= 8 => {
            let ip = Ipv4Addr::new(
                val[4] ^ cookie[0],
                val[5] ^ cookie[1],
                val[6] ^ cookie[2],
                val[7] ^ cookie[3],
            );
            Ok(SocketAddr::new(IpAddr::V4(ip), port))
        }
        0x02 if val.len() >= 20 => {
            let mut key = [0u8; 16];
            key[..4].copy_from_slice(&cookie);
            key[4..].copy_from_slice(&tx_id);
            let mut octets = [0u8; 16];
            for (i, dst) in octets.iter_mut().enumerate() {
                *dst = val[4 + i] ^ key[i];
            }
            Ok(SocketAddr::new(IpAddr::V6(Ipv6Addr::from(octets)), port))
        }
        _ => Err(RtcNetError::InvalidPacket("unsupported XOR address family")),
    }
}
