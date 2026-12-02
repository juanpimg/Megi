//! STUN codec tests, including the RFC 5769 sample vectors.

use super::*;
use std::net::{SocketAddr, UdpSocket};
use std::time::Duration;

// RFC 5769 §2.1: sample Binding request (username "evtj:h6vY", password
// "VOkJxbRl1RmTxUk/WvJxBt").
const SAMPLE_REQUEST: &[u8] = &[
    0x00, 0x01, 0x00, 0x58, 0x21, 0x12, 0xA4, 0x42, 0xB7, 0xE7, 0xA7, 0x01, 0xBC, 0x34, 0xD6, 0x86,
    0xFA, 0x87, 0xDF, 0xAE, 0x80, 0x22, 0x00, 0x10, 0x53, 0x54, 0x55, 0x4E, 0x20, 0x74, 0x65, 0x73,
    0x74, 0x20, 0x63, 0x6C, 0x69, 0x65, 0x6E, 0x74, 0x00, 0x24, 0x00, 0x04, 0x6E, 0x00, 0x01, 0xFF,
    0x80, 0x29, 0x00, 0x08, 0x93, 0x2F, 0xF9, 0xB1, 0x51, 0x26, 0x3B, 0x36, 0x00, 0x06, 0x00, 0x09,
    0x65, 0x76, 0x74, 0x6A, 0x3A, 0x68, 0x36, 0x76, 0x59, 0x20, 0x20, 0x20, 0x00, 0x08, 0x00, 0x14,
    0x9A, 0xEA, 0xA7, 0x0C, 0xBF, 0xD8, 0xCB, 0x56, 0x78, 0x1E, 0xF2, 0xB5, 0xB2, 0xD3, 0xF2, 0x49,
    0xC1, 0xB5, 0x71, 0xA2, 0x80, 0x28, 0x00, 0x04, 0xE5, 0x7A, 0x3B, 0xCF,
];

// RFC 5769 §2.2: sample Binding success response for the request above.
const SAMPLE_RESPONSE: &[u8] = &[
    0x01, 0x01, 0x00, 0x3C, 0x21, 0x12, 0xA4, 0x42, 0xB7, 0xE7, 0xA7, 0x01, 0xBC, 0x34, 0xD6, 0x86,
    0xFA, 0x87, 0xDF, 0xAE, 0x80, 0x22, 0x00, 0x0B, 0x74, 0x65, 0x73, 0x74, 0x20, 0x76, 0x65, 0x63,
    0x74, 0x6F, 0x72, 0x20, 0x00, 0x20, 0x00, 0x08, 0x00, 0x01, 0xA1, 0x47, 0xE1, 0x12, 0xA6, 0x43,
    0x00, 0x08, 0x00, 0x14, 0x2B, 0x91, 0xF5, 0x99, 0xFD, 0x9E, 0x90, 0xC3, 0x8C, 0x74, 0x89, 0xF9,
    0x2A, 0xF9, 0xBA, 0x53, 0xF0, 0x6B, 0xE7, 0xD7, 0x80, 0x28, 0x00, 0x04, 0xC0, 0x7D, 0x4C, 0x96,
];

const PASSWORD: &[u8] = b"VOkJxbRl1RmTxUk/WvJxBt";

#[test]
fn rfc5769_request_roundtrips_and_verifies_integrity() {
    let message = Message::decode(SAMPLE_REQUEST).expect("decode RFC 5769 request");
    assert_eq!(message.method, method::BINDING);
    assert_eq!(message.class, Class::Request);
    assert_eq!(
        message.transaction_id,
        [
            0xB7, 0xE7, 0xA7, 0x01, 0xBC, 0x34, 0xD6, 0x86, 0xFA, 0x87, 0xDF, 0xAE
        ]
    );
    assert_eq!(message.encode(), SAMPLE_REQUEST);
    assert!(message.verify_integrity(PASSWORD), "MESSAGE-INTEGRITY");
    assert!(message.verify_fingerprint(), "FINGERPRINT");
}

#[test]
fn rfc5769_response_decodes_xor_mapped_address_and_integrity() {
    let message = Message::decode(SAMPLE_RESPONSE).expect("decode RFC 5769 response");
    assert_eq!(message.class, Class::Success);
    assert_eq!(
        message.mapped_address(),
        Some("192.0.2.1:32853".parse().unwrap())
    );
    assert!(message.verify_integrity(PASSWORD));
    assert!(message.verify_fingerprint());
    assert_eq!(message.encode(), SAMPLE_RESPONSE);
}

#[test]
fn ipv6_xor_mapped_address_roundtrips() {
    let address: SocketAddr = "[2001:db8::1]:3478".parse().unwrap();
    let message = Message {
        method: method::BINDING,
        class: Class::Success,
        transaction_id: [7u8; 12],
        attributes: vec![Attribute::new(
            ATTR_XOR_MAPPED_ADDRESS,
            xor_address(address, &[7u8; 12]),
        )],
    };
    assert_eq!(message.mapped_address(), Some(address));
    let reparsed = Message::decode(&message.encode()).expect("decode");
    assert_eq!(reparsed.mapped_address(), Some(address));
}

#[test]
fn unknown_attributes_are_preserved_and_flagged() {
    let mut request = Message::binding_request([1u8; 12]);
    request
        .attributes
        .push(Attribute::new(0x002F, vec![1, 2, 3]));
    request.attributes.push(Attribute::new(0x802F, vec![4, 5]));
    let decoded = Message::decode(&request.encode()).expect("decode");
    assert_eq!(decoded.get(0x002F).unwrap().value, vec![1, 2, 3]);
    assert!(decoded.get(0x002F).unwrap().is_comprehension_required());
    assert!(!decoded.get(0x802F).unwrap().is_comprehension_required());
    assert_eq!(decoded.encode(), request.encode());
}

#[test]
fn truncated_and_malformed_messages_are_rejected() {
    assert_eq!(Message::decode(&[]), Err(StunError::Truncated));
    assert_eq!(
        Message::decode(&SAMPLE_REQUEST[..10]),
        Err(StunError::Truncated)
    );
    let mut bad_cookie = SAMPLE_REQUEST.to_vec();
    bad_cookie[4] ^= 0xFF;
    assert_eq!(Message::decode(&bad_cookie), Err(StunError::BadMagicCookie));
    let mut bad_length = SAMPLE_REQUEST.to_vec();
    bad_length[2] = 0x00;
    bad_length[3] = 0x59;
    assert_eq!(Message::decode(&bad_length), Err(StunError::InvalidLength));
}

#[test]
fn error_response_exposes_code_and_reason() {
    let message = Message {
        method: method::BINDING,
        class: Class::Error,
        transaction_id: [2u8; 12],
        attributes: vec![Attribute::new(
            ATTR_ERROR_CODE,
            vec![
                0, 0, 4, 1, b'F', b'o', b'r', b'b', b'i', b'd', b'd', b'e', b'n',
            ],
        )],
    };
    let decoded = Message::decode(&message.encode()).expect("decode");
    assert_eq!(decoded.error_code(), Some((401, "Forbidden".to_owned())));
}

#[test]
fn binding_request_uses_a_transaction_id_and_parses_the_response() {
    let server = UdpSocket::bind(("127.0.0.1", 0)).expect("bind fake STUN server");
    let address = server.local_addr().expect("server address");
    let handle = std::thread::spawn(move || {
        let mut buffer = [0u8; 1500];
        let (len, peer) = server.recv_from(&mut buffer).expect("recv request");
        let request = Message::decode(&buffer[..len]).expect("decode request");
        let response = Message::binding_success(&request, peer);
        server
            .send_to(&response.encode(), peer)
            .expect("send response");
    });
    let (mapped, local) =
        binding_request(address, Duration::from_secs(2)).expect("binding request");
    handle.join().expect("server thread");
    assert_eq!(mapped.port(), local.port());
    assert!(mapped.ip().is_loopback());
}
