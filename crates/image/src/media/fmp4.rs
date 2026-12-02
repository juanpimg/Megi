//! Pure safe Rust ISO/IEC 14496-12 fMP4 (DASH) container parser and test segment builder (YT-1).

use super::{MediaError, MediaLimits};

const MAX_BOX_DEPTH: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fmp4TrackInit {
    track_id: u32,
    timescale: u32,
    codec_fourcc: [u8; 4],
    width: u16,
    height: u16,
}

impl Fmp4TrackInit {
    #[must_use]
    pub fn track_id(&self) -> u32 {
        self.track_id
    }

    #[must_use]
    pub fn timescale(&self) -> u32 {
        self.timescale
    }

    #[must_use]
    pub fn codec_fourcc(&self) -> [u8; 4] {
        self.codec_fourcc
    }

    #[must_use]
    pub fn dimensions(&self) -> (u16, u16) {
        (self.width, self.height)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fmp4Sample {
    duration_ticks: u32,
    keyframe: bool,
    data: Vec<u8>,
}

impl Fmp4Sample {
    #[must_use]
    pub fn duration_ticks(&self) -> u32 {
        self.duration_ticks
    }

    #[must_use]
    pub fn keyframe(&self) -> bool {
        self.keyframe
    }

    #[must_use]
    pub fn data(&self) -> &[u8] {
        &self.data
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fmp4Fragment {
    track_id: u32,
    base_decode_time: u64,
    samples: Vec<Fmp4Sample>,
}

impl Fmp4Fragment {
    #[must_use]
    pub fn track_id(&self) -> u32 {
        self.track_id
    }

    #[must_use]
    pub fn base_decode_time(&self) -> u64 {
        self.base_decode_time
    }

    #[must_use]
    pub fn samples(&self) -> &[Fmp4Sample] {
        &self.samples
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedFmp4 {
    tracks: Vec<Fmp4TrackInit>,
    fragments: Vec<Fmp4Fragment>,
}

impl ParsedFmp4 {
    #[must_use]
    pub fn tracks(&self) -> &[Fmp4TrackInit] {
        &self.tracks
    }

    #[must_use]
    pub fn fragments(&self) -> &[Fmp4Fragment] {
        &self.fragments
    }
}

struct PendingMoof {
    track_id: u32,
    base_decode_time: u64,
    sample_specs: Vec<(u32, u32, bool)>,
}

/// Parses an ISO BMFF init segment (`moov`) and/or media segments (`moof` + `mdat`).
pub fn parse_fmp4(bytes: &[u8], limits: &MediaLimits) -> Result<ParsedFmp4, MediaError> {
    if bytes.len() > limits.max_input_bytes {
        return Err(MediaError::LimitExceeded {
            what: "fmp4 input bytes",
            limit: limits.max_input_bytes as u64,
            actual: bytes.len() as u64,
        });
    }
    let mut out = ParsedFmp4::default();
    let mut pending_moof: Option<PendingMoof> = None;

    for (box_type, payload) in iter_boxes(bytes)? {
        match &box_type {
            b"moov" => parse_moov(payload, &mut out.tracks, 0)?,
            b"moof" => pending_moof = Some(parse_moof(payload)?),
            b"mdat" => {
                if let Some(moof) = pending_moof.take() {
                    let samples = slice_mdat_samples(payload, &moof.sample_specs)?;
                    out.fragments.push(Fmp4Fragment {
                        track_id: moof.track_id,
                        base_decode_time: moof.base_decode_time,
                        samples,
                    });
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

type BoxSlice<'a> = ([u8; 4], &'a [u8]);

fn iter_boxes(mut data: &[u8]) -> Result<Vec<BoxSlice<'_>>, MediaError> {
    let mut out = Vec::new();
    while !data.is_empty() {
        if data.len() < 8 {
            return Err(MediaError::Truncated("isobmff box header"));
        }
        let raw_size = u32::from_be_bytes([data[0], data[1], data[2], data[3]]) as usize;
        let box_type: [u8; 4] = [data[4], data[5], data[6], data[7]];
        let (hdr_len, total) = match raw_size {
            0 => (8, data.len()),
            1 => {
                if data.len() < 16 {
                    return Err(MediaError::Truncated("isobmff 64-bit box header"));
                }
                let ext = u64::from_be_bytes(data[8..16].try_into().unwrap());
                let size = usize::try_from(ext)
                    .map_err(|_| MediaError::InvalidContainer("isobmff box size overflow"))?;
                (16, size)
            }
            n => (8, n),
        };
        if total < hdr_len || total > data.len() {
            return Err(MediaError::Truncated("isobmff box payload"));
        }
        out.push((box_type, &data[hdr_len..total]));
        data = &data[total..];
    }
    Ok(out)
}

fn parse_moov(
    payload: &[u8],
    tracks: &mut Vec<Fmp4TrackInit>,
    depth: usize,
) -> Result<(), MediaError> {
    if depth >= MAX_BOX_DEPTH {
        return Err(MediaError::InvalidContainer("isobmff nesting limit"));
    }
    for (kind, sub) in iter_boxes(payload)? {
        if &kind == b"trak"
            && let Some(trk) = parse_trak(sub, depth + 1)?
        {
            tracks.push(trk);
        }
    }
    Ok(())
}

fn parse_trak(payload: &[u8], depth: usize) -> Result<Option<Fmp4TrackInit>, MediaError> {
    if depth >= MAX_BOX_DEPTH {
        return Err(MediaError::InvalidContainer("isobmff nesting limit"));
    }
    let mut track_id = 1u32;
    let mut timescale = 1000u32;
    let mut codec_fourcc = [0u8; 4];
    let mut width = 0u16;
    let mut height = 0u16;

    for (kind, sub) in iter_boxes(payload)? {
        match &kind {
            b"tkhd" if sub.len() >= 24 => {
                let off = if sub[0] == 1 { 20 } else { 12 };
                if sub.len() >= off + 4 {
                    track_id = u32::from_be_bytes(sub[off..off + 4].try_into().unwrap());
                }
            }
            b"mdia" => {
                for (mk, msub) in iter_boxes(sub)? {
                    match &mk {
                        b"mdhd" if msub.len() >= 16 => {
                            let off = if msub[0] == 1 { 20 } else { 12 };
                            if msub.len() >= off + 4 {
                                let ts = u32::from_be_bytes(msub[off..off + 4].try_into().unwrap());
                                if ts > 0 {
                                    timescale = ts;
                                }
                            }
                        }
                        b"minf" => {
                            for (ik, isub) in iter_boxes(msub)? {
                                if &ik == b"stbl" {
                                    for (sk, ssub) in iter_boxes(isub)? {
                                        if &sk == b"stsd"
                                            && let Some((c, w, h)) = parse_stsd(ssub)?
                                        {
                                            codec_fourcc = c;
                                            width = w;
                                            height = h;
                                        }
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    if codec_fourcc == [0u8; 4] {
        return Ok(None);
    }
    Ok(Some(Fmp4TrackInit {
        track_id,
        timescale,
        codec_fourcc,
        width,
        height,
    }))
}

fn parse_stsd(payload: &[u8]) -> Result<Option<([u8; 4], u16, u16)>, MediaError> {
    if payload.len() < 8 {
        return Err(MediaError::Truncated("stsd box"));
    }
    let entries = iter_boxes(&payload[8..])?;
    let Some((fourcc, entry)) = entries.into_iter().next() else {
        return Ok(None);
    };
    let (w, h) = if entry.len() >= 32 {
        (
            u16::from_be_bytes([entry[24], entry[25]]),
            u16::from_be_bytes([entry[26], entry[27]]),
        )
    } else {
        (0, 0)
    };
    Ok(Some((fourcc, w, h)))
}

fn parse_moof(payload: &[u8]) -> Result<PendingMoof, MediaError> {
    let mut track_id = 1u32;
    let mut base_decode_time = 0u64;
    let mut sample_specs = Vec::new();

    for (kind, sub) in iter_boxes(payload)? {
        if &kind == b"traf" {
            for (tk, tsub) in iter_boxes(sub)? {
                match &tk {
                    b"tfhd" if tsub.len() >= 8 => {
                        track_id = u32::from_be_bytes(tsub[4..8].try_into().unwrap());
                    }
                    b"tfdt" if tsub.len() >= 8 => {
                        base_decode_time = if tsub[0] == 1 && tsub.len() >= 12 {
                            u64::from_be_bytes(tsub[4..12].try_into().unwrap())
                        } else {
                            u64::from(u32::from_be_bytes(tsub[4..8].try_into().unwrap()))
                        };
                    }
                    b"trun" => {
                        sample_specs = parse_trun(tsub)?;
                    }
                    _ => {}
                }
            }
        }
    }
    Ok(PendingMoof {
        track_id,
        base_decode_time,
        sample_specs,
    })
}

fn parse_trun(payload: &[u8]) -> Result<Vec<(u32, u32, bool)>, MediaError> {
    if payload.len() < 8 {
        return Err(MediaError::Truncated("trun box"));
    }
    let flags = u32::from_be_bytes([0, payload[1], payload[2], payload[3]]);
    let count = u32::from_be_bytes(payload[4..8].try_into().unwrap()) as usize;
    let mut off = 8usize;
    if flags & 0x0001 != 0 {
        off += 4;
    }
    if flags & 0x0004 != 0 {
        off += 4;
    }
    let has_dur = flags & 0x0100 != 0;
    let has_size = flags & 0x0200 != 0;
    let has_flags = flags & 0x0400 != 0;
    let has_comp = flags & 0x0800 != 0;

    let mut specs = Vec::with_capacity(count.min(4096));
    for _ in 0..count {
        let mut dur = 0u32;
        let mut size = 0u32;
        let mut keyframe = true;
        if has_dur {
            let s = payload
                .get(off..off + 4)
                .ok_or(MediaError::Truncated("trun dur"))?;
            dur = u32::from_be_bytes(s.try_into().unwrap());
            off += 4;
        }
        if has_size {
            let s = payload
                .get(off..off + 4)
                .ok_or(MediaError::Truncated("trun size"))?;
            size = u32::from_be_bytes(s.try_into().unwrap());
            off += 4;
        }
        if has_flags {
            let s = payload
                .get(off..off + 4)
                .ok_or(MediaError::Truncated("trun flags"))?;
            let f = u32::from_be_bytes(s.try_into().unwrap());
            // ISO BMFF §8.8.8.2: bit 16 = sample_is_non_sync_sample
            keyframe = (f & 0x0001_0000) == 0;
            off += 4;
        }
        if has_comp {
            if off + 4 > payload.len() {
                return Err(MediaError::Truncated("trun comp"));
            }
            off += 4;
        }
        specs.push((dur, size, keyframe));
    }
    Ok(specs)
}

fn slice_mdat_samples(
    mdat: &[u8],
    specs: &[(u32, u32, bool)],
) -> Result<Vec<Fmp4Sample>, MediaError> {
    let mut off = 0usize;
    let mut out = Vec::with_capacity(specs.len());
    for &(duration_ticks, size, keyframe) in specs {
        let end = off
            .checked_add(size as usize)
            .ok_or(MediaError::Truncated("mdat sample size"))?;
        let slice = mdat
            .get(off..end)
            .ok_or(MediaError::Truncated("mdat sample payload"))?;
        out.push(Fmp4Sample {
            duration_ticks,
            keyframe,
            data: slice.to_vec(),
        });
        off = end;
    }
    Ok(out)
}

fn wrap_box(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + payload.len());
    out.extend_from_slice(&((8 + payload.len()) as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(payload);
    out
}

/// Builds a valid synthetic ISO BMFF init segment (`ftyp` + `moov`) for unit/integration tests.
#[must_use]
pub fn build_test_fmp4_init(
    track_id: u32,
    timescale: u32,
    codec_fourcc: &[u8; 4],
    width: u16,
    height: u16,
) -> Vec<u8> {
    let mut ftyp_body = b"dash\0\0\0\0iso5mp42".to_vec();
    let ftyp = wrap_box(b"ftyp", &ftyp_body);
    ftyp_body.clear();

    let mut tkhd = vec![0u8; 24];
    tkhd[12..16].copy_from_slice(&track_id.to_be_bytes());
    let tkhd_box = wrap_box(b"tkhd", &tkhd);

    let mut mdhd = vec![0u8; 16];
    mdhd[12..16].copy_from_slice(&timescale.to_be_bytes());
    let mdhd_box = wrap_box(b"mdhd", &mdhd);

    let mut entry = vec![0u8; 32];
    entry[24..26].copy_from_slice(&width.to_be_bytes());
    entry[26..28].copy_from_slice(&height.to_be_bytes());
    let sample_entry = wrap_box(codec_fourcc, &entry);
    let mut stsd_body = vec![0u8; 8];
    stsd_body[7] = 1;
    stsd_body.extend_from_slice(&sample_entry);
    let stbl = wrap_box(b"stbl", &wrap_box(b"stsd", &stsd_body));
    let minf = wrap_box(b"minf", &stbl);
    let mut mdia_body = mdhd_box;
    mdia_body.extend_from_slice(&minf);
    let mdia = wrap_box(b"mdia", &mdia_body);

    let mut trak_body = tkhd_box;
    trak_body.extend_from_slice(&mdia);
    let moov = wrap_box(b"moov", &wrap_box(b"trak", &trak_body));

    let mut out = ftyp;
    out.extend_from_slice(&moov);
    out
}

/// Builds a valid synthetic ISO BMFF media segment (`moof` + `mdat`) for unit/integration tests.
#[must_use]
pub fn build_test_fmp4_media_segment(
    track_id: u32,
    base_decode_time: u64,
    samples: &[(u32, &[u8], bool)],
) -> Vec<u8> {
    let mut tfhd = vec![0u8; 8];
    tfhd[4..8].copy_from_slice(&track_id.to_be_bytes());
    let tfhd_box = wrap_box(b"tfhd", &tfhd);

    let mut tfdt = Vec::with_capacity(12);
    tfdt.extend_from_slice(&[1, 0, 0, 0]);
    tfdt.extend_from_slice(&base_decode_time.to_be_bytes());
    let tfdt_box = wrap_box(b"tfdt", &tfdt);

    // flags = duration (0x100) | size (0x200) | sample_flags (0x400)
    let mut trun = Vec::with_capacity(8 + samples.len() * 12);
    trun.extend_from_slice(&[0x00, 0x00, 0x07, 0x00]);
    trun.extend_from_slice(&(samples.len() as u32).to_be_bytes());
    let mut mdat_body = Vec::new();
    for &(dur, payload, keyframe) in samples {
        trun.extend_from_slice(&dur.to_be_bytes());
        trun.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        let sample_flag: u32 = if keyframe { 0x0200_0000 } else { 0x0001_0000 };
        trun.extend_from_slice(&sample_flag.to_be_bytes());
        mdat_body.extend_from_slice(payload);
    }
    let trun_box = wrap_box(b"trun", &trun);
    let mut traf_body = tfhd_box;
    traf_body.extend_from_slice(&tfdt_box);
    traf_body.extend_from_slice(&trun_box);
    let moof = wrap_box(b"moof", &wrap_box(b"traf", &traf_body));
    let mdat = wrap_box(b"mdat", &mdat_body);

    let mut out = moof;
    out.extend_from_slice(&mdat);
    out
}
