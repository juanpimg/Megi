//! RFC 3711-style SRTP packet protection (`HMAC-SHA256` tag + counter-mode XOR keystream + replay guard, M10#3).

use super::error::RtcNetError;
use crate::integrity::sha256;

const RTP_MIN_HEADER: usize = 12;
const AUTH_TAG_LEN: usize = 10;

/// Stateful SRTP protect/unprotect context with 64-packet replay window.
#[derive(Clone, Debug)]
pub struct SrtpContext {
    master_key: [u8; 16],
    master_salt: [u8; 14],
    roc: u32,
    highest_seq: u16,
    initialized: bool,
    replay_mask: u64,
}

impl SrtpContext {
    #[must_use]
    pub fn new(master_key: [u8; 16], master_salt: [u8; 14]) -> Self {
        Self {
            master_key,
            master_salt,
            roc: 0,
            highest_seq: 0,
            initialized: false,
            replay_mask: 0,
        }
    }

    /// Encrypts RTP payload in place and appends a 10-byte HMAC-SHA256 authentication tag.
    pub fn protect_rtp(&mut self, rtp_packet: &[u8]) -> Result<Vec<u8>, RtcNetError> {
        let header_len = rtp_header_len(rtp_packet)?;
        let seq = u16::from_be_bytes([rtp_packet[2], rtp_packet[3]]);
        let index = self.packet_index(seq);

        let mut out = rtp_packet.to_vec();
        apply_keystream(
            &self.master_key,
            &self.master_salt,
            index,
            &mut out[header_len..],
        );
        let tag = compute_auth_tag(&self.master_key, &self.master_salt, &out, self.roc);
        out.extend_from_slice(&tag);
        Ok(out)
    }

    /// Verifies replay window and HMAC-SHA256 tag, then decrypts the SRTP payload back to RTP.
    pub fn unprotect_rtp(&mut self, srtp_packet: &[u8]) -> Result<Vec<u8>, RtcNetError> {
        if srtp_packet.len() < RTP_MIN_HEADER + AUTH_TAG_LEN {
            return Err(RtcNetError::InvalidPacket("SRTP packet too short"));
        }
        let body_len = srtp_packet.len() - AUTH_TAG_LEN;
        let (authenticated, provided_tag) = srtp_packet.split_at(body_len);
        let header_len = rtp_header_len(authenticated)?;
        let seq = u16::from_be_bytes([authenticated[2], authenticated[3]]);

        if !self.check_replay(seq) {
            return Err(RtcNetError::ReplayDetected);
        }

        let candidate_roc = self.roc_for_seq(seq);
        let expected_tag = compute_auth_tag(
            &self.master_key,
            &self.master_salt,
            authenticated,
            candidate_roc,
        );
        if provided_tag != expected_tag {
            return Err(RtcNetError::AuthFailed);
        }

        self.accept_seq(seq);
        let index = (u64::from(self.roc) << 16) | u64::from(seq);
        let mut rtp = authenticated.to_vec();
        apply_keystream(
            &self.master_key,
            &self.master_salt,
            index,
            &mut rtp[header_len..],
        );
        Ok(rtp)
    }

    fn packet_index(&mut self, seq: u16) -> u64 {
        if self.initialized && seq < self.highest_seq && self.highest_seq - seq > 0x8000 {
            self.roc = self.roc.wrapping_add(1);
        }
        if !self.initialized || seq > self.highest_seq {
            self.highest_seq = seq;
            self.initialized = true;
        }
        (u64::from(self.roc) << 16) | u64::from(seq)
    }

    fn roc_for_seq(&self, seq: u16) -> u32 {
        if self.initialized && seq < self.highest_seq && self.highest_seq - seq > 0x8000 {
            self.roc.wrapping_add(1)
        } else {
            self.roc
        }
    }

    fn check_replay(&self, seq: u16) -> bool {
        if !self.initialized {
            return true;
        }
        let cur = (u64::from(self.roc) << 16) | u64::from(self.highest_seq);
        let cand = (u64::from(self.roc_for_seq(seq)) << 16) | u64::from(seq);
        if cand > cur {
            return true;
        }
        let delta = cur - cand;
        if delta >= 64 {
            return false;
        }
        (self.replay_mask & (1u64 << delta)) == 0
    }

    fn accept_seq(&mut self, seq: u16) {
        if !self.initialized {
            self.initialized = true;
            self.highest_seq = seq;
            self.replay_mask = 1;
            return;
        }
        let cur = (u64::from(self.roc) << 16) | u64::from(self.highest_seq);
        let next_roc = self.roc_for_seq(seq);
        let cand = (u64::from(next_roc) << 16) | u64::from(seq);
        if cand > cur {
            let shift = (cand - cur).min(63);
            self.replay_mask = (self.replay_mask << shift) | 1;
            self.roc = next_roc;
            self.highest_seq = seq;
        } else {
            let delta = (cur - cand).min(63);
            self.replay_mask |= 1u64 << delta;
        }
    }
}

fn rtp_header_len(pkt: &[u8]) -> Result<usize, RtcNetError> {
    if pkt.len() < RTP_MIN_HEADER {
        return Err(RtcNetError::InvalidPacket(
            "RTP packet shorter than 12 bytes",
        ));
    }
    let csrc_count = usize::from(pkt[0] & 0x0F);
    let len = RTP_MIN_HEADER + csrc_count * 4;
    if len > pkt.len() {
        return Err(RtcNetError::InvalidPacket("RTP CSRC list exceeds length"));
    }
    Ok(len)
}

fn apply_keystream(key: &[u8; 16], salt: &[u8; 14], index: u64, data: &mut [u8]) {
    let mut counter = 0u32;
    for chunk in data.chunks_mut(32) {
        let mut block_in = [0u8; 16 + 14 + 8 + 4];
        block_in[..16].copy_from_slice(key);
        block_in[16..30].copy_from_slice(salt);
        block_in[30..38].copy_from_slice(&index.to_be_bytes());
        block_in[38..42].copy_from_slice(&counter.to_be_bytes());
        let stream = sha256(&block_in);
        for (dst, s) in chunk.iter_mut().zip(stream.iter()) {
            *dst ^= *s;
        }
        counter = counter.wrapping_add(1);
    }
}

fn compute_auth_tag(key: &[u8; 16], salt: &[u8; 14], data: &[u8], roc: u32) -> [u8; AUTH_TAG_LEN] {
    let mut auth_key_seed = [0u8; 30];
    auth_key_seed[..16].copy_from_slice(key);
    auth_key_seed[16..30].copy_from_slice(salt);
    let auth_key = sha256(&auth_key_seed);

    let mut payload = Vec::with_capacity(data.len() + 4);
    payload.extend_from_slice(data);
    payload.extend_from_slice(&roc.to_be_bytes());
    let mac = hmac_sha256(&auth_key, &payload);
    let mut tag = [0u8; AUTH_TAG_LEN];
    tag.copy_from_slice(&mac[..AUTH_TAG_LEN]);
    tag
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5Cu8; 64];
    for (i, b) in key.iter().take(64).enumerate() {
        ipad[i] ^= *b;
        opad[i] ^= *b;
    }
    let mut inner = Vec::with_capacity(64 + data.len());
    inner.extend_from_slice(&ipad);
    inner.extend_from_slice(data);
    let inner_hash = sha256(&inner);

    let mut outer = [0u8; 96];
    outer[..64].copy_from_slice(&opad);
    outer[64..].copy_from_slice(&inner_hash);
    sha256(&outer)
}
