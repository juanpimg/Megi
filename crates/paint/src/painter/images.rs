use super::*;

/// Computes the drawn rect of a replaced element image for `object-fit` /
/// `object-position` against its content box (CSS Images 3 §5.5).
///
/// `fill` returns the content box unchanged, which keeps the historical
/// stretched-image output byte-identical (goldens).
fn object_fit_rect(
    content: Rect,
    image_width: f32,
    image_height: f32,
    fit: megi_css::ObjectFit,
    position: megi_css::BackgroundPosition,
) -> Rect {
    if image_width <= 0.0 || image_height <= 0.0 {
        return content;
    }
    let scale = match fit {
        megi_css::ObjectFit::Fill => {
            return content;
        }
        megi_css::ObjectFit::None => 1.0,
        megi_css::ObjectFit::Contain => {
            (content.width / image_width).min(content.height / image_height)
        }
        megi_css::ObjectFit::Cover => {
            (content.width / image_width).max(content.height / image_height)
        }
        megi_css::ObjectFit::ScaleDown => {
            let contain = (content.width / image_width).min(content.height / image_height);
            contain.min(1.0)
        }
    };
    let drawn_width = image_width * scale;
    let drawn_height = image_height * scale;
    let resolve = |value: megi_css::Length, area: f32, drawn: f32| -> f32 {
        match value {
            megi_css::Length::Px(px) => px,
            megi_css::Length::Percent(pct) => (area - drawn) * (pct / 100.0),
            megi_css::Length::Auto => 0.0,
        }
    };
    Rect::new(
        content.x + resolve(position.x, content.width, drawn_width),
        content.y + resolve(position.y, content.height, drawn_height),
        drawn_width,
        drawn_height,
    )
}

/// Rotates an image by a multiple of 90 degrees for CSS `transform: rotate(...)`.
/// Returns `None` when the transform is not a pure 90/180/270 rotation.
fn rotated_image(
    image: &megi_image::RgbaImage,
    transform: &megi_css::transform::Transform,
) -> Option<megi_image::RgbaImage> {
    // Resolve percentages against the image dimensions (treated as the reference box).
    let t = transform.resolve(image.width as f32, image.height as f32);
    let (a, b, c, d) = (t.a, t.b, t.c, t.d);
    // Check for pure rotation: a≈cos, b≈sin, c≈-sin, d≈cos, e≈0, f≈0.
    let eps = 1e-3;
    if t.e.abs() > eps || t.f.abs() > eps {
        return None; // translation present — layout already handled it
    }
    // 0 degrees
    if (a - 1.0).abs() < eps && b.abs() < eps && c.abs() < eps && (d - 1.0).abs() < eps {
        return None; // identity, no rotation needed
    }
    // 180 degrees
    if (a + 1.0).abs() < eps && b.abs() < eps && c.abs() < eps && (d + 1.0).abs() < eps {
        let mut out = vec![0u8; image.data.len()];
        let w = image.width as usize;
        let h = image.height as usize;
        for y in 0..h {
            for x in 0..w {
                let src = (y * w + x) * 4;
                let dst = ((h - 1 - y) * w + (w - 1 - x)) * 4;
                out[dst..dst + 4].copy_from_slice(&image.data[src..src + 4]);
            }
        }
        return megi_image::RgbaImage::new(image.width, image.height, out).ok();
    }
    // 90 degrees clockwise: (x,y) -> (h-1-y, x) => new dimensions (h, w)
    if a.abs() < eps && (b - 1.0).abs() < eps && (c + 1.0).abs() < eps && d.abs() < eps {
        let (w, h) = (image.width as usize, image.height as usize);
        let (nw, nh) = (h as u32, w as u32);
        let mut out = vec![0u8; nw as usize * nh as usize * 4];
        for y in 0..h {
            for x in 0..w {
                let src = (y * w + x) * 4;
                let dst = (x * h + (h - 1 - y)) * 4;
                out[dst..dst + 4].copy_from_slice(&image.data[src..src + 4]);
            }
        }
        return megi_image::RgbaImage::new(nw, nh, out).ok();
    }
    // 270 degrees clockwise: (x,y) -> (y, w-1-x) => new dimensions (h, w)
    if a.abs() < eps && (b + 1.0).abs() < eps && (c - 1.0).abs() < eps && d.abs() < eps {
        let (w, h) = (image.width as usize, image.height as usize);
        let (nw, nh) = (h as u32, w as u32);
        let mut out = vec![0u8; nw as usize * nh as usize * 4];
        for y in 0..h {
            for x in 0..w {
                let src = (y * w + x) * 4;
                let dst = ((w - 1 - x) * h + y) * 4;
                out[dst..dst + 4].copy_from_slice(&image.data[src..src + 4]);
            }
        }
        return megi_image::RgbaImage::new(nw, nh, out).ok();
    }
    None
}

/// Emits the paint of a replaced element: its decoded image if available,
/// otherwise a documented gray placeholder box (CSS 2.2 §10.6.2 intrinsic size
/// is handled by layout; paint only stretches the bitmap to `content`).
pub(super) fn paint_replaced_element(
    layout_box: &LayoutBox,
    node_id: megi_core::NodeId,
    list: &mut DisplayList,
    resources: &PaintResources<'_>,
    alpha_scale: f32,
) {
    let rect = layout_box.dimensions.content;
    if rect.width <= 0.0 || rect.height <= 0.0 {
        return;
    }
    resources.record(rect, Some(node_id), HitKind::Image);
    let fit = layout_box
        .style
        .as_ref()
        .map_or(megi_css::ObjectFit::Fill, |style| style.object_fit);
    let position = layout_box.style.as_ref().map_or(
        megi_css::BackgroundPosition {
            x: megi_css::Length::Percent(50.0),
            y: megi_css::Length::Percent(50.0),
        },
        |style| style.object_position,
    );
    let image_opt = if layout_box.is_pseudo {
        layout_box
            .style
            .as_ref()
            .and_then(|s| s.content.image_url())
            .and_then(|url| resources.backgrounds.get(url))
    } else {
        resources.images.get(&node_id)
    };
    match image_opt {
        Some(image) if !image.is_empty() => {
            // Apply CSS transform rotation to the image bitmap (#audit: icons using
            // rotate(180deg) etc. were painted unrotated). Only pure rotations
            // are handled here; translate/scale are already in the layout AABB.
            let transform = layout_box.style.as_ref().and_then(|s| s.transform);
            let image = if let Some(t) = transform {
                rotated_image(image, &t).unwrap_or_else(|| (**image).clone())
            } else {
                (**image).clone()
            };
            let image = std::sync::Arc::new(image);
            let start = list.len();
            let drawn =
                object_fit_rect(rect, image.width as f32, image.height as f32, fit, position);
            // `object-fit: fill` is the historical stretched image: its drawn
            // rect is the content box, so emit it without a clip and keep the
            // existing goldens byte-identical. Every other fit can exceed the
            // content box: intrinsic size (`none`), scaled size (`cover`,
            // `contain`, `scale-down`) or an out-of-range `object-position`.
            // CSS Images 3 §4.2 requires clipping to the content box (R166,
            // #2296).
            if fit == megi_css::ObjectFit::Fill {
                list.push(DisplayItem::Image {
                    rect,
                    image: std::sync::Arc::clone(&image),
                });
            } else {
                push_clip_item(list, resources, rect);
                list.push(DisplayItem::Image {
                    rect: drawn,
                    image: std::sync::Arc::clone(&image),
                });
                pop_clip_item(list, resources);
            }
            if alpha_scale < 1.0 && list.len() > start {
                let items: Vec<DisplayItem> = list.items.drain(start..).collect();
                let group_rect = items_bounds(&items).unwrap_or(rect);
                list.push(DisplayItem::OpacityGroup {
                    rect: group_rect,
                    opacity: alpha_scale,
                    items,
                });
            }
        }
        _ => {
            // CSS 2.2 §10.6.2 gives the gray box; Chrome additionally paints a
            // broken-image frame around it, so keep the historical fill and add a
            // darker frame that stays clear of the centre (the existing golden and
            // placeholder-colour assertions keep their meaning).
            list.push(DisplayItem::SolidColor {
                rect,
                color: scaled(IMAGE_PLACEHOLDER, alpha_scale),
            });
            let frame = scaled(Color::new(0x99, 0x99, 0x99, 255), alpha_scale);
            let thickness = 2.0_f32
                .min(rect.width * 0.1)
                .min(rect.height * 0.1)
                .max(1.0);
            for (x, y, width, height) in [
                (rect.x, rect.y, rect.width, thickness),
                (
                    rect.x,
                    rect.y + rect.height - thickness,
                    rect.width,
                    thickness,
                ),
                (rect.x, rect.y, thickness, rect.height),
                (
                    rect.x + rect.width - thickness,
                    rect.y,
                    thickness,
                    rect.height,
                ),
            ] {
                if width > 0.0 && height > 0.0 {
                    list.push(DisplayItem::SolidColor {
                        rect: Rect::new(x, y, width, height),
                        color: frame,
                    });
                }
            }
            // A small picture-frame icon makes a broken image distinguishable from an
            // ordinary grey box, matching the shape Chrome paints for a failed load.
            // It stays inside the placeholder and keeps the documented grey fill in
            // the centre, so the existing placeholder-colour assertions remain valid.
            let icon_width = (rect.width * 0.35).floor().max(6.0);
            let icon_height = (rect.height * 0.35).floor().max(4.0);
            if icon_width >= 6.0
                && icon_height >= 4.0
                && rect.width >= icon_width + 4.0
                && rect.height >= icon_height + 4.0
            {
                let icon_x = rect.x + (rect.width - icon_width) * 0.5;
                let icon_y = rect.y + (rect.height - icon_height) * 0.5;
                let icon_color = scaled(Color::new(0x77, 0x77, 0x77, 255), alpha_scale);
                for (x, y, width, height) in [
                    (icon_x, icon_y, icon_width, 1.0),
                    (icon_x, icon_y + icon_height - 1.0, icon_width, 1.0),
                    (icon_x, icon_y, 1.0, icon_height),
                    (icon_x + icon_width - 1.0, icon_y, 1.0, icon_height),
                ] {
                    list.push(DisplayItem::SolidColor {
                        rect: Rect::new(x, y, width, height),
                        color: icon_color,
                    });
                }
            }
            if let Some(alt_texts) = resources.alt_texts {
                if let Some(alt) = alt_texts.get(&node_id) {
                    let alt = alt.trim();
                    if !alt.is_empty() {
                        let font_size = layout_box
                            .style
                            .as_ref()
                            .map_or(12.0, |style| style.font_size)
                            .clamp(8.0, 16.0);
                        let text: String = alt.chars().take(24).collect();
                        list.push(DisplayItem::Text {
                            text,
                            rect: Rect::new(
                                rect.x + 4.0,
                                rect.y + 4.0,
                                (rect.width - 8.0).max(0.0),
                                font_size,
                            ),
                            color: scaled(Color::new(0x40, 0x40, 0x40, 255), alpha_scale),
                            font_size,
                            font_family: "sans-serif".to_owned(),
                            font_weight: 400,
                            font_italic: false,
                            advance: font_size * 0.5,
                            baseline: font_size,
                            letter_spacing: 0.0,
                            word_spacing: 0.0,
                        });
                    }
                }
            }
        }
    }
}
