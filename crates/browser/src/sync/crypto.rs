//! Pure-Rust FIPS 180-4 SHA-256, PBKDF2-HMAC-SHA256, and Encrypt-then-MAC sync envelopes (M10#4).

use core::fmt;
use serde::{Deserialize, Serialize};

const PBKDF2_ROUNDS: u32 = 4096;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncError {
    IntegrityFailed,
    Serialization(String),
}

impl fmt::Display for SyncError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IntegrityFailed => f.write_str("sync envelope MAC or key verification failed"),
            Self::Serialization(msg) => write!(f, "sync serialization error: {msg}"),
        }
    }
}

impl std::error::Error for SyncError {}

/// Opaque end-to-end encrypted sync payload serialized between devices/relays.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EncryptedSyncEnvelope {
    version: u8,
    salt: Vec<u8>,
    nonce: Vec<u8>,
    ciphertext: Vec<u8>,
    tag: [u8; 32],
}

impl EncryptedSyncEnvelope {
    /// Derives `enc_key` + `mac_key` from `passphrase` and `salt`, encrypts `plaintext`,
    /// and authenticates `(version || salt || nonce || ciphertext)` with HMAC-SHA256.
    pub fn seal_bytes(passphrase: &str, salt: [u8; 16], nonce: [u8; 16], plaintext: &[u8]) -> Self {
        let master = pbkdf2_hmac_sha256(passphrase.as_bytes(), &salt, PBKDF2_ROUNDS);
        let enc_key = hmac_sha256(&master, b"megi-sync-enc-v1");
        let mac_key = hmac_sha256(&master, b"megi-sync-mac-v1");

        let mut ciphertext = plaintext.to_vec();
        apply_ctr_keystream(&enc_key, &nonce, &mut ciphertext);

        let tag = compute_envelope_mac(&mac_key, 1, &salt, &nonce, &ciphertext);
        Self {
            version: 1,
            salt: salt.to_vec(),
            nonce: nonce.to_vec(),
            ciphertext,
            tag,
        }
    }

    /// Verifies MAC in constant time and decrypts the envelope payload back to UTF-8/binary bytes.
    pub fn open_bytes(&self, passphrase: &str) -> Result<Vec<u8>, SyncError> {
        if self.version != 1 {
            return Err(SyncError::IntegrityFailed);
        }
        let master = pbkdf2_hmac_sha256(passphrase.as_bytes(), &self.salt, PBKDF2_ROUNDS);
        let enc_key = hmac_sha256(&master, b"megi-sync-enc-v1");
        let mac_key = hmac_sha256(&master, b"megi-sync-mac-v1");

        let expected = compute_envelope_mac(
            &mac_key,
            self.version,
            &self.salt,
            &self.nonce,
            &self.ciphertext,
        );
        if !ct_eq(&expected, &self.tag) {
            return Err(SyncError::IntegrityFailed);
        }

        let mut plaintext = self.ciphertext.clone();
        apply_ctr_keystream(&enc_key, &self.nonce, &mut plaintext);
        Ok(plaintext)
    }

    pub fn to_json(&self) -> Result<String, SyncError> {
        serde_json::to_string(self).map_err(|e| SyncError::Serialization(e.to_string()))
    }

    pub fn from_json(raw: &str) -> Result<Self, SyncError> {
        serde_json::from_str(raw).map_err(|e| SyncError::Serialization(e.to_string()))
    }

    #[cfg(test)]
    pub(crate) fn corrupt_ciphertext_byte_for_test(&mut self, idx: usize) {
        if let Some(b) = self.ciphertext.get_mut(idx) {
            *b ^= 0xFF;
        }
    }
}

fn compute_envelope_mac(
    mac_key: &[u8; 32],
    version: u8,
    salt: &[u8],
    nonce: &[u8],
    ciphertext: &[u8],
) -> [u8; 32] {
    let mut msg = Vec::with_capacity(1 + salt.len() + nonce.len() + ciphertext.len());
    msg.push(version);
    msg.extend_from_slice(salt);
    msg.extend_from_slice(nonce);
    msg.extend_from_slice(ciphertext);
    hmac_sha256(mac_key, &msg)
}

fn apply_ctr_keystream(key: &[u8; 32], nonce: &[u8], data: &mut [u8]) {
    let mut counter = 0u32;
    for chunk in data.chunks_mut(32) {
        let mut block = Vec::with_capacity(32 + nonce.len() + 4);
        block.extend_from_slice(key);
        block.extend_from_slice(nonce);
        block.extend_from_slice(&counter.to_be_bytes());
        let ks = sha256(&block);
        for (dst, k) in chunk.iter_mut().zip(ks.iter()) {
            *dst ^= *k;
        }
        counter = counter.wrapping_add(1);
    }
}

fn pbkdf2_hmac_sha256(password: &[u8], salt: &[u8], rounds: u32) -> [u8; 32] {
    let mut init = Vec::with_capacity(salt.len() + 4);
    init.extend_from_slice(salt);
    init.extend_from_slice(&1u32.to_be_bytes());
    let mut u = hmac_sha256(password, &init);
    let mut dk = u;
    for _ in 1..rounds {
        u = hmac_sha256(password, &u);
        for (d, b) in dk.iter_mut().zip(u.iter()) {
            *d ^= *b;
        }
    }
    dk
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut normalized = [0u8; 64];
    if key.len() > 64 {
        let h = sha256(key);
        normalized[..32].copy_from_slice(&h);
    } else {
        normalized[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5Cu8; 64];
    for i in 0..64 {
        ipad[i] ^= normalized[i];
        opad[i] ^= normalized[i];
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

fn ct_eq(a: &[u8; 32], b: &[u8; 32]) -> bool {
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[rustfmt::skip]
const K256: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut padded = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[4 * i],
                chunk[4 * i + 1],
                chunk[4 * i + 2],
                chunk[4 * i + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K256[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(delta);
        }
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}
