//! M10#3 TDD tests for pure-Rust WebRTC networking (`crates/net/src/rtc`):
//! RFC 5389 STUN, RFC 5766 TURN framing over loopback UDP, RFC 4566/8829 SDP, RFC 3711 SRTP.

use std::net::UdpSocket;
use std::time::Duration;

use megi_net::rtc::{
    IceCandidateDesc, MediaSection, RtcNetError, SdpType, SessionDescription, SrtpContext,
    StunClass, StunMessage, StunMethod, handle_stun_turn_datagram,
};

#[test]
fn stun_binding_roundtrip_over_loopback_udp_decodes_xor_mapped_addr_and_fingerprint() {
    let server = UdpSocket::bind("127.0.0.1:0").expect("bind server");
    let client = UdpSocket::bind("127.0.0.1:0").expect("bind client");
    server.set_read_timeout(Some(Duration::from_secs(2))).ok();
    client.set_read_timeout(Some(Duration::from_secs(2))).ok();

    let server_addr = server.local_addr().unwrap();
    let client_addr = client.local_addr().unwrap();
    let tx_id = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];

    let req = StunMessage::binding_request(tx_id);
    client
        .send_to(&req.encode(), server_addr)
        .expect("send binding req");

    let mut buf = [0u8; 1024];
    let (n, peer) = server.recv_from(&mut buf).expect("recv req");
    let reply = handle_stun_turn_datagram(&buf[..n], peer, server_addr)
        .expect("handle stun")
        .expect("binding response");
    server.send_to(&reply, peer).expect("send response");

    let (rn, _) = client.recv_from(&mut buf).expect("recv resp");
    let decoded = StunMessage::decode(&buf[..rn]).expect("decode binding resp");
    assert_eq!(decoded.class, StunClass::SuccessResponse);
    assert_eq!(decoded.method, StunMethod::Binding);
    assert_eq!(decoded.transaction_id, tx_id);
    assert_eq!(decoded.xor_mapped_addr, Some(client_addr));
}

#[test]
fn turn_allocate_and_send_data_indication_over_loopback_udp() {
    let server = UdpSocket::bind("127.0.0.1:0").expect("bind relay");
    let client = UdpSocket::bind("127.0.0.1:0").expect("bind client");
    let relay_addr = server.local_addr().unwrap();
    let tx_id = [0xAA; 12];

    let alloc = StunMessage::turn_allocate_request(tx_id, 600);
    client.send_to(&alloc.encode(), relay_addr).unwrap();
    let mut buf = [0u8; 1024];
    let (n, peer) = server.recv_from(&mut buf).unwrap();
    let resp_bytes = handle_stun_turn_datagram(&buf[..n], peer, relay_addr)
        .unwrap()
        .unwrap();
    let resp = StunMessage::decode(&resp_bytes).unwrap();
    assert_eq!(resp.class, StunClass::SuccessResponse);
    assert_eq!(resp.method, StunMethod::Allocate);
    assert_eq!(resp.xor_relayed_addr, Some(relay_addr));
    assert_eq!(resp.lifetime_secs, Some(600));

    let peer_target = "127.0.0.1:49999".parse().unwrap();
    let ind = StunMessage::turn_send_indication(tx_id, peer_target, b"hello-turn");
    let raw_ind = ind.encode();
    let decoded_ind = StunMessage::decode(&raw_ind).unwrap();
    assert_eq!(decoded_ind.class, StunClass::Indication);
    assert_eq!(decoded_ind.method, StunMethod::Send);
    assert_eq!(decoded_ind.xor_peer_addr, Some(peer_target));
    assert_eq!(decoded_ind.data.as_deref(), Some(b"hello-turn".as_slice()));
}

#[test]
fn sdp_offer_answer_parse_and_serialize_roundtrips_ice_and_fingerprint() {
    let offer = SessionDescription {
        sdp_type: SdpType::Offer,
        origin_user: "megi".to_owned(),
        origin_id: 4242,
        session_name: "MegiCall".to_owned(),
        media: vec![
            MediaSection {
                kind: "video".to_owned(),
                port: 9,
                proto: "UDP/TLS/RTP/SAVPF".to_owned(),
                fmts: vec!["96".to_owned()],
                mid: "0".to_owned(),
                ice_ufrag: "ufragA".to_owned(),
                ice_pwd: "secretpassword1234567890".to_owned(),
                fingerprint: "sha-256 AA:BB:CC:DD".to_owned(),
                candidates: vec![IceCandidateDesc {
                    foundation: "1".to_owned(),
                    component: 1,
                    protocol: "udp".to_owned(),
                    priority: 2122260223,
                    address: "127.0.0.1".to_owned(),
                    port: 54321,
                    typ: "host".to_owned(),
                }],
            },
            MediaSection {
                kind: "application".to_owned(),
                port: 9,
                proto: "UDP/DTLS/SCTP".to_owned(),
                fmts: vec!["webrtc-datachannel".to_owned()],
                mid: "1".to_owned(),
                ice_ufrag: "ufragA".to_owned(),
                ice_pwd: "secretpassword1234567890".to_owned(),
                fingerprint: "sha-256 AA:BB:CC:DD".to_owned(),
                candidates: vec![],
            },
        ],
    };

    let wire = offer.to_sdp_string();
    let parsed = SessionDescription::parse(SdpType::Offer, &wire).expect("parse sdp");
    assert_eq!(parsed, offer);
}

#[test]
fn srtp_protect_unprotect_detects_tampering_and_replay() {
    let key = [0x11u8; 16];
    let salt = [0x22u8; 14];
    let mut sender = SrtpContext::new(key, salt);
    let mut receiver = SrtpContext::new(key, salt);

    // Minimal RFC 3550 12-byte RTP header (V=2, PT=96, seq=1, ts=100, ssrc=0x01020304) + payload
    let mut rtp = vec![
        0x80, 96, 0x00, 0x01, 0x00, 0x00, 0x00, 0x64, 0x01, 0x02, 0x03, 0x04,
    ];
    rtp.extend_from_slice(b"frame-payload-bytes");

    let protected = sender.protect_rtp(&rtp).expect("protect");
    assert_ne!(&protected[12..protected.len() - 10], b"frame-payload-bytes");

    let unprotected = receiver.unprotect_rtp(&protected).expect("unprotect");
    assert_eq!(unprotected, rtp);

    // Replay of exact same packet must be rejected
    assert_eq!(
        receiver.unprotect_rtp(&protected),
        Err(RtcNetError::ReplayDetected)
    );

    // Next sequence packet tampered before arrival must fail HMAC auth tag
    let mut rtp2 = rtp;
    rtp2[3] = 2;
    let mut tampered = sender.protect_rtp(&rtp2).expect("protect seq 2");
    tampered[13] ^= 0xFF;
    assert_eq!(
        receiver.unprotect_rtp(&tampered),
        Err(RtcNetError::AuthFailed)
    );
}
