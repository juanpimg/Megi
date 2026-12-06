//! YouTube-style on-canvas video control overlay and pointer hit-testing.

use megi_display::Color;
use megi_raster::Pixmap;

use crate::video_layer::VideoLayerRect;

/// User action mapped from a pointer click inside an active video player rect.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum VideoControlAction {
    TogglePlayPause,
    SeekFraction(f64),
    ToggleMute,
    SetVolume(f32),
    CycleQuality,
    ToggleFullscreen,
}

/// Snapshot of player state rendered onto the bottom overlay bar.
#[derive(Clone, Copy, Debug)]
pub(crate) struct VideoHudState<'a> {
    pub playing: bool,
    pub muted: bool,
    pub volume: f32,
    pub current_secs: f64,
    pub duration_secs: f64,
    pub quality_label: &'a str,
    pub fullscreen: bool,
}

/// Computes the hit-tested [`VideoControlAction`] if `(x, y)` lies inside `rect`.
#[must_use]
pub(crate) fn hit_test_video_controls(
    rect: VideoLayerRect,
    x: f32,
    y: f32,
    has_qualities: bool,
) -> Option<VideoControlAction> {
    let x0 = rect.x() as f32;
    let y0 = rect.y() as f32;
    let w = rect.width() as f32;
    let h = rect.height() as f32;
    if w < 24.0 || h < 24.0 || x < x0 || y < y0 || x >= x0 + w || y >= y0 + h {
        return None;
    }

    let bar_h = control_bar_height(rect.height());
    let bar_y = y0 + h - bar_h as f32;
    if y < bar_y {
        return Some(VideoControlAction::TogglePlayPause);
    }

    let lx = x - x0;
    let ly = y - bar_y;
    let seek_zone_h = 11.0_f32.min(bar_h as f32 * 0.4);
    if ly <= seek_zone_h {
        let track_x = 12.0_f32;
        let track_w = (w - 24.0).max(1.0);
        let frac = f64::from(((lx - track_x) / track_w).clamp(0.0, 1.0));
        return Some(VideoControlAction::SeekFraction(frac));
    }

    if lx <= 38.0 {
        return Some(VideoControlAction::TogglePlayPause);
    }
    if lx <= 66.0 {
        return Some(VideoControlAction::ToggleMute);
    }
    if lx <= 116.0 && w >= 220.0 {
        let vol = ((lx - 66.0) / 46.0).clamp(0.0, 1.0);
        return Some(VideoControlAction::SetVolume(vol));
    }
    if lx >= w - 38.0 {
        return Some(VideoControlAction::ToggleFullscreen);
    }
    if has_qualities && lx >= w - 98.0 && w >= 260.0 {
        return Some(VideoControlAction::CycleQuality);
    }
    Some(VideoControlAction::TogglePlayPause)
}

/// Draws the bottom transport bar (seek bar, play/pause, mute/volume, timecode,
/// quality badge, fullscreen icon) and centered play indicator when paused.
pub(crate) fn draw_video_controls(
    pixmap: &mut Pixmap,
    rect: VideoLayerRect,
    hud: VideoHudState<'_>,
) {
    let x0 = rect.x();
    let y0 = rect.y();
    let w = rect.width();
    let h = rect.height();
    if w < 48 || h < 36 {
        return;
    }

    if !hud.playing && w >= 120 && h >= 90 {
        draw_center_play_badge(pixmap, x0 + w / 2, y0 + h / 2);
    }

    let bar_h = control_bar_height(h);
    let bar_y = y0 + h - bar_h;
    blend_rect(pixmap, x0, bar_y, w, bar_h, Color::new(12, 14, 18, 205));

    // Red scrub bar near the top of the bottom control strip.
    let track_x = x0 + 12;
    let track_w = w.saturating_sub(24);
    if track_w >= 12 {
        let track_y = bar_y + 4;
        fill_rect(
            pixmap,
            track_x,
            track_y,
            track_w,
            4,
            Color::new(82, 88, 98, 255),
        );
        let frac = if hud.duration_secs > 0.0 && hud.current_secs.is_finite() {
            (hud.current_secs / hud.duration_secs).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let fill_w = ((f64::from(track_w) * frac).round() as u32).min(track_w);
        if fill_w > 0 {
            fill_rect(
                pixmap,
                track_x,
                track_y,
                fill_w,
                4,
                Color::new(255, 0, 51, 255),
            );
        }
        let knob_x = track_x + fill_w.saturating_sub(3);
        fill_rect(
            pixmap,
            knob_x.min(track_x + track_w.saturating_sub(6)),
            track_y.saturating_sub(2),
            7,
            8,
            Color::WHITE,
        );
    }

    let icon_y = bar_y + 13 + (bar_h.saturating_sub(15)) / 2;
    // Play / pause glyph on left.
    if hud.playing {
        let py = icon_y.saturating_sub(6);
        fill_rect(pixmap, x0 + 16, py, 3, 12, Color::WHITE);
        fill_rect(pixmap, x0 + 22, py, 3, 12, Color::WHITE);
    } else {
        draw_triangle(pixmap, x0 + 17, icon_y.saturating_sub(6), 11, Color::WHITE);
    }

    // Speaker mute indicator + volume bar.
    let sp_x = x0 + 42;
    let sp_y = icon_y.saturating_sub(4);
    fill_rect(pixmap, sp_x, sp_y + 2, 4, 5, Color::WHITE);
    fill_rect(pixmap, sp_x + 4, sp_y, 3, 9, Color::WHITE);
    if hud.muted || hud.volume <= 0.01 {
        fill_rect(
            pixmap,
            sp_x + 9,
            sp_y + 1,
            2,
            7,
            Color::new(255, 80, 80, 255),
        );
        fill_rect(
            pixmap,
            sp_x + 11,
            sp_y + 3,
            2,
            3,
            Color::new(255, 80, 80, 255),
        );
    } else {
        fill_rect(
            pixmap,
            sp_x + 9,
            sp_y + 2,
            2,
            5,
            Color::new(210, 220, 230, 255),
        );
    }

    if w >= 220 {
        let vx = x0 + 66;
        let vy = icon_y.saturating_sub(2);
        fill_rect(pixmap, vx, vy, 44, 4, Color::new(80, 84, 92, 255));
        let level = if hud.muted {
            0.0
        } else {
            hud.volume.clamp(0.0, 1.0)
        };
        let vw = (44.0 * level).round() as u32;
        if vw > 0 {
            fill_rect(pixmap, vx, vy, vw, 4, Color::WHITE);
        }
    }

    // Timecode readout (`01:23 / 03:33`).
    if w >= 300 {
        let time_text = if hud.duration_secs > 0.0 {
            format!(
                "{} / {}",
                fmt_time(hud.current_secs),
                fmt_time(hud.duration_secs)
            )
        } else {
            fmt_time(hud.current_secs)
        };
        let tx = if w >= 220 { x0 + 122 } else { x0 + 68 };
        draw_text_5x7(
            pixmap,
            tx,
            icon_y.saturating_sub(4),
            &time_text,
            Color::new(235, 238, 242, 255),
        );
    }

    // Quality badge next to fullscreen.
    if w >= 260 && !hud.quality_label.is_empty() {
        let qx = x0 + w - 88;
        let qy = icon_y.saturating_sub(7);
        fill_rect(pixmap, qx, qy, 42, 14, Color::new(42, 46, 54, 235));
        draw_text_5x7(pixmap, qx + 4, qy + 3, hud.quality_label, Color::WHITE);
    }

    // Fullscreen brackets icon on far right.
    let fx = x0 + w - 28;
    let fy = icon_y.saturating_sub(6);
    let corner = if hud.fullscreen {
        Color::new(255, 80, 96, 255)
    } else {
        Color::WHITE
    };
    fill_rect(pixmap, fx, fy, 5, 2, corner);
    fill_rect(pixmap, fx, fy, 2, 5, corner);
    fill_rect(pixmap, fx + 9, fy, 5, 2, corner);
    fill_rect(pixmap, fx + 12, fy, 2, 5, corner);
    fill_rect(pixmap, fx, fy + 10, 5, 2, corner);
    fill_rect(pixmap, fx, fy + 7, 2, 5, corner);
    fill_rect(pixmap, fx + 9, fy + 10, 5, 2, corner);
    fill_rect(pixmap, fx + 12, fy + 7, 2, 5, corner);
}

fn control_bar_height(video_h: u32) -> u32 {
    (video_h / 6).clamp(32, 42).min(video_h)
}

fn draw_center_play_badge(pixmap: &mut Pixmap, cx: u32, cy: u32) {
    let bx = cx.saturating_sub(24);
    let by = cy.saturating_sub(18);
    blend_rect(pixmap, bx, by, 48, 36, Color::new(15, 15, 18, 200));
    draw_triangle(
        pixmap,
        cx.saturating_sub(6),
        cy.saturating_sub(9),
        18,
        Color::WHITE,
    );
}

fn draw_triangle(pixmap: &mut Pixmap, x: u32, y: u32, size: u32, color: Color) {
    let half = size / 2;
    for row in 0..size {
        let span = if row <= half {
            row.saturating_mul(2) + 2
        } else {
            size.saturating_sub(row).saturating_mul(2)
        };
        if span > 0 {
            fill_rect(pixmap, x, y + row, span.min(size), 1, color);
        }
    }
}

fn fill_rect(pixmap: &mut Pixmap, x0: u32, y0: u32, w: u32, h: u32, color: Color) {
    let x1 = x0.saturating_add(w).min(pixmap.width);
    let y1 = y0.saturating_add(h).min(pixmap.height);
    let stride = pixmap.width as usize;
    for y in y0.min(pixmap.height)..y1 {
        let base = y as usize * stride;
        for x in x0.min(pixmap.width)..x1 {
            if let Some(px) = pixmap.pixels.get_mut(base + x as usize) {
                *px = color;
            }
        }
    }
}

fn blend_rect(pixmap: &mut Pixmap, x0: u32, y0: u32, w: u32, h: u32, color: Color) {
    let x1 = x0.saturating_add(w).min(pixmap.width);
    let y1 = y0.saturating_add(h).min(pixmap.height);
    let stride = pixmap.width as usize;
    let a = u16::from(color.a);
    let inv = 255 - a;
    for y in y0.min(pixmap.height)..y1 {
        let base = y as usize * stride;
        for x in x0.min(pixmap.width)..x1 {
            if let Some(dst) = pixmap.pixels.get_mut(base + x as usize) {
                let r = ((u16::from(color.r) * a + u16::from(dst.r) * inv) / 255) as u8;
                let g = ((u16::from(color.g) * a + u16::from(dst.g) * inv) / 255) as u8;
                let b = ((u16::from(color.b) * a + u16::from(dst.b) * inv) / 255) as u8;
                *dst = Color::new(r, g, b, 255);
            }
        }
    }
}

fn fmt_time(secs: f64) -> String {
    let total = if secs.is_finite() && secs >= 0.0 {
        secs.floor() as u64
    } else {
        0
    };
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

fn draw_text_5x7(pixmap: &mut Pixmap, mut x: u32, y: u32, text: &str, color: Color) {
    for ch in text.chars() {
        let glyph = glyph_3x5(ch.to_ascii_uppercase());
        for (row, bits) in glyph.iter().enumerate() {
            for col in 0..3u32 {
                if (bits & (1 << (2 - col))) != 0 {
                    fill_rect(pixmap, x + col, y + row as u32, 1, 1, color);
                }
            }
        }
        x = x.saturating_add(4);
    }
}

const fn glyph_3x5(ch: char) -> [u8; 5] {
    match ch {
        '0' => [0b111, 0b101, 0b101, 0b101, 0b111],
        '1' => [0b010, 0b110, 0b010, 0b010, 0b111],
        '2' => [0b111, 0b001, 0b111, 0b100, 0b111],
        '3' => [0b111, 0b001, 0b111, 0b001, 0b111],
        '4' => [0b101, 0b101, 0b111, 0b001, 0b001],
        '5' => [0b111, 0b100, 0b111, 0b001, 0b111],
        '6' => [0b111, 0b100, 0b111, 0b101, 0b111],
        '7' => [0b111, 0b001, 0b010, 0b010, 0b010],
        '8' => [0b111, 0b101, 0b111, 0b101, 0b111],
        '9' => [0b111, 0b101, 0b111, 0b001, 0b111],
        ':' => [0b000, 0b010, 0b000, 0b010, 0b000],
        '/' => [0b001, 0b001, 0b010, 0b100, 0b100],
        'P' => [0b111, 0b101, 0b111, 0b100, 0b100],
        'H' => [0b101, 0b101, 0b111, 0b101, 0b101],
        'D' => [0b110, 0b101, 0b101, 0b101, 0b110],
        'K' => [0b101, 0b101, 0b110, 0b101, 0b101],
        _ => [0; 5],
    }
}
