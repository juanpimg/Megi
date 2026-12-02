//! STUN (RFC 5389 / RFC 8489) message codec and a minimal UDP binding client.
//!
//! STUN is the discovery/connectivity protocol ICE uses before WebRTC can exchange media:
//! a peer sends a Binding request to a STUN/TURN server and learns its server-reflexive
//! transport address from `XOR-MAPPED-ADDRESS`. This module is the dependency-free,
//! `#![forbid(unsafe_code)]` foundation for the WebRTC work in M10: it owns the wire format,
//! the transaction ID, `MESSAGE-INTEGRITY` (HMAC-SHA1), `FINGERPRINT` (CRC-32) and the
//! attributes ICE needs (priority, controlling/controlled, use-candidate, mapped address).
//!
//! The decoder is defensive: lengths are checked against the datagram, attributes are
//! padded to four bytes, unknown comprehension-required attributes are retained as raw
//! attributes (so a caller can reject them per RFC 5389 §7.3.1) and no input can panic.
//! The client only talks UDP to the address it is given; tests use a loopback server.

use std::net::SocketAddr;

use codec::*;

/// STUN magic cookie (RFC 5389 §6).
pub const MAGIC_COOKIE: u32 = 0x2112_A442;
/// Fixed STUN header length in bytes.
pub const HEADER_LEN: usize = 20;
/// Maximum datagram size a STUN message may claim (RFC 5389 §7.2.2 recommends UDP).
pub const MAX_MESSAGE_LEN: usize = 65_535;
/// `MESSAGE-INTEGRITY` attribute type.
pub const ATTR_MESSAGE_INTEGRITY: u16 = 0x0008;
/// `FINGERPRINT` attribute type.
pub const ATTR_FINGERPRINT: u16 = 0x8028;
/// `XOR-MAPPED-ADDRESS` attribute type.
pub const ATTR_XOR_MAPPED_ADDRESS: u16 = 0x0020;
/// `MAPPED-ADDRESS` attribute type.
pub const ATTR_MAPPED_ADDRESS: u16 = 0x0001;
/// `USERNAME` attribute type.
pub const ATTR_USERNAME: u16 = 0x0006;
/// `ERROR-CODE` attribute type.
pub const ATTR_ERROR_CODE: u16 = 0x0009;
/// `REALM` attribute type.
pub const ATTR_REALM: u16 = 0x0014;
/// `NONCE` attribute type.
pub const ATTR_NONCE: u16 = 0x0015;
/// `SOFTWARE` attribute type.
pub const ATTR_SOFTWARE: u16 = 0x8022;
/// `PRIORITY` attribute type (ICE, RFC 8445).
pub const ATTR_PRIORITY: u16 = 0x0024;
/// `USE-CANDIDATE` attribute type (ICE).
pub const ATTR_USE_CANDIDATE: u16 = 0x0025;
/// `ICE-CONTROLLED` attribute type (ICE).
pub const ATTR_ICE_CONTROLLED: u16 = 0x8029;
/// `ICE-CONTROLLING` attribute type (ICE).
pub const ATTR_ICE_CONTROLLING: u16 = 0x802A;
/// `REQUESTED-TRANSPORT` attribute type (TURN, RFC 8656).
pub const ATTR_REQUESTED_TRANSPORT: u16 = 0x0019;
/// `XOR-RELAYED-ADDRESS` attribute type (TURN).
pub const ATTR_XOR_RELAYED_ADDRESS: u16 = 0x0016;
/// `LIFETIME` attribute type (TURN).
pub const ATTR_LIFETIME: u16 = 0x000D;

/// STUN message class (RFC 5389 §6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Request (0b00).
    Request,
    /// Indication (0b01).
    Indication,
    /// Success response (0b10).
    Success,
    /// Error response (0b11).
    Error,
}

impl Class {
    fn bits(self) -> u16 {
        match self {
            Self::Request => 0b00,
            Self::Indication => 0b01,
            Self::Success => 0b10,
            Self::Error => 0b11,
        }
    }

    fn from_bits(bits: u16) -> Self {
        match bits & 0b11 {
            0b00 => Self::Request,
            0b01 => Self::Indication,
            0b10 => Self::Success,
            _ => Self::Error,
        }
    }
}

/// STUN methods used by ICE and TURN (RFC 5389 §18, RFC 8656).
pub mod method {
    /// Binding (0x001).
    pub const BINDING: u16 = 0x001;
    /// Allocate (TURN, 0x003).
    pub const ALLOCATE: u16 = 0x003;
    /// Refresh (TURN, 0x004).
    pub const REFRESH: u16 = 0x004;
    /// Send (TURN, 0x006).
    pub const SEND: u16 = 0x006;
    /// Data (TURN, 0x007).
    pub const DATA: u16 = 0x007;
    /// CreatePermission (TURN, 0x008).
    pub const CREATE_PERMISSION: u16 = 0x008;
    /// ChannelBind (TURN, 0x009).
    pub const CHANNEL_BIND: u16 = 0x009;
}

/// One STUN attribute: a type, a value, and whether it must be understood.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attribute {
    /// Attribute type (RFC 5389 registry).
    pub kind: u16,
    /// Raw value bytes (without the four-byte padding).
    pub value: Vec<u8>,
    /// Original padding bytes after `value` (ignored by the spec, preserved for exact
    /// round-trips and `MESSAGE-INTEGRITY`, which hashes the wire bytes).
    pub padding: Vec<u8>,
}

impl Attribute {
    /// Builds an attribute from raw bytes.
    pub fn new(kind: u16, value: impl Into<Vec<u8>>) -> Self {
        Self {
            kind,
            value: value.into(),
            padding: Vec::new(),
        }
    }

    /// `true` for comprehension-required attributes (type < 0x8000, RFC 5389 §7.3.1).
    pub const fn is_comprehension_required(&self) -> bool {
        self.kind < 0x8000
    }

    /// The value as a big-endian `u32`, when the length is exactly four.
    pub fn as_u32(&self) -> Option<u32> {
        (self.value.len() == 4).then(|| {
            u32::from_be_bytes([self.value[0], self.value[1], self.value[2], self.value[3]])
        })
    }

    /// The value as UTF-8, when valid.
    pub fn as_text(&self) -> Option<&str> {
        std::str::from_utf8(&self.value).ok()
    }
}

/// A decoded STUN message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    /// Method (e.g. [`method::BINDING`]).
    pub method: u16,
    /// Message class.
    pub class: Class,
    /// 96-bit transaction ID.
    pub transaction_id: [u8; 12],
    /// Attributes in wire order.
    pub attributes: Vec<Attribute>,
}

impl Message {
    /// Builds a Binding request with a fresh transaction ID.
    pub fn binding_request(transaction_id: [u8; 12]) -> Self {
        Self {
            method: method::BINDING,
            class: Class::Request,
            transaction_id,
            attributes: Vec::new(),
        }
    }

    /// Builds a Binding success response for `request`.
    pub fn binding_success(request: &Message, mapped: SocketAddr) -> Self {
        let mut message = Self {
            method: method::BINDING,
            class: Class::Success,
            transaction_id: request.transaction_id,
            attributes: Vec::new(),
        };
        message.attributes.push(Attribute::new(
            ATTR_XOR_MAPPED_ADDRESS,
            xor_address(mapped, &request.transaction_id),
        ));
        message
    }

    /// Returns the first attribute of `kind`.
    pub fn get(&self, kind: u16) -> Option<&Attribute> {
        self.attributes
            .iter()
            .find(|attribute| attribute.kind == kind)
    }

    /// Returns all attributes of `kind`.
    pub fn get_all(&self, kind: u16) -> impl Iterator<Item = &Attribute> {
        self.attributes
            .iter()
            .filter(move |attribute| attribute.kind == kind)
    }

    /// Sets (replacing) the first attribute of `kind`, appending when absent.
    pub fn set(&mut self, attribute: Attribute) {
        if let Some(existing) = self
            .attributes
            .iter_mut()
            .find(|existing| existing.kind == attribute.kind)
        {
            *existing = attribute;
        } else {
            self.attributes.push(attribute);
        }
    }

    /// The decoded `XOR-MAPPED-ADDRESS` (or legacy `MAPPED-ADDRESS`) if present.
    pub fn mapped_address(&self) -> Option<SocketAddr> {
        self.get(ATTR_XOR_MAPPED_ADDRESS)
            .and_then(|attribute| decode_xor_address(&attribute.value, &self.transaction_id))
            .or_else(|| {
                self.get(ATTR_MAPPED_ADDRESS)
                    .and_then(|attribute| decode_address(&attribute.value))
            })
    }

    /// The `ERROR-CODE` as `(code, reason)`.
    pub fn error_code(&self) -> Option<(u16, String)> {
        let attribute = self.get(ATTR_ERROR_CODE)?;
        decode_error_code(&attribute.value)
    }

    /// Encodes the message without integrity/fingerprint.
    pub fn encode(&self) -> Vec<u8> {
        let mut attributes = Vec::new();
        for attribute in &self.attributes {
            encode_attribute(&mut attributes, attribute);
        }
        let message_type = encode_type(self.method, self.class);
        let mut out = Vec::with_capacity(HEADER_LEN + attributes.len());
        out.extend_from_slice(&message_type.to_be_bytes());
        out.extend_from_slice(&(attributes.len() as u16).to_be_bytes());
        out.extend_from_slice(&MAGIC_COOKIE.to_be_bytes());
        out.extend_from_slice(&self.transaction_id);
        out.extend_from_slice(&attributes);
        out
    }

    /// Decodes a STUN message, validating the header and every attribute length.
    pub fn decode(bytes: &[u8]) -> Result<Self, StunError> {
        if bytes.len() < HEADER_LEN {
            return Err(StunError::Truncated);
        }
        if bytes.len() > MAX_MESSAGE_LEN {
            return Err(StunError::TooLarge);
        }
        let message_type = u16::from_be_bytes([bytes[0], bytes[1]]);
        if message_type & 0xC000 != 0 {
            return Err(StunError::InvalidType);
        }
        let length = u16::from_be_bytes([bytes[2], bytes[3]]) as usize;
        if !length.is_multiple_of(4) {
            return Err(StunError::InvalidLength);
        }
        if HEADER_LEN + length > bytes.len() {
            return Err(StunError::Truncated);
        }
        let cookie = u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        if cookie != MAGIC_COOKIE {
            return Err(StunError::BadMagicCookie);
        }
        let mut transaction_id = [0u8; 12];
        transaction_id.copy_from_slice(&bytes[8..20]);
        let mut attributes = Vec::new();
        let mut offset = HEADER_LEN;
        let end = HEADER_LEN + length;
        while offset < end {
            if offset + 4 > end {
                return Err(StunError::InvalidLength);
            }
            let kind = u16::from_be_bytes([bytes[offset], bytes[offset + 1]]);
            let value_len = u16::from_be_bytes([bytes[offset + 2], bytes[offset + 3]]) as usize;
            let value_start = offset + 4;
            let value_end = value_start
                .checked_add(value_len)
                .ok_or(StunError::InvalidLength)?;
            if value_end > end {
                return Err(StunError::InvalidLength);
            }
            let padded = value_len.div_ceil(4) * 4;
            if value_start + padded > end {
                return Err(StunError::InvalidLength);
            }
            let padding_end = value_start + padded;
            attributes.push(Attribute {
                kind,
                value: bytes[value_start..value_end].to_vec(),
                padding: bytes[value_end..padding_end].to_vec(),
            });
            offset = padding_end;
        }
        Ok(Self {
            method: decode_method(message_type),
            class: Class::from_bits(decode_class_bits(message_type)),
            transaction_id,
            attributes,
        })
    }

    /// Appends `MESSAGE-INTEGRITY` computed with `key`, then `FINGERPRINT`.
    ///
    /// `MESSAGE-INTEGRITY` must be the last attribute before `FINGERPRINT` (RFC 5389 §15.4);
    /// this helper removes any previous copies and appends fresh ones.
    pub fn add_integrity_and_fingerprint(&mut self, key: &[u8]) {
        self.attributes.retain(|attribute| {
            attribute.kind != ATTR_MESSAGE_INTEGRITY && attribute.kind != ATTR_FINGERPRINT
        });
        let digest = self.integrity_for(key);
        self.attributes
            .push(Attribute::new(ATTR_MESSAGE_INTEGRITY, digest));
        let fingerprint = self.fingerprint();
        self.attributes
            .push(Attribute::new(ATTR_FINGERPRINT, fingerprint.to_be_bytes()));
    }

    /// Verifies the `MESSAGE-INTEGRITY` attribute with `key`.
    pub fn verify_integrity(&self, key: &[u8]) -> bool {
        let Some(index) = self
            .attributes
            .iter()
            .position(|attribute| attribute.kind == ATTR_MESSAGE_INTEGRITY)
        else {
            return false;
        };
        let expected = self.integrity_for_at(key, index);
        self.attributes[index]
            .value
            .as_slice()
            .eq_ignore_ascii_case(&expected)
    }

    /// Verifies the `FINGERPRINT` attribute.
    pub fn verify_fingerprint(&self) -> bool {
        let Some(index) = self
            .attributes
            .iter()
            .position(|attribute| attribute.kind == ATTR_FINGERPRINT)
        else {
            return false;
        };
        let expected = self.fingerprint_at(index).to_be_bytes();
        self.attributes[index].value.as_slice() == expected
    }

    fn integrity_for(&self, key: &[u8]) -> [u8; 20] {
        self.integrity_for_at(key, self.attributes.len())
    }

    fn integrity_for_at(&self, key: &[u8], index: usize) -> [u8; 20] {
        let prefix = self.encoded_prefix(index);
        hmac_sha1(key, &prefix)
    }

    fn fingerprint(&self) -> u32 {
        self.fingerprint_at(self.attributes.len())
    }

    fn fingerprint_at(&self, index: usize) -> u32 {
        let prefix = self.encoded_prefix(index);
        crc32(&prefix) ^ 0x5354_554E
    }

    /// Encodes the header plus all attributes before `index`, patching the header length to
    /// include the attribute at `index` (RFC 5389 §15.4 / §15.5).
    fn encoded_prefix(&self, index: usize) -> Vec<u8> {
        let mut attributes = Vec::new();
        for attribute in &self.attributes[..index] {
            encode_attribute(&mut attributes, attribute);
        }
        let included = self
            .attributes
            .get(index)
            .map(|attribute| 4 + attribute.value.len().div_ceil(4) * 4)
            .unwrap_or(0);
        let message_type = encode_type(self.method, self.class);
        let mut out = Vec::with_capacity(HEADER_LEN + attributes.len());
        out.extend_from_slice(&message_type.to_be_bytes());
        out.extend_from_slice(&((attributes.len() + included) as u16).to_be_bytes());
        out.extend_from_slice(&MAGIC_COOKIE.to_be_bytes());
        out.extend_from_slice(&self.transaction_id);
        out.extend_from_slice(&attributes);
        out
    }
}

/// Errors produced while decoding a STUN message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StunError {
    /// Fewer than 20 bytes.
    Truncated,
    /// The message claims more than the datagram carries.
    InvalidLength,
    /// The top two type bits are set (not a STUN message).
    InvalidType,
    /// The magic cookie is not `0x2112A442`.
    BadMagicCookie,
    /// The datagram exceeds [`MAX_MESSAGE_LEN`].
    TooLarge,
}

impl std::fmt::Display for StunError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Truncated => formatter.write_str("truncated STUN message"),
            Self::InvalidLength => formatter.write_str("invalid STUN attribute length"),
            Self::InvalidType => formatter.write_str("not a STUN message type"),
            Self::BadMagicCookie => formatter.write_str("bad STUN magic cookie"),
            Self::TooLarge => formatter.write_str("STUN message too large"),
        }
    }
}

impl std::error::Error for StunError {}

mod client;
mod codec;
#[cfg(test)]
mod tests;

pub use client::{ClientError, binding_request};
pub use codec::{decode_address, decode_xor_address, xor_address};
