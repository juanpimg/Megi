//! Animated GIF decoding: every frame composited onto the logical screen.
//!
//! [`crate::gif`] decodes the first frame for static rendering; this module
//! walks the whole stream and returns an [`AnimatedImage`] with one full-canvas
//! RGBA frame per image block, honouring the Graphic Control Extension's
//! disposal method, transparency and delay, and the `NETSCAPE2.0` loop count.
//!
//! ## Compositing (GIF89a §23-26)
//!
//! Each image is drawn over the canvas that the previous frames left. Before
//! drawing frame *N* the disposal method of frame *N-1* is applied:
//!
//! | disposal | meaning |
//! |---|---|
//! | 0 / 1 | leave the canvas as it is |
//! | 2 | restore the frame's rectangle to the background (transparent here) |
//! | 3 | restore the canvas to how it was before the frame |
//!
//! A transparent index in the Graphic Control Extension leaves the canvas
//! untouched under those pixels instead of painting them.
//!
//! ## Defensive limits
//!
//! The logical screen obeys [`PngLimits`] like the static decoder. Frames are
//! bounded twice: [`MAX_GIF_FRAMES`] caps the count and
//! [`MAX_ANIMATION_BYTES`] caps the RGBA memory the full-canvas frames need, so
//! a tiny file cannot expand into gigabytes. Past either cap decoding stops
//! with the frames decoded so far (documented, like browsers that clamp
//! animation).

use crate::error::ImageError;
use crate::gif::{interlaced_rows, lzw_decode, read_palette, read_sub_blocks, skip_sub_blocks};
use crate::png::PngLimits;
use crate::{AnimatedFrame, AnimatedImage};

/// Most frames one animation may carry.
const MAX_GIF_FRAMES: usize = 1024;
/// Most RGBA bytes all frames together may hold.
const MAX_ANIMATION_BYTES: usize = 256 * 1024 * 1024;
/// Most metadata bytes (extensions) accepted, as in the static decoder.
const MAX_GIF_METADATA_BYTES: usize = 16 * 1024 * 1024;

/// The Graphic Control Extension that applies to the next image.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Control {
    /// Delay before showing the next frame, in centiseconds.
    delay_cs: u16,
    /// 0/1 leave, 2 restore background, 3 restore previous.
    disposal: u8,
    /// Palette index left transparent, if the frame declares one.
    transparent: Option<u8>,
}

/// Decodes every frame of a GIF stream.
pub(crate) fn decode_gif_animated(
    bytes: &[u8],
    limits: &PngLimits,
) -> Result<AnimatedImage, ImageError> {
    if bytes.len() < 13 {
        return Err(ImageError::Truncated {
            context: "GIF header",
        });
    }
    if !(bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        return Err(ImageError::InvalidSignature);
    }
    let screen_width = u32::from(u16::from_le_bytes([bytes[6], bytes[7]]));
    let screen_height = u32::from(u16::from_le_bytes([bytes[8], bytes[9]]));
    let packed = bytes[10];
    if screen_width == 0 || screen_height == 0 {
        return Err(ImageError::InvalidDimensions {
            width: screen_width,
            height: screen_height,
        });
    }
    if screen_width > limits.max_dimension || screen_height > limits.max_dimension {
        return Err(ImageError::LimitExceeded {
            what: "GIF dimension",
            limit: u64::from(limits.max_dimension),
            actual: u64::from(screen_width.max(screen_height)),
        });
    }
    let canvas_pixels = u64::from(screen_width) * u64::from(screen_height);
    if canvas_pixels > limits.max_pixels {
        return Err(ImageError::LimitExceeded {
            what: "GIF pixel count",
            limit: limits.max_pixels,
            actual: canvas_pixels,
        });
    }
    let canvas_len =
        (canvas_pixels as usize)
            .checked_mul(4)
            .ok_or(ImageError::InvalidDimensions {
                width: screen_width,
                height: screen_height,
            })?;
    let max_frames = MAX_GIF_FRAMES.min((MAX_ANIMATION_BYTES / canvas_len.max(1)).max(1));

    let mut index = 13usize;
    let global_table = if packed & 0x80 != 0 {
        let entries = 1usize << ((packed & 0x07) + 1);
        Some(read_palette(bytes, &mut index, entries)?)
    } else {
        None
    };

    let mut canvas = vec![0u8; canvas_len];
    let mut frames: Vec<AnimatedFrame> = Vec::new();
    let mut control = Control::default();
    let mut pending: Option<(Control, [usize; 4])> = None; // control and rect of the last frame
    let mut saved: Option<Vec<u8>> = None;
    let mut loop_count = 1u16;
    let mut metadata_bytes = 0usize;

    loop {
        let block = *bytes.get(index).ok_or(ImageError::Truncated {
            context: "GIF block",
        })?;
        index += 1;
        match block {
            0x21 => {
                if metadata_bytes > MAX_GIF_METADATA_BYTES {
                    return Err(ImageError::LimitExceeded {
                        what: "GIF metadata",
                        limit: MAX_GIF_METADATA_BYTES as u64,
                        actual: metadata_bytes as u64,
                    });
                }
                let label = *bytes.get(index).ok_or(ImageError::Truncated {
                    context: "GIF extension",
                })?;
                index += 1;
                match label {
                    0xF9 => {
                        let size = *bytes
                            .get(index)
                            .ok_or(ImageError::Truncated { context: "GIF GCE" })?;
                        index += 1;
                        if size != 4 {
                            return Err(ImageError::InvalidData {
                                reason: "invalid GIF graphics control extension size",
                            });
                        }
                        let payload = bytes.get(index..index + 4).ok_or(ImageError::Truncated {
                            context: "GIF GCE payload",
                        })?;
                        index += 4;
                        control = Control {
                            delay_cs: u16::from_le_bytes([payload[1], payload[2]]),
                            disposal: (payload[0] >> 2) & 0x07,
                            transparent: (payload[0] & 0x01 != 0).then_some(payload[3]),
                        };
                        metadata_bytes =
                            metadata_bytes.saturating_add(skip_sub_blocks(bytes, &mut index)?);
                    }
                    0xFF => {
                        // Application extension: NETSCAPE2.0 carries the loop count.
                        let size = *bytes.get(index).ok_or(ImageError::Truncated {
                            context: "GIF app ext",
                        })?;
                        index += 1;
                        let identifier = bytes.get(index..index + size as usize).ok_or(
                            ImageError::Truncated {
                                context: "GIF app ext",
                            },
                        )?;
                        index += size as usize;
                        let is_netscape =
                            identifier == b"NETSCAPE2.0" || identifier == b"ANIMEXTS1.0";
                        loop {
                            let Some(&sub) = bytes.get(index) else {
                                return Err(ImageError::Truncated {
                                    context: "GIF app ext data",
                                });
                            };
                            index += 1;
                            if sub == 0 {
                                break;
                            }
                            let data = bytes.get(index..index + sub as usize).ok_or(
                                ImageError::Truncated {
                                    context: "GIF app ext data",
                                },
                            )?;
                            index += sub as usize;
                            if is_netscape && sub >= 3 && data[0] == 1 {
                                loop_count = u16::from_le_bytes([data[1], data[2]]);
                            }
                            metadata_bytes = metadata_bytes.saturating_add(sub as usize);
                        }
                    }
                    _ => {
                        metadata_bytes =
                            metadata_bytes.saturating_add(skip_sub_blocks(bytes, &mut index)?);
                    }
                }
            }
            0x2C => {
                if frames.len() >= max_frames {
                    // Frame budget reached: keep the animation decoded so far.
                    break;
                }
                let Some(descriptor) = bytes.get(index..index + 9) else {
                    return Err(ImageError::Truncated {
                        context: "GIF image descriptor",
                    });
                };
                index += 9;
                let frame_left = usize::from(u16::from_le_bytes([descriptor[0], descriptor[1]]));
                let frame_top = usize::from(u16::from_le_bytes([descriptor[2], descriptor[3]]));
                let frame_width = usize::from(u16::from_le_bytes([descriptor[4], descriptor[5]]));
                let frame_height = usize::from(u16::from_le_bytes([descriptor[6], descriptor[7]]));
                let frame_packed = descriptor[8];
                if frame_width == 0 || frame_height == 0 {
                    return Err(ImageError::InvalidDimensions {
                        width: frame_width as u32,
                        height: frame_height as u32,
                    });
                }
                if frame_width as u32 > limits.max_dimension
                    || frame_height as u32 > limits.max_dimension
                {
                    return Err(ImageError::LimitExceeded {
                        what: "GIF frame dimension",
                        limit: u64::from(limits.max_dimension),
                        actual: (frame_width.max(frame_height)) as u64,
                    });
                }
                let frame_pixels = frame_width * frame_height;
                if frame_pixels as u64 > limits.max_pixels {
                    return Err(ImageError::LimitExceeded {
                        what: "GIF frame pixel count",
                        limit: limits.max_pixels,
                        actual: frame_pixels as u64,
                    });
                }
                let local_table = if frame_packed & 0x80 != 0 {
                    let entries = 1usize << ((frame_packed & 0x07) + 1);
                    Some(read_palette(bytes, &mut index, entries)?)
                } else {
                    None
                };
                let Some(palette) = local_table.as_ref().or(global_table.as_ref()) else {
                    return Err(ImageError::InvalidData {
                        reason: "GIF image has no colour table",
                    });
                };
                let interlaced = frame_packed & 0x40 != 0;
                let min_code_size = *bytes.get(index).ok_or(ImageError::Truncated {
                    context: "GIF LZW minimum code size",
                })?;
                index += 1;
                let max_image_data = frame_pixels
                    .saturating_mul(4)
                    .saturating_add(65_536)
                    .min(limits.max_total_idat_bytes);
                let data = read_sub_blocks(bytes, &mut index, max_image_data)?;
                let indices = lzw_decode(min_code_size, &data, frame_pixels)?;

                // Apply the previous frame's disposal before drawing this one.
                if let Some((previous, [top, left, width, height])) = pending.take() {
                    match previous.disposal {
                        2 => clear_rect(&mut canvas, screen_width, top, left, width, height),
                        3 => {
                            if let Some(before) = saved.take() {
                                canvas = before;
                            }
                        }
                        _ => {}
                    }
                }
                if control.disposal == 3 {
                    saved = Some(canvas.clone());
                }

                let row_order: Vec<usize> = if interlaced {
                    interlaced_rows(frame_height)
                } else {
                    (0..frame_height).collect()
                };
                for (source_row, target_row) in row_order.iter().enumerate() {
                    for x in 0..frame_width {
                        let Some(palette_index) = indices.get(source_row * frame_width + x) else {
                            return Err(ImageError::InvalidData {
                                reason: "GIF LZW produced fewer pixels than the frame",
                            });
                        };
                        let canvas_x = frame_left + x;
                        let canvas_y = frame_top + target_row;
                        if canvas_x >= screen_width as usize || canvas_y >= screen_height as usize {
                            continue;
                        }
                        if control.transparent == Some(*palette_index) {
                            continue;
                        }
                        let [r, g, b] = palette.get(usize::from(*palette_index)).copied().ok_or(
                            ImageError::InvalidData {
                                reason: "GIF palette index out of range",
                            },
                        )?;
                        let offset = (canvas_y * screen_width as usize + canvas_x) * 4;
                        canvas[offset] = r;
                        canvas[offset + 1] = g;
                        canvas[offset + 2] = b;
                        canvas[offset + 3] = 255;
                    }
                }
                let delay_ms = delay_ms(control.delay_cs);
                frames.push(AnimatedFrame {
                    image: crate::RgbaImage::new(screen_width, screen_height, canvas.clone())?,
                    delay_ms,
                });
                pending = Some((control, [frame_top, frame_left, frame_width, frame_height]));
                control = Control::default();
            }
            0x3B => break,
            _ => {
                return Err(ImageError::InvalidData {
                    reason: "unknown GIF block introducer",
                });
            }
        }
    }
    if frames.is_empty() {
        return Err(ImageError::InvalidData {
            reason: "GIF ended without an image frame",
        });
    }
    Ok(AnimatedImage {
        width: screen_width,
        height: screen_height,
        loop_count,
        frames,
    })
}

/// Delay in milliseconds for a centisecond delay.
///
/// Browsers treat very short delays as "too fast to see" and slow them to
/// 100 ms, the long-standing de-facto behaviour (many GIFs encode 0 or 1 cs).
fn delay_ms(delay_cs: u16) -> u32 {
    if delay_cs < 2 {
        100
    } else {
        u32::from(delay_cs) * 10
    }
}

/// Clears a rectangle of the canvas to transparent.
fn clear_rect(
    canvas: &mut [u8],
    screen_width: u32,
    top: usize,
    left: usize,
    width: usize,
    height: usize,
) {
    let stride = screen_width as usize;
    for y in top..top.saturating_add(height) {
        if y >= canvas.len() / 4 / stride.max(1) {
            break;
        }
        let start = (y * stride + left) * 4;
        let end = start
            .saturating_add(width.saturating_mul(4))
            .min((y + 1) * stride * 4);
        if start < end {
            canvas[start..end].fill(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 1×1 two-frame animation with a 256-colour global palette.
    ///
    /// Frame pixels use a minimum code size of 8 so the LZW stream is trivial:
    /// clear, one pixel, end-of-information, all 9-bit codes.
    fn two_frame_gif() -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"GIF89a");
        out.extend_from_slice(&1u16.to_le_bytes()); // width
        out.extend_from_slice(&1u16.to_le_bytes()); // height
        out.extend_from_slice(&[0x80 | 0x07, 0, 0]); // global table, 256 entries
        for entry in 0..256u16 {
            out.extend_from_slice(&[(entry & 0xFF) as u8, 0, 0]);
        }
        // NETSCAPE2.0 loop count 3.
        out.extend_from_slice(&[0x21, 0xFF, 0x0B]);
        out.extend_from_slice(b"NETSCAPE2.0");
        out.extend_from_slice(&[0x03, 0x01, 0x03, 0x00, 0x00]);
        for delay_cs in [0u16, 10u16] {
            // Graphic control: disposal 1, delay, no transparency.
            out.extend_from_slice(&[0x21, 0xF9, 0x04, 0x04]);
            out.extend_from_slice(&delay_cs.to_le_bytes());
            out.extend_from_slice(&[0x00, 0x00]);
            // Image descriptor 1×1 at origin, no local table.
            out.extend_from_slice(&[0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0]);
            out.push(8); // LZW minimum code size
            // Codes: clear(256), pixel(1), EOI(257) at 9 bits, LSB first.
            let codes = [256u32, 1u32, 257u32];
            let mut bits = 0u32;
            let mut count = 0u32;
            let mut data = Vec::new();
            for code in codes {
                bits |= code << count;
                count += 9;
                while count >= 8 {
                    data.push((bits & 0xFF) as u8);
                    bits >>= 8;
                    count -= 8;
                }
            }
            if count > 0 {
                data.push((bits & 0xFF) as u8);
            }
            out.push(data.len() as u8);
            out.extend_from_slice(&data);
            out.push(0); // block terminator
        }
        out.push(0x3B); // trailer
        out
    }

    #[test]
    fn every_frame_is_decoded_onto_the_canvas() {
        let gif = two_frame_gif();
        let animated = decode_gif_animated(&gif, &PngLimits::default()).expect("decodes");
        assert_eq!((animated.width, animated.height), (1, 1));
        assert_eq!(animated.frames.len(), 2);
        assert_eq!(animated.loop_count, 3);
        // Both frames painted palette entry 1 (red channel 1).
        for frame in &animated.frames {
            assert_eq!(&frame.image.data[0..4], &[1, 0, 0, 255]);
        }
    }

    #[test]
    fn short_delays_are_slowed_to_one_hundred_ms() {
        let gif = two_frame_gif();
        let animated = decode_gif_animated(&gif, &PngLimits::default()).expect("decodes");
        assert_eq!(
            animated.frames[0].delay_ms, 100,
            "a zero delay is unreadable"
        );
        assert_eq!(animated.frames[1].delay_ms, 100);
    }

    #[test]
    fn a_gif_without_frames_is_rejected() {
        let mut gif = two_frame_gif();
        // Truncate before the first image descriptor but keep header and palette.
        gif.truncate(13 + 768 + 19);
        assert!(matches!(
            decode_gif_animated(&gif, &PngLimits::default()),
            Err(ImageError::Truncated { .. }) | Err(ImageError::InvalidData { .. })
        ));
    }
}
