//! # Dependency-Free DEFLATE (RFC 1951) + zlib (RFC 1950) compression
//!
//! The PNG encoder needs real compression to keep golden-image fixtures
//! small (the previous *stored* DEFLATE writer produced a 1.92 MB PNG for
//! 800×600 RGBA). Following `docs/ARCHITECTURE.md` §3.1 this is implemented
//! in-tree without external crates:
//!
//! - **LZ77** with a 32 KiB window, greedy longest-match search, a 3-byte
//!   hash table with bounded hash chains (max match 258, chain limit tuned for
//!   the short-lived encode pass).
//! - **Huffman fixed** blocks (`BTYPE=01`, RFC 1951 §3.2.6) with the literal/
//!   length and distance code tables; a fixed Huffman table already compresses
//!   the long zero runs produced by PNG row filtering extremely well.
//! - **zlib wrapper**: `CMF=0x78` (`CM=deflate`, 32 KiB window), `FLG=0x01`
//!   (valid FCHECK, no preset dictionary), the DEFLATE payload and the
//!   big-endian Adler-32 of the *uncompressed* data (RFC 1950 §2.2, §9).
//!
//! The encoder is deterministic: the hash chain search order, the greedy match
//! choice and the fixed Huffman codes are all pure functions of the input.

mod lz77;
mod tables;

#[cfg(test)]
mod tests;

pub(crate) use lz77::*;
pub(crate) use tables::*;

/// Computes the Adler-32 checksum of `bytes` (RFC 1950 §9).
///
/// Lives here rather than in `png` so the deflate compressor does not
/// depend on the PNG module (which depends on deflate for its IDAT
/// stream): the cycle is broken at this one pure-function edge.
pub fn adler32(bytes: &[u8]) -> u32 {
    const MOD: u32 = 65_521;
    const CHUNK: usize = 5_552;
    let mut a = 1u32;
    let mut b = 0u32;
    for chunk in bytes.chunks(CHUNK) {
        let mut tail = chunk;
        while tail.len() >= 8 {
            // b += 8*a + 8*b0 + 7*b1 + ... + 1*b7  (adler recurrence over 8
            // bytes); computed in u64 then reduced per chunk as before.
            let block: &[u8; 8] = tail[..8].try_into().expect("slice of 8");
            let sum: u32 = block.iter().map(|&byte| u32::from(byte)).sum();
            let weighted: u32 = block
                .iter()
                .enumerate()
                .map(|(index, &byte)| (8 - index as u32) * u32::from(byte))
                .sum();
            b += 8 * a + weighted;
            a += sum;
            tail = &tail[8..];
        }
        for &byte in tail {
            a += u32::from(byte);
            b += a;
        }
        a %= MOD;
        b %= MOD;
    }
    (b << 16) | a
}

/// Compresses `data` into a zlib stream (RFC 1950) with a fixed-Huffman
/// DEFLATE payload.
///
/// The output is deterministic and contains no timestamps or metadata.
pub fn zlib_compress(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() / 4 + 64);
    out.extend_from_slice(&[0x78, 0x01]);
    out.extend_from_slice(&deflate_fixed(data));
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

/// Compresses `data` into a zlib stream that only uses run matches (distance 1)
/// and the fixed Huffman tree.
///
/// Filtered PNG scanlines are dominated by repeated bytes, so one length/distance
/// pair per run replaces the hash-chain search of [`zlib_compress`]. The pass is
/// linear and allocation-free beyond the output. The stream decodes to exactly
/// `data`; only the byte layout differs from the LZ77 encoder.
pub fn zlib_compress_runs(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() / 2 + 64);
    out.extend_from_slice(&[0x78, 0x01]);
    out.extend_from_slice(&deflate_runs(data));
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

/// Raw DEFLATE payload of [`zlib_compress_runs`]: one final fixed-Huffman block.
fn deflate_runs(data: &[u8]) -> Vec<u8> {
    let mut writer = BitWriter::with_capacity(data.len() / 2 + 64);
    // BFINAL=1, BTYPE=01 (fixed Huffman codes).
    writer.write_bits(1, 1);
    writer.write_bits(1, 2);
    let mut position = 0usize;
    while position < data.len() {
        if position > 0 && data[position] == data[position - 1] {
            // A distance-1 match copies the byte before `position`, so it repeats
            // the run that is already in the output.
            let previous = data[position - 1];
            let mut run = 1usize;
            while run < MAX_MATCH && position + run < data.len() && data[position + run] == previous
            {
                run += 1;
            }
            if run >= MIN_MATCH {
                let (length_symbol, extra_bits, extra_value) = length_code(run);
                write_fixed_literal(&mut writer, length_symbol);
                if extra_bits > 0 {
                    writer.write_bits(extra_value, extra_bits);
                }
                // Distance 1 is distance symbol 0 with no extra bits.
                writer.write_huffman(0, 5);
                position += run;
                continue;
            }
        }
        write_fixed_literal(&mut writer, u16::from(data[position]));
        position += 1;
    }
    // End-of-block symbol.
    write_fixed_literal(&mut writer, 256);
    writer.finish()
}

/// Compresses `data` and returns the DEFLATE payload only (useful for tests).
pub fn deflate(data: &[u8]) -> Vec<u8> {
    deflate_fixed(data)
}
