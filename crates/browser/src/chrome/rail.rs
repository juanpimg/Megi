use megi_webview::layout::Rect;
use megi_webview::paint::{Color, Pixmap};

use super::drawing::{contains, draw_text, fill_round, paint_favicon};
use super::*;

const ROW_MIN_PHYSICAL: f32 = 26.0;
/// Width of the close affordance in an expanded row, in CSS pixels.
const CLOSE_WIDTH: f32 = 18.0;
/// Height of the close affordance, in CSS pixels.
const CLOSE_HEIGHT: f32 = 16.0;
/// Conservative CSS width of one 13 px glyph, used to truncate rail titles.
const GLYPH_WIDTH: f32 = 10.0;

#[derive(Clone, Debug, PartialEq)]
pub struct RailTabRect {
    pub index: usize,
    /// Row rectangle in chrome CSS coordinates.
    pub rect: Rect,

    pub close: Rect,

    pub title: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RailLayout {
    pub rect: Rect,

    pub tabs: Vec<RailTabRect>,

    pub new_tab: Rect,

    pub toggle: Rect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RailHit {
    Activate(usize),

    Close(usize),

    NewTab,

    Toggle,
}

#[derive(Clone, Copy, Debug)]
pub struct RailView<'a> {
    pub labels: &'a [String],

    pub active: usize,

    pub hover: Option<usize>,

    pub expanded: bool,
    /// Rail width in CSS pixels (collapsed, expanded or peek token).
    pub width_css: f32,
    /// Top chrome band height in CSS pixels (78 normally, 38 in compact mode).
    pub top_css: f32,
}

impl<'a> RailView<'a> {
    pub fn new(
        labels: &'a [String],
        active: usize,
        hover: Option<usize>,
        expanded: bool,
        width_css: f32,
    ) -> Self {
        Self {
            labels,
            active,
            hover,
            expanded,
            width_css,
            top_css: CHROME_HEIGHT,
        }
    }
}

#[must_use]
pub fn rail_hover_hit(x: f32, y: f32, band_height: f32, rail_css_width: f32) -> bool {
    let zone = (rail_css_width + 8.0).max(super::MIN_HIT_TARGET_CSS);
    x >= 0.0 && x <= zone && y >= band_height
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellTabA11y {
    pub role: &'static str,

    pub name: String,

    pub selected: bool,
}

#[must_use]
pub fn strip_tab_accessibility(titles: &[String], active: usize) -> Vec<ShellTabA11y> {
    let mut out = Vec::with_capacity(titles.len() + 1);
    out.push(ShellTabA11y {
        role: "tablist",
        name: "Tabs".to_owned(),
        selected: false,
    });
    for (index, title) in titles.iter().enumerate() {
        out.push(ShellTabA11y {
            role: "tab",
            name: title.clone(),
            selected: index == active,
        });
    }
    out
}

#[must_use]
pub fn rail_tab_accessibility(view: &RailView<'_>) -> Vec<ShellTabA11y> {
    strip_tab_accessibility(view.labels, view.active)
}

fn safe_scale(scale: f32) -> f32 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

#[must_use]
pub fn layout_rail(width: f32, height: f32, scale: f32, view: &RailView<'_>) -> RailLayout {
    let scale = safe_scale(scale);
    let row_h = (ROW_MIN_PHYSICAL / scale).max(ROW_MIN_PHYSICAL);
    let rail_width = view
        .width_css
        .max(0.0)
        .min(width.max(0.0))
        .min(RAIL_PEEK_WIDTH);
    let rail_height = (height - view.top_css).max(0.0);
    let rect = Rect::new(0.0, view.top_css, rail_width, rail_height);

    let rows = (rail_height / row_h).floor() as usize;
    let tab_count = rows.saturating_sub(2).min(view.labels.len());
    let row_y = |row: usize| view.top_css + row as f32 * row_h;
    let toggle = if rows > 0 {
        Rect::new(0.0, view.top_css, rail_width, row_h)
    } else {
        Rect::new(0.0, view.top_css, rail_width, 0.0)
    };

    let max_chars = ((rail_width - CLOSE_WIDTH - 26.0) / GLYPH_WIDTH).max(1.0) as usize;
    let mut tabs = Vec::with_capacity(tab_count);
    for index in 0..tab_count {
        let tab_rect = Rect::new(0.0, row_y(index + 1), rail_width, row_h);
        let close = if view.expanded {
            let close_width = CLOSE_WIDTH.min(rail_width);
            Rect::new(
                (rail_width - close_width - 2.0).max(0.0),
                tab_rect.y + (row_h - CLOSE_HEIGHT).max(0.0) / 2.0,
                close_width,
                CLOSE_HEIGHT.min(row_h),
            )
        } else {
            Rect::ZERO
        };
        let label = view.labels.get(index).map_or("", String::as_str);
        let title = if view.expanded {
            truncate_title(label, max_chars)
        } else {
            String::new()
        };
        tabs.push(RailTabRect {
            index,
            rect: tab_rect,
            close,
            title,
        });
    }
    let new_tab = if rows >= 2 {
        Rect::new(0.0, row_y(tab_count + 1), rail_width, row_h)
    } else {
        Rect::ZERO
    };
    RailLayout {
        rect,
        tabs,
        new_tab,
        toggle,
    }
}

#[must_use]
pub fn rail_hit(layout: &RailLayout, x: f32, y: f32) -> Option<RailHit> {
    if y < layout.rect.y || !contains(layout.rect, x, y) {
        return None;
    }
    if contains(layout.toggle, x, y) {
        return Some(RailHit::Toggle);
    }
    for tab in &layout.tabs {
        if contains(tab.close, x, y) {
            return Some(RailHit::Close(tab.index));
        }
        if contains(tab.rect, x, y) {
            return Some(RailHit::Activate(tab.index));
        }
    }
    if contains(layout.new_tab, x, y) {
        return Some(RailHit::NewTab);
    }
    None
}

pub fn paint_rail(dest: &mut Pixmap, scale: f32, layout: &RailLayout, view: &RailView<'_>) {
    if layout.rect.width <= 0.0 || layout.rect.height <= 0.0 {
        return;
    }
    let scale = safe_scale(scale);
    fill_round(dest, layout.rect, scale, 0.0, COLOR_TAB_STRIP);

    let toggle = layout.toggle;
    fill_round(dest, toggle, scale, 3.0, COLOR_TAB_ACTIVE);
    dest.fill_rect(
        Rect::new(
            toggle.x * scale,
            toggle.y * scale,
            2.0 * scale,
            toggle.height * scale,
        ),
        ACCENT,
    );
    draw_text(
        dest,
        if view.expanded { "<" } else { ">" },
        toggle.x + 6.0,
        toggle.y + 6.0,
        scale,
        RAIL_TEXT_SIZE,
        COLOR_TEXT,
    );

    for tab in &layout.tabs {
        let active = tab.index == view.active;
        let hovered = view.hover == Some(tab.index);
        let surface = if active {
            COLOR_TAB_ACTIVE
        } else if hovered {
            COLOR_DROPDOWN_ACTIVE
        } else {
            COLOR_TAB
        };
        fill_round(dest, tab.rect, scale, 3.0, surface);
        if active {
            dest.fill_rect(
                Rect::new(
                    tab.rect.x * scale,
                    tab.rect.y * scale,
                    2.0 * scale,
                    tab.rect.height * scale,
                ),
                ACCENT,
            );
        }
        let label = view.labels.get(tab.index).map_or("", String::as_str);
        let icon = crate::favicon::Favicon::fallback(label);
        if view.expanded {
            paint_favicon(dest, &icon, tab.rect.x + 4.0, tab.rect.y + 5.0, scale);
            draw_text(
                dest,
                &tab.title,
                tab.rect.x + 25.0,
                tab.rect.y + 6.0,
                scale,
                RAIL_TEXT_SIZE,
                COLOR_TEXT,
            );
            let close = tab.close;
            if close.width > 0.0 && close.height > 0.0 {
                fill_round(dest, close, scale, 3.0, COLOR_ADDRESS_BG);
                draw_text(
                    dest,
                    "x",
                    close.x + 3.0,
                    close.y + 2.0,
                    scale,
                    RAIL_TEXT_SIZE,
                    COLOR_TEXT,
                );
            }
        } else {
            paint_favicon(dest, &icon, tab.rect.x + 2.0, tab.rect.y + 7.0, scale);
        }
    }

    let new_tab = layout.new_tab;
    if new_tab.width > 0.0 && new_tab.height > 0.0 {
        draw_text(
            dest,
            "+",
            new_tab.x + 7.0,
            new_tab.y + 5.0,
            scale,
            16.0,
            COLOR_TEXT,
        );
    }
}

pub fn draw_rail(
    dest: &mut [u32],
    dest_width: u32,
    dest_height: u32,
    scale: f32,
    view: &ChromeView<'_>,
) -> usize {
    let Some(rail) = view.rail else {
        return 0;
    };
    if dest_width == 0
        || dest_height == 0
        || dest.len() < (dest_width as usize) * (dest_height as usize)
    {
        return 0;
    }
    let scale = safe_scale(scale);
    let layout = layout_rail(
        dest_width as f32 / scale,
        dest_height as f32 / scale,
        scale,
        &rail,
    );
    let mut layer = Pixmap::new(dest_width, dest_height);
    paint_rail(&mut layer, scale, &layout, &rail);

    let mut painted = 0usize;
    for (index, color) in layer.pixels.iter().enumerate() {
        if color.a == 0 {
            continue;
        }
        let base = dest[index];
        let alpha = f32::from(color.a) / 255.0;
        let mix = |channel: u32, target: u8| -> u32 {
            let value = channel as f32 * (1.0 - alpha) + f32::from(target) * alpha;
            value.round().clamp(0.0, 255.0) as u32
        };
        dest[index] = (mix(base >> 16 & 0xFF, color.r) << 16)
            | (mix(base >> 8 & 0xFF, color.g) << 8)
            | mix(base & 0xFF, color.b);
        painted += 1;
    }
    painted
}

pub fn draw_rail_over_pixmap(dest: &mut Pixmap, scale: f32, view: &ChromeView<'_>) -> usize {
    let Some(rail) = view.rail else {
        return 0;
    };
    let width = dest.width;
    let height = dest.height;
    if width == 0 || height == 0 {
        return 0;
    }
    let scale = safe_scale(scale);
    let layout = layout_rail(width as f32 / scale, height as f32 / scale, scale, &rail);
    let mut layer = Pixmap::new(width, height);
    paint_rail(&mut layer, scale, &layout, &rail);

    let mut painted = 0usize;
    for (index, color) in layer.pixels.iter().enumerate() {
        if color.a == 0 {
            continue;
        }
        if color.a == 255 {
            dest.pixels[index] = Color::new(color.r, color.g, color.b, 0xFF);
            painted += 1;
            continue;
        }
        let base = dest.pixels[index];
        let alpha = f32::from(color.a) / 255.0;
        let mix = |channel: u8, target: u8| -> u8 {
            let value = f32::from(channel) * (1.0 - alpha) + f32::from(target) * alpha;
            value.round().clamp(0.0, 255.0) as u8
        };
        dest.pixels[index] = Color::new(
            mix(base.r, color.r),
            mix(base.g, color.g),
            mix(base.b, color.b),
            0xFF,
        );
        painted += 1;
    }
    painted
}
