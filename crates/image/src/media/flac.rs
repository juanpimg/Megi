//! Native RFC 9639 FLAC lossless audio decoder (M6#6).

use super::{AudioCodec, AudioTrack, MediaError, MediaLimits};

struct BitReader<'a> {
    data: &'a [u8],
    bit_pos: usize,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, bit_pos: 0 }
    }

    fn read_bits(&mut self, n: u32) -> Result<u64, MediaError> {
        if n == 0 {
            return Ok(0);
        }
        if n > 56 || self.bit_pos + (n as usize) > self.data.len() * 8 {
            return Err(MediaError::Truncated("FLAC bitstream"));
        }
        let mut out = 0u64;
        for _ in 0..n {
            let byte = self.data[self.bit_pos / 8];
            let bit = (byte >> (7 - (self.bit_pos % 8))) & 1;
            out = (out << 1) | u64::from(bit);
            self.bit_pos += 1;
        }
        Ok(out)
    }

    fn read_signed(&mut self, n: u32) -> Result<i64, MediaError> {
        let raw = self.read_bits(n)?;
        let sign_bit = 1u64 << (n - 1);
        if (raw & sign_bit) != 0 {
            Ok((raw | !((1u64 << n) - 1)) as i64)
        } else {
            Ok(raw as i64)
        }
    }

    fn align_byte(&mut self) {
        let rem = self.bit_pos % 8;
        if rem != 0 {
            self.bit_pos += 8 - rem;
        }
    }

    fn read_utf8_u64(&mut self) -> Result<u64, MediaError> {
        self.align_byte();
        let first = self.read_bits(8)? as u8;
        if first < 0x80 {
            return Ok(u64::from(first));
        }
        let ones = first.leading_ones() as usize;
        if !(2..=7).contains(&ones) {
            return Err(MediaError::InvalidContainer("invalid FLAC UTF-8 integer"));
        }
        let mask = (1u8 << (7 - ones)) - 1;
        let mut val = u64::from(first & mask);
        for _ in 1..ones {
            let cont = self.read_bits(8)? as u8;
            val = (val << 6) | u64::from(cont & 0x3f);
        }
        Ok(val)
    }
}

/// Decodes a native RFC 9639 `fLaC` lossless audio stream (`STREAMINFO` + frames).
pub(crate) fn decode_flac(bytes: &[u8], limits: &MediaLimits) -> Result<AudioTrack, MediaError> {
    if bytes.len() < 42 || &bytes[..4] != b"fLaC" {
        return Err(MediaError::InvalidContainer("not a fLaC stream"));
    }
    let mut pos = 4usize;
    let mut si_rate = 0u32;
    let mut si_channels = 0u16;
    let mut si_bps = 0u32;
    let mut si_total_samples = 0u64;
    let mut saw_streaminfo = false;

    loop {
        let hdr = bytes
            .get(pos..pos + 4)
            .ok_or(MediaError::Truncated("FLAC block"))?;
        let is_last = (hdr[0] & 0x80) != 0;
        let btype = hdr[0] & 0x7f;
        let len = (usize::from(hdr[1]) << 16) | (usize::from(hdr[2]) << 8) | usize::from(hdr[3]);
        pos += 4;
        let body = bytes
            .get(pos..pos + len)
            .ok_or(MediaError::Truncated("FLAC block body"))?;
        if btype == 0 && body.len() >= 18 {
            let packed = u64::from_be_bytes(body[10..18].try_into().unwrap());
            si_rate = ((packed >> 44) & 0xf_ffff) as u32;
            si_channels = (((packed >> 41) & 0x7) as u16) + 1;
            si_bps = (((packed >> 36) & 0x1f) as u32) + 1;
            si_total_samples = packed & ((1u64 << 36) - 1);
            saw_streaminfo = true;
        }
        pos += len;
        if is_last {
            break;
        }
    }

    if !saw_streaminfo || si_rate == 0 || si_channels == 0 {
        return Err(MediaError::InvalidContainer("invalid FLAC STREAMINFO"));
    }

    let mut out_samples = Vec::new();
    let mut r = BitReader::new(&bytes[pos..]);
    while r.bit_pos + 16 <= r.data.len() * 8 {
        r.align_byte();
        let sync = r.read_bits(15)?;
        if (sync >> 1) != 0x3ffe {
            break;
        }
        let _blocking = r.read_bits(1)?;
        let bs_code = r.read_bits(4)? as u8;
        let _sr_code = r.read_bits(4)? as u8;
        let ch_assign = r.read_bits(4)? as u8;
        let bps_code = r.read_bits(3)? as u8;
        let _res = r.read_bits(1)?;
        let _frame_no = r.read_utf8_u64()?;

        let block_size: usize = match bs_code {
            1 => 192,
            2..=5 => 576 << (bs_code - 2),
            6 => (r.read_bits(8)? as usize) + 1,
            7 => (r.read_bits(16)? as usize) + 1,
            8..=15 => 256 << (bs_code - 8),
            _ => return Err(MediaError::InvalidContainer("reserved FLAC block size")),
        };
        let bps = match bps_code {
            0 => si_bps,
            1 => 8,
            2 => 12,
            4 => 16,
            5 => 20,
            6 => 24,
            7 => 32,
            _ => return Err(MediaError::InvalidContainer("reserved FLAC bps")),
        };
        let _crc8 = r.read_bits(8)?;

        let channels = if ch_assign <= 7 {
            usize::from(ch_assign) + 1
        } else {
            2
        };
        if out_samples.len().saturating_add(block_size * channels) > limits.max_audio_samples {
            return Err(MediaError::LimitExceeded {
                what: "FLAC audio samples",
                limit: limits.max_audio_samples as u64,
                actual: (out_samples.len() + block_size * channels) as u64,
            });
        }

        let mut ch_bufs = vec![vec![0i64; block_size]; channels];
        for (c_idx, buf) in ch_bufs.iter_mut().enumerate() {
            let eff_bps = match (ch_assign, c_idx) {
                (8 | 10, 1) | (9, 0) => bps + 1,
                _ => bps,
            };
            decode_flac_subframe(&mut r, eff_bps, block_size, buf)?;
        }
        if ch_bufs.len() >= 2 && (8..=10).contains(&ch_assign) {
            let (left_slice, right_slice) = ch_bufs.split_at_mut(1);
            for (l, r_ch) in left_slice[0].iter_mut().zip(right_slice[0].iter_mut()) {
                match ch_assign {
                    8 => *r_ch = *l - *r_ch,
                    9 => *l += *r_ch,
                    10 => {
                        let side = *r_ch;
                        let mid = (*l << 1) | (side & 1);
                        *l = (mid + side) >> 1;
                        *r_ch = (mid - side) >> 1;
                    }
                    _ => {}
                }
            }
        }
        let scale = (1u64 << (bps - 1)) as f64;
        for i in 0..block_size {
            for ch in &ch_bufs {
                out_samples.push(((ch[i] as f64) / scale) as f32);
            }
        }
        r.align_byte();
        let _crc16 = r.read_bits(16)?;
    }

    let total_frames = if si_total_samples > 0 {
        si_total_samples
    } else {
        (out_samples.len() / usize::from(si_channels)) as u64
    };
    Ok(AudioTrack {
        codec: AudioCodec::Flac,
        sample_rate: si_rate,
        channels: si_channels,
        duration_secs: (total_frames as f64) / f64::from(si_rate),
        samples: out_samples,
    })
}

fn decode_flac_subframe(
    r: &mut BitReader<'_>,
    bps: u32,
    block_size: usize,
    out: &mut [i64],
) -> Result<(), MediaError> {
    let hdr = r.read_bits(8)? as u8;
    if (hdr & 0x80) != 0 {
        return Err(MediaError::InvalidContainer(
            "FLAC subframe padding non-zero",
        ));
    }
    let stype = (hdr >> 1) & 0x3f;
    let wasted = if (hdr & 1) != 0 {
        let mut w = 1u32;
        while r.read_bits(1)? == 0 {
            w += 1;
        }
        w
    } else {
        0
    };
    // RFC 9639 §9.2.2: the wasted-bit count MUST leave at least one bit per sample.
    if wasted >= bps {
        return Err(MediaError::InvalidContainer(
            "FLAC wasted bits exceed bit depth",
        ));
    }
    let eff_bps = bps - wasted;
    if stype == 0 {
        let v = r.read_signed(eff_bps)?;
        out.fill(v << wasted);
    } else if stype == 1 {
        for slot in out.iter_mut() {
            *slot = r.read_signed(eff_bps)? << wasted;
        }
    } else if (8..=12).contains(&stype) {
        let order = usize::from(stype - 8);
        for slot in out.iter_mut().take(order) {
            *slot = r.read_signed(eff_bps)?;
        }
        decode_flac_residual(r, order, block_size, out)?;
        for i in order..block_size {
            let pred = match order {
                0 => 0,
                1 => out[i - 1],
                2 => 2 * out[i - 1] - out[i - 2],
                3 => 3 * out[i - 1] - 3 * out[i - 2] + out[i - 3],
                4 => 4 * out[i - 1] - 6 * out[i - 2] + 4 * out[i - 3] - out[i - 4],
                _ => 0,
            };
            out[i] = flac_bounded_sample(out[i] + pred, eff_bps)?;
        }
        if wasted > 0 {
            for slot in out.iter_mut() {
                *slot <<= wasted;
            }
        }
    } else if stype >= 32 {
        let order = usize::from(stype - 31);
        for slot in out.iter_mut().take(order) {
            *slot = r.read_signed(eff_bps)?;
        }
        let prec = (r.read_bits(4)? as u32) + 1;
        // RFC 9639 §9.2.6, Table 1 and Appendix B.4: a negative prediction right
        // shift is a forbidden pattern, so the frame is rejected instead of being
        // decoded with the shift clamped to zero.
        let shift = r.read_signed(5)?;
        if !(0..64).contains(&shift) {
            return Err(MediaError::InvalidContainer("FLAC LPC negative shift"));
        }
        let mut coeffs = Vec::with_capacity(order);
        for _ in 0..order {
            coeffs.push(r.read_signed(prec)?);
        }
        decode_flac_residual(r, order, block_size, out)?;
        for i in order..block_size {
            let mut sum = 0i64;
            for (j, &c) in coeffs.iter().enumerate() {
                sum += c * out[i - j - 1];
            }
            out[i] = flac_bounded_sample(out[i] + (sum >> shift), eff_bps)?;
        }
        if wasted > 0 {
            for s in out.iter_mut() {
                *s <<= wasted;
            }
        }
    } else {
        return Err(MediaError::UnsupportedCodec(
            "unsupported FLAC subframe type",
        ));
    }
    Ok(())
}

fn decode_flac_residual(
    r: &mut BitReader<'_>,
    order: usize,
    block_size: usize,
    out: &mut [i64],
) -> Result<(), MediaError> {
    let coding = r.read_bits(2)?;
    // RFC 9639 §9.2.7, Table 23: coding methods 0b10 and 0b11 are reserved.
    if coding > 1 {
        return Err(MediaError::InvalidContainer(
            "reserved FLAC residual coding method",
        ));
    }
    let param_bits = if coding == 0 { 4 } else { 5 };
    let esc_val = (1u64 << param_bits) - 1;
    let p_order = r.read_bits(4)? as usize;
    let n_parts = 1usize << p_order;
    // RFC 9639 §9.2.7: the block size MUST be evenly divisible by the number of
    // partitions, and each partition MUST hold more samples than the predictor
    // order. Checking both here keeps the per-partition counts below from
    // underflowing and keeps every write inside `out`.
    let per_part = block_size >> p_order;
    if !block_size.is_multiple_of(n_parts) || per_part <= order {
        return Err(MediaError::InvalidContainer(
            "FLAC residual partition order",
        ));
    }
    let mut idx = order;
    for part in 0..n_parts {
        let count = per_part - if part == 0 { order } else { 0 };
        let rice_param = r.read_bits(param_bits)?;
        let samples = out
            .get_mut(idx..idx + count)
            .ok_or(MediaError::InvalidContainer(
                "FLAC residual partition order",
            ))?;
        idx += count;
        if rice_param == esc_val {
            let raw_bits = r.read_bits(5)? as u32;
            for sample in samples.iter_mut() {
                *sample = if raw_bits == 0 {
                    0
                } else {
                    r.read_signed(raw_bits)?
                };
            }
        } else {
            for sample in samples.iter_mut() {
                let mut q = 0u64;
                while r.read_bits(1)? == 0 {
                    q += 1;
                }
                let rem = r.read_bits(rice_param as u32)?;
                let unsigned = (q << rice_param) | rem;
                // RFC 9639 §9.2.7.3: residual sample values MUST be below 2^31 in
                // absolute value, so a folded value of 2^32 or more is invalid.
                if unsigned > (1u64 << 32) - 1 {
                    return Err(MediaError::InvalidContainer(
                        "FLAC residual sample out of range",
                    ));
                }
                *sample = if (unsigned & 1) == 0 {
                    (unsigned >> 1) as i64
                } else {
                    -((unsigned >> 1) as i64) - 1
                };
            }
        }
    }
    Ok(())
}

/// Keeps a reconstructed sample inside the subframe bit depth: RFC 9639 §6 lists
/// "decoded sample values exceed the range offered by the bit depth" as invalid
/// data. Bounding every stored sample also keeps the fixed/LPC predictor arithmetic
/// well inside `i64`, so hostile input cannot overflow it.
fn flac_bounded_sample(value: i64, bps: u32) -> Result<i64, MediaError> {
    let bound = 1i64 << (bps - 1);
    if !(-bound..bound).contains(&value) {
        return Err(MediaError::InvalidContainer("FLAC sample out of range"));
    }
    Ok(value)
}
