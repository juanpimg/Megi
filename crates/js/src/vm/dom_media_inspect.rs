//! Fast container span inspection for ISO BMFF (fMP4) segments (MSE append).

/// Result of inspecting an appended MSE segment's container spans.
#[derive(Clone, Debug, Default)]
pub(super) struct SegmentInfo {
    pub init_duration: Option<f64>,
    pub timescale: Option<u32>,
    pub seg_start: Option<f64>,
    pub seg_end: Option<f64>,
    pub has_boxes: bool,
    pub has_init: bool,
    pub has_media: bool,
    pub encrypted: bool,
}

fn read_be_u32(data: &[u8], off: usize) -> Option<u32> {
    data.get(off..off + 4)
        .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

fn read_be_u64(data: &[u8], off: usize) -> Option<u64> {
    data.get(off..off + 8)
        .map(|b| u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
}

/// Fast container span inspection for ISO BMFF (fMP4) and WebM segments.
pub(super) fn inspect_segment(bytes: &[u8], fallback_timescale: u32) -> SegmentInfo {
    let mut info = SegmentInfo::default();
    walk_isobmff(bytes, fallback_timescale, &mut info);
    info
}

fn walk_isobmff(mut data: &[u8], fallback_timescale: u32, info: &mut SegmentInfo) {
    while data.len() >= 8 {
        let raw_size = u32::from_be_bytes([data[0], data[1], data[2], data[3]]) as usize;
        let tag = [data[4], data[5], data[6], data[7]];
        let (hdr, total) = match raw_size {
            0 => (8, data.len()),
            1 => {
                if data.len() < 16 {
                    return;
                }
                let ext = u64::from_be_bytes([
                    data[8], data[9], data[10], data[11], data[12], data[13], data[14], data[15],
                ]) as usize;
                (16, ext)
            }
            n if n >= 8 => (8, n),
            _ => return,
        };
        if total > data.len() || total < hdr {
            return;
        }
        info.has_boxes = true;
        let payload = &data[hdr..total];
        match &tag {
            b"ftyp" => info.has_init = true,
            b"moov" => {
                info.has_init = true;
                walk_isobmff(payload, info.timescale.unwrap_or(fallback_timescale), info);
            }
            b"moof" => {
                info.has_media = true;
                walk_isobmff(payload, info.timescale.unwrap_or(fallback_timescale), info);
            }
            b"mdat" => info.has_media = true,
            b"trak" | b"mdia" | b"minf" | b"stbl" | b"traf" => {
                walk_isobmff(payload, info.timescale.unwrap_or(fallback_timescale), info);
            }
            b"pssh" | b"encv" | b"enca" | b"sinf" => info.encrypted = true,
            b"mvhd" | b"mdhd" => {
                if payload.len() >= 4 {
                    let version = payload[0];
                    let (ts, dur) = if version == 1 && payload.len() >= 28 {
                        (read_be_u32(payload, 16), read_be_u64(payload, 20))
                    } else if version == 0 && payload.len() >= 20 {
                        (
                            read_be_u32(payload, 12),
                            read_be_u32(payload, 16).map(u64::from),
                        )
                    } else {
                        (None, None)
                    };
                    if let Some(scale) = ts.filter(|&s| s > 0) {
                        if &tag == b"mdhd" || info.timescale.is_none() {
                            info.timescale = Some(scale);
                        }
                        if let Some(d) = dur.filter(|&d| d > 0)
                            && (&tag == b"mdhd" || info.init_duration.is_none())
                        {
                            info.init_duration = Some(d as f64 / scale as f64);
                        }
                    }
                }
            }
            b"tfdt" => {
                if payload.len() >= 4 {
                    let version = payload[0];
                    let decode_time = if version == 1 && payload.len() >= 12 {
                        read_be_u64(payload, 4)
                    } else if version == 0 && payload.len() >= 8 {
                        read_be_u32(payload, 4).map(u64::from)
                    } else {
                        None
                    };
                    if let Some(dt) = decode_time {
                        let scale = info.timescale.unwrap_or(fallback_timescale).max(1) as f64;
                        info.seg_start = Some(dt as f64 / scale);
                    }
                }
            }
            b"trun" if payload.len() >= 8 => {
                let flags = u32::from_be_bytes([0, payload[1], payload[2], payload[3]]);
                let mut cur = 8;
                if flags & 0x0001 != 0 {
                    cur += 4;
                }
                if flags & 0x0004 != 0 {
                    cur += 4;
                }
                let has_dur = flags & 0x0100 != 0;
                let has_size = flags & 0x0200 != 0;
                let has_flags = flags & 0x0400 != 0;
                let has_cto = flags & 0x0800 != 0;
                let mut total_ticks = 0u64;
                for _ in 0..read_be_u32(payload, 4).unwrap_or(0).min(4096) {
                    let need = (has_dur as usize
                        + has_size as usize
                        + has_flags as usize
                        + has_cto as usize)
                        * 4;
                    if cur + need > payload.len() {
                        break;
                    }
                    if has_dur {
                        total_ticks += u64::from(read_be_u32(payload, cur).unwrap_or(0));
                        cur += 4;
                    }
                    if has_size {
                        cur += 4;
                    }
                    if has_flags {
                        cur += 4;
                    }
                    if has_cto {
                        cur += 4;
                    }
                }
                let scale = info.timescale.unwrap_or(fallback_timescale).max(1) as f64;
                let start = info.seg_start.unwrap_or(0.0);
                info.seg_start = Some(start);
                info.seg_end = Some(start + total_ticks as f64 / scale);
            }
            _ => {}
        }
        data = &data[total..];
    }
}
