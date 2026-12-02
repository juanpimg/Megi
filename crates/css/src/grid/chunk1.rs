#[allow(unused_imports)]
use super::*;

pub(crate) const MAX_TRACKS: usize = 1024;

pub(crate) const MAX_REPEAT: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TrackMin {
    Fixed(Length),
    Auto,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TrackMax {
    Fixed(Length),
    Fraction(f32),
    Auto,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TrackSize {
    Fixed(Length),

    Fraction(f32),

    Auto,

    MinMax { min: TrackMin, max: TrackMax },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoRepeatKind {
    Fill,
    Fit,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AutoRepeat {
    pub kind: AutoRepeatKind,
    pub tracks: Vec<TrackSize>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum GridLine {
    #[default]
    Auto,

    Line(i32),

    Span(u32),

    Name(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GridAutoFlow {
    #[default]
    Row,
    Column,
    RowDense,
    ColumnDense,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GridContentDistribution {
    #[default]
    Stretch,
    Start,
    End,
    Center,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GridTemplateAreas {
    pub rows: usize,
    pub columns: usize,

    pub cells: Vec<Option<String>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GridTemplate {
    pub tracks: Vec<TrackSize>,

    pub auto_repeat: Option<AutoRepeat>,

    pub line_names: Vec<Vec<String>>,
}

impl GridTemplate {
    pub fn is_none(&self) -> bool {
        self.tracks.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ComputedGrid {
    pub template_columns: GridTemplate,
    pub template_rows: GridTemplate,
    pub auto_rows: GridTemplate,

    pub justify_items: AlignItems,

    pub justify_self: AlignSelf,

    pub is_inline_grid: bool,

    pub column_start: GridLine,
    pub column_end: GridLine,

    pub row_start: GridLine,
    pub row_end: GridLine,

    pub order: i32,

    pub auto_flow: GridAutoFlow,

    pub template_areas: Option<GridTemplateAreas>,

    pub grid_area: Option<String>,

    pub justify_content: GridContentDistribution,

    pub align_content: GridContentDistribution,
}

/// Splits the `grid-template` shorthand at its first top-level `/`.
/// Parentheses/brackets are respected so `minmax()`/`repeat()` bodies are never
/// mistaken for the separator (CSS Grid §7.4).
fn split_grid_template(raw: &str) -> (&str, &str) {
    let mut depth = 0usize;
    for (index, byte) in raw.bytes().enumerate() {
        match byte {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth = depth.saturating_sub(1),
            b'/' if depth == 0 => return (raw[..index].trim(), raw[index + 1..].trim()),
            _ => {}
        }
    }
    (raw.trim(), "")
}

pub(crate) fn compute_grid(
    entries: &Declarations<'_>,
    font_size: f32,
    root_font_size: f32,
) -> ComputedGrid {
    let mut grid = ComputedGrid {
        justify_items: AlignItems::Stretch,
        justify_self: AlignSelf::Auto,
        ..ComputedGrid::default()
    };
    // CSS Grid Layout §7.4: `grid-template` is a shorthand for
    // `grid-template-rows` / `grid-template-columns` (and resets the areas).
    // Longhands declared alongside it win, matching the convention used below
    // for the placement shorthands. Wikipedia Vector 2022's
    // `.mw-page-container-inner` relies on this shorthand for its two columns.
    if let Some(value) = find_declaration(entries, "grid-template") {
        let (rows, columns) = split_grid_template(&value.raw_value);
        grid.template_rows = parse_template(rows, font_size, root_font_size);
        grid.template_columns = parse_template(columns, font_size, root_font_size);
        grid.template_areas = None;
    }
    if let Some(value) = find_declaration(entries, "grid-template-columns") {
        grid.template_columns = parse_template(&value.raw_value, font_size, root_font_size);
    }
    if let Some(value) = find_declaration(entries, "grid-template-rows") {
        grid.template_rows = parse_template(&value.raw_value, font_size, root_font_size);
    }
    if let Some(value) = find_declaration(entries, "grid-auto-rows") {
        grid.auto_rows = parse_template(&value.raw_value, font_size, root_font_size);
    }
    if let Some(value) = find_declaration(entries, "justify-items") {
        grid.justify_items = parse_align_items(value.raw_value.trim());
    }
    if let Some(value) = find_declaration(entries, "justify-self") {
        grid.justify_self = parse_align_self(value.raw_value.trim());
    }
    grid.is_inline_grid = find_declaration(entries, "display").is_some_and(|declaration| {
        declaration
            .raw_value
            .trim()
            .eq_ignore_ascii_case("inline-grid")
    });
    parse_placement(
        entries,
        "grid-column",
        &mut grid.column_start,
        &mut grid.column_end,
    );
    parse_placement(entries, "grid-row", &mut grid.row_start, &mut grid.row_end);

    if let Some(value) = find_declaration(entries, "grid-column-start") {
        grid.column_start = parse_grid_line(&value.raw_value);
    }
    if let Some(value) = find_declaration(entries, "grid-column-end") {
        grid.column_end = parse_grid_line(&value.raw_value);
    }
    if let Some(value) = find_declaration(entries, "grid-row-start") {
        grid.row_start = parse_grid_line(&value.raw_value);
    }
    if let Some(value) = find_declaration(entries, "grid-row-end") {
        grid.row_end = parse_grid_line(&value.raw_value);
    }
    grid.order = find_declaration(entries, "order")
        .and_then(|declaration| declaration.raw_value.trim().parse::<i32>().ok())
        .unwrap_or(0);
    if let Some(value) = find_declaration(entries, "grid-auto-flow") {
        grid.auto_flow = parse_auto_flow(&value.raw_value);
    }
    if let Some(value) = find_declaration(entries, "grid-template-areas") {
        grid.template_areas = parse_template_areas(&value.raw_value);
    }
    if let Some(value) = find_declaration(entries, "grid-area") {
        parse_grid_area(&value.raw_value, &mut grid);
    }
    if let Some(value) = find_declaration(entries, "justify-content") {
        grid.justify_content = parse_content_distribution(&value.raw_value);
    }
    if let Some(value) = find_declaration(entries, "align-content") {
        grid.align_content = parse_content_distribution(&value.raw_value);
    }
    grid
}

pub(crate) fn parse_auto_flow(raw: &str) -> GridAutoFlow {
    let mut column = false;
    let mut dense = false;
    for token in raw.split_whitespace() {
        match token.to_ascii_lowercase().as_str() {
            "column" => column = true,
            "dense" => dense = true,
            "row" => {}
            _ => {}
        }
    }
    match (column, dense) {
        (false, false) => GridAutoFlow::Row,
        (true, false) => GridAutoFlow::Column,
        (false, true) => GridAutoFlow::RowDense,
        (true, true) => GridAutoFlow::ColumnDense,
    }
}

pub(crate) fn parse_content_distribution(raw: &str) -> GridContentDistribution {
    match raw.trim().to_ascii_lowercase().as_str() {
        "start" | "flex-start" | "left" => GridContentDistribution::Start,
        "end" | "flex-end" | "right" => GridContentDistribution::End,
        "center" => GridContentDistribution::Center,
        "space-between" => GridContentDistribution::SpaceBetween,
        "space-around" => GridContentDistribution::SpaceAround,
        "space-evenly" => GridContentDistribution::SpaceEvenly,

        _ => GridContentDistribution::Stretch,
    }
}

pub(crate) fn parse_template_areas(raw: &str) -> Option<GridTemplateAreas> {
    let mut rows: Vec<Vec<Option<String>>> = Vec::new();
    let mut chars = raw.chars().peekable();
    while let Some(&ch) = chars.peek() {
        if ch == '"' || ch == '\'' {
            let quote = ch;
            chars.next();
            let mut row = String::new();
            while let Some(ch) = chars.next() {
                if ch == quote {
                    break;
                }
                if ch == '\\' {
                    if let Some(escaped) = chars.next() {
                        row.push(escaped);
                    }
                } else {
                    row.push(ch);
                }
            }
            let cells: Vec<Option<String>> = row
                .split_whitespace()
                .map(|cell| {
                    if cell == "." {
                        None
                    } else {
                        // CSS Grid §7.3 area names are `<custom-ident>`s; the
                        // engine folds `<grid-line>` idents to lower case when
                        // parsing `grid-area` (see parse_grid_line), so fold
                        // area names the same way for lookup to match.
                        Some(cell.to_ascii_lowercase())
                    }
                })
                .collect();
            if cells.is_empty() || cells.len() > MAX_TRACKS {
                return None;
            }
            rows.push(cells);
            if rows.len() > MAX_TRACKS {
                return None;
            }
        } else {
            chars.next();
        }
    }
    if rows.is_empty() {
        return None;
    }
    let columns = rows[0].len();
    if rows.iter().any(|row| row.len() != columns) {
        // Non-rectangular area templates are invalid (CSS Grid 1 §7.3).
        return None;
    }
    let mut cells = Vec::with_capacity(rows.len() * columns);
    for row in &mut rows {
        cells.append(row);
    }
    Some(GridTemplateAreas {
        rows: cells.len() / columns,
        columns,
        cells,
    })
}

pub(crate) fn parse_grid_area(raw: &str, grid: &mut ComputedGrid) {
    let components: Vec<&str> = raw
        .split('/')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    if components.is_empty() {
        return;
    }
    if components.len() == 1 {
        let component = components[0];
        let line = parse_grid_line(component);
        if matches!(line, GridLine::Name(_)) {
            if let GridLine::Name(name) = line {
                grid.grid_area = Some(name);
            }
        } else {
            grid.row_start = line;
        }
        return;
    }
    grid.row_start = parse_grid_line(components[0]);
    grid.column_start = parse_grid_line(components[1]);
    if let Some(component) = components.get(2) {
        grid.row_end = parse_grid_line(component);
    }
    if let Some(component) = components.get(3) {
        grid.column_end = parse_grid_line(component);
    }
}

pub(crate) fn parse_placement(
    entries: &Declarations<'_>,
    property: &str,
    start: &mut GridLine,
    end: &mut GridLine,
) {
    let Some(value) = find_declaration(entries, property) else {
        return;
    };
    let value = value.raw_value.trim();
    let mut parts = value.split('/');
    if let Some(first) = parts.next() {
        *start = parse_grid_line(first);
    }
    if let Some(second) = parts.next() {
        *end = parse_grid_line(second);
    } else {
        *end = GridLine::Auto;
    }
}
