use megi_webview::layout::Rect;
use megi_webview::paint::Pixmap;

use super::drawing::*;
use super::*;

pub fn dropdown_layout(
    control: &crate::links::CssRect,
    option_count: usize,
    css_viewport_height: u32,
    scroll_y: u32,
    scroll: usize,
) -> DropdownList {
    let items: Vec<DropdownItem> = (0..option_count)
        .map(|index| DropdownItem {
            label: index.to_string(),
            option_index: Some(index),
        })
        .collect();
    dropdown_layout_items(control, &items, css_viewport_height, scroll_y, scroll)
}

pub fn dropdown_layout_items(
    control: &crate::links::CssRect,
    items: &[DropdownItem],
    css_viewport_height: u32,
    scroll_y: u32,
    scroll: usize,
) -> DropdownList {
    let option_count = items.len();
    let rows = option_count.min(DROPDOWN_MAX_VISIBLE);
    let height = rows as f32 * DROPDOWN_ROW_HEIGHT + 4.0;
    let viewport = css_viewport_height as f32;
    let control_top = control.y - scroll_y as f32;
    let control_bottom = control_top + control.height;
    let (top, above) = if control_bottom + height <= viewport {
        (control_bottom + 1.0, false)
    } else {
        ((control_top - height - 1.0).max(0.0), true)
    };
    let width = control.width.max(80.0);
    let rect = Rect::new(control.x, top, width, height);
    let scroll = scroll.min(option_count.saturating_sub(rows));
    let mut row_rects = Vec::with_capacity(rows);
    for index in 0..rows {
        row_rects.push(Rect::new(
            rect.x + 1.0,
            rect.y + 2.0 + index as f32 * DROPDOWN_ROW_HEIGHT,
            rect.width - 2.0,
            DROPDOWN_ROW_HEIGHT,
        ));
    }
    DropdownList {
        rect,
        rows: row_rects,
        visible: rows,
        first: scroll,
        total: option_count,
        above,
        items: items.to_vec(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DropdownItem {
    pub label: String,

    pub option_index: Option<usize>,
}

impl DropdownItem {
    pub const fn is_option(&self) -> bool {
        self.option_index.is_some()
    }
}

pub fn dropdown_items(options: &[crate::forms::SelectOption]) -> Vec<DropdownItem> {
    let mut items = Vec::with_capacity(options.len());
    let mut current_group: Option<&str> = None;
    for (index, option) in options.iter().enumerate() {
        let group = option.group.as_deref();
        if let Some(group) = group
            && current_group != Some(group)
        {
            items.push(DropdownItem {
                label: group.to_string(),
                option_index: None,
            });
        }
        if group.is_none() {
            current_group = None;
        } else {
            current_group = group;
        }
        items.push(DropdownItem {
            label: option.label.clone(),
            option_index: Some(index),
        });
    }
    items
}

#[derive(Clone, Debug, PartialEq)]
pub struct DropdownList {
    pub rect: Rect,

    pub rows: Vec<Rect>,

    pub visible: usize,

    pub first: usize,

    pub total: usize,

    pub above: bool,

    pub items: Vec<DropdownItem>,
}

impl DropdownList {
    pub fn hit_option(&self, x: f32, y: f32) -> Option<usize> {
        for (row, rect) in self.rows.iter().enumerate() {
            if contains(*rect, x, y) {
                return self
                    .items
                    .get(self.first + row)
                    .and_then(|item| item.option_index);
            }
        }
        None
    }

    pub fn hit_row(&self, x: f32, y: f32) -> Option<usize> {
        for (row, rect) in self.rows.iter().enumerate() {
            if contains(*rect, x, y) {
                return Some(self.first + row);
            }
        }
        None
    }

    pub fn contains_point(&self, x: f32, y: f32) -> bool {
        contains(self.rect, x, y)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DropdownState {
    pub form_id: u32,
    /// Control rectangle in page CSS coordinates.
    pub control_rect: crate::links::CssRect,

    pub options: Vec<crate::forms::SelectOption>,

    pub scroll: usize,

    pub active: Option<usize>,
}

impl DropdownState {
    pub fn open(
        form_id: u32,
        control_rect: crate::links::CssRect,
        options: Vec<crate::forms::SelectOption>,
    ) -> Self {
        let active = options.iter().position(|option| option.selected);
        Self {
            form_id,
            control_rect,
            options,
            scroll: 0,
            active,
        }
    }

    pub fn close(&mut self) {
        self.options.clear();
    }

    pub fn scroll_by(&mut self, direction: i32) -> bool {
        let max = self.options.len().saturating_sub(DROPDOWN_MAX_VISIBLE);
        let next = (self.scroll as i32 + direction).clamp(0, max as i32) as usize;
        let changed = next != self.scroll;
        self.scroll = next;
        changed
    }

    pub const fn active(&self) -> Option<usize> {
        self.active
    }

    pub fn items(&self) -> Vec<DropdownItem> {
        dropdown_items(&self.options)
    }

    pub fn row_count(&self) -> usize {
        self.items().len()
    }

    pub fn move_active(&mut self, down: bool) -> bool {
        let items = self.items();
        if !items.iter().any(DropdownItem::is_option) {
            return false;
        }
        let mut row = self.active.unwrap_or(0);
        let step = if down { 1 } else { items.len() - 1 };
        for _ in 0..items.len() {
            row = (row + step) % items.len();
            if items.get(row).is_some_and(DropdownItem::is_option) {
                break;
            }
        }
        self.active = Some(row);
        self.scroll_to_active(items.len());
        true
    }

    pub fn move_home(&mut self) -> bool {
        let items = self.items();
        let Some(row) = items.iter().position(DropdownItem::is_option) else {
            return false;
        };
        self.active = Some(row);
        self.scroll = 0;
        true
    }

    pub fn move_end(&mut self) -> bool {
        let items = self.items();
        let Some(row) = items.iter().rposition(DropdownItem::is_option) else {
            return false;
        };
        self.active = Some(row);
        self.scroll_to_active(items.len());
        true
    }

    pub fn move_page(&mut self, down: bool) -> bool {
        let items = self.items();
        let selectable: Vec<usize> = items
            .iter()
            .enumerate()
            .filter_map(|(row, item)| item.is_option().then_some(row))
            .collect();
        if selectable.is_empty() {
            return false;
        }
        let current = self.active.unwrap_or(selectable[0]);
        let target = if down {
            let position = selectable
                .iter()
                .position(|row| *row >= current)
                .unwrap_or(0);
            selectable[(position + DROPDOWN_MAX_VISIBLE).min(selectable.len() - 1)]
        } else {
            let position = selectable
                .iter()
                .rposition(|row| *row <= current)
                .unwrap_or(0);
            selectable[position.saturating_sub(DROPDOWN_MAX_VISIBLE)]
        };
        self.active = Some(target);
        self.scroll_to_active(items.len());
        true
    }

    pub fn first_char(&mut self, character: char) -> bool {
        let items = self.items();
        let character = character.to_ascii_lowercase();
        let Some(row) = items.iter().position(|item| {
            item.is_option() && item.label.to_ascii_lowercase().starts_with(character)
        }) else {
            return false;
        };
        self.active = Some(row);
        self.scroll_to_active(items.len());
        true
    }

    fn scroll_to_active(&mut self, total: usize) {
        if let Some(active) = self.active {
            if active < self.scroll {
                self.scroll = active;
            } else if active >= self.scroll + DROPDOWN_MAX_VISIBLE {
                self.scroll = active + 1 - DROPDOWN_MAX_VISIBLE;
            }
            self.scroll = self.scroll.min(total.saturating_sub(DROPDOWN_MAX_VISIBLE));
        }
    }

    pub fn is_open(&self) -> bool {
        !self.options.is_empty()
    }
}

pub(crate) fn paint_dropdown(
    pixmap: &mut Pixmap,
    scale: f32,
    view: &ChromeView<'_>,
    dropdown: &DropdownState,
) {
    let items = dropdown.items();
    let list = dropdown_layout_items(
        &dropdown.control_rect,
        &items,
        view.css_viewport_height,
        view.scroll_y,
        dropdown.scroll,
    );
    paint_panel(pixmap, list.rect, scale, MENU_RADIUS, COLOR_DROPDOWN_BG);
    for (row, rect) in list.rows.iter().enumerate() {
        let item_index = list.first + row;
        let Some(item) = items.get(item_index) else {
            break;
        };
        let option = item
            .option_index
            .and_then(|index| dropdown.options.get(index));
        let background = if item.option_index.is_none() {
            COLOR_GROUP_HEADER
        } else if dropdown.active == Some(item_index) {
            COLOR_DROPDOWN_ACTIVE
        } else if option.is_some_and(|option| option.selected) {
            COLOR_DROPDOWN_SELECTED
        } else {
            COLOR_DROPDOWN_BG
        };
        pixmap.fill_rect(scaled(*rect, scale), background);
        if item.option_index.is_none() {
            draw_text(
                pixmap,
                &format!("{}:", item.label),
                rect.x + 6.0,
                rect.y + 4.0,
                scale,
                MENU_TEXT_SIZE,
                COLOR_SCROLL,
            );
        } else {
            draw_text(
                pixmap,
                &item.label,
                rect.x + 10.0,
                rect.y + 4.0,
                scale,
                MENU_TEXT_SIZE,
                COLOR_ADDRESS_TEXT,
            );
        }
    }

    if items.len() > list.visible {
        let track = Rect::new(
            list.rect.x + list.rect.width - 6.0,
            list.rect.y + 2.0,
            3.0,
            list.rect.height - 4.0,
        );
        pixmap.fill_rect(scaled(track, scale), COLOR_SCROLL_TRACK);
        let ratio = list.visible as f32 / items.len() as f32;
        let thumb_height = (track.height * ratio).max(8.0);
        let max_scroll = items.len().saturating_sub(list.visible).max(1) as f32;
        let offset = (list.first as f32 / max_scroll) * (track.height - thumb_height).max(0.0);
        pixmap.fill_rect(
            scaled(
                Rect::new(track.x, track.y + offset, track.width, thumb_height),
                scale,
            ),
            COLOR_SCROLL,
        );
    }
}
