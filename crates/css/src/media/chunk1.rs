use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ColorScheme {
    #[default]
    Light,
    Dark,
}

impl ColorScheme {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            "light dark" | "dark light" => Some(Self::Light),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MediaContext {
    /// Viewport size in CSS pixels, if known.
    pub viewport: Option<(f32, f32)>,

    pub resolution: f32,

    pub screen: bool,

    pub color_scheme: ColorScheme,

    pub reduced_motion: bool,
}

impl Default for MediaContext {
    fn default() -> Self {
        Self {
            viewport: None,
            resolution: 1.0,
            screen: true,
            color_scheme: ColorScheme::Light,
            reduced_motion: false,
        }
    }
}

impl MediaContext {
    pub fn with_viewport(width: f32, height: f32) -> Self {
        Self {
            viewport: Some((width, height)),
            resolution: 1.0,
            screen: true,
            color_scheme: ColorScheme::Light,
            reduced_motion: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MediaType {
    All,

    Screen,

    Print,

    Other(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaQualifier {
    Not,

    Only,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orientation {
    Portrait,
    Landscape,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MediaFeature {
    MinWidth(f32),
    MaxWidth(f32),
    Width(f32),
    MinHeight(f32),
    MaxHeight(f32),
    Height(f32),
    /// Strict range syntax `(width > <length>)` (Media Queries 4 §4.2).
    WidthGreaterThan(f32),
    /// Strict range syntax `(width < <length>)` (Media Queries 4 §4.2).
    WidthLessThan(f32),
    /// Strict range syntax `(height > <length>)` (Media Queries 4 §4.2).
    HeightGreaterThan(f32),
    /// Strict range syntax `(height < <length>)` (Media Queries 4 §4.2).
    HeightLessThan(f32),
    Orientation(Orientation),
    PrefersColorScheme(ColorScheme),
    PrefersReducedMotion(bool),
    /// Device resolution in dppx (Media Queries 4 §5.1).
    Resolution(f32),
    MinResolution(f32),
    MaxResolution(f32),

    Unsupported,
}

impl MediaFeature {
    /// Evaluates this feature against `context` (viewport in CSS px).
    pub fn evaluate(&self, context: &MediaContext) -> bool {
        match self {
            Self::PrefersColorScheme(scheme) => return *scheme == context.color_scheme,
            Self::PrefersReducedMotion(value) => return *value == context.reduced_motion,
            Self::Resolution(value) => return (context.resolution - *value).abs() < 0.01,
            Self::MinResolution(value) => return context.resolution >= *value,
            Self::MaxResolution(value) => return context.resolution <= *value,
            Self::Unsupported => return false,
            _ => {}
        }
        let Some((width, height)) = context.viewport else {
            return false;
        };
        match self {
            Self::MinWidth(value) => width >= *value,
            Self::MaxWidth(value) => width <= *value,
            Self::Width(value) => (width - *value).abs() < 0.5,
            Self::WidthGreaterThan(value) => width > *value,
            Self::WidthLessThan(value) => width < *value,
            Self::MinHeight(value) => height >= *value,
            Self::MaxHeight(value) => height <= *value,
            Self::Height(value) => (height - *value).abs() < 0.5,
            Self::HeightGreaterThan(value) => height > *value,
            Self::HeightLessThan(value) => height < *value,
            Self::Orientation(Orientation::Portrait) => height >= width,
            Self::Orientation(Orientation::Landscape) => width > height,
            _ => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum MediaCondition {
    Feature(MediaFeature),
    Not(Box<MediaCondition>),
    And(Box<MediaCondition>, Box<MediaCondition>),
    Or(Box<MediaCondition>, Box<MediaCondition>),
}

impl MediaCondition {
    pub fn evaluate(&self, context: &MediaContext) -> bool {
        match self {
            Self::Feature(feature) => feature.evaluate(context),
            Self::Not(condition) => !condition.evaluate(context),
            Self::And(left, right) => left.evaluate(context) && right.evaluate(context),
            Self::Or(left, right) => left.evaluate(context) || right.evaluate(context),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MediaQuery {
    pub qualifier: Option<MediaQualifier>,

    pub media_type: Option<MediaType>,

    pub condition: Option<MediaCondition>,
}

impl MediaQuery {
    pub fn never() -> Self {
        Self {
            qualifier: Some(MediaQualifier::Not),
            media_type: Some(MediaType::All),
            condition: None,
        }
    }

    pub fn matches(&self, context: &MediaContext) -> bool {
        let media_type_matches = match &self.media_type {
            None | Some(MediaType::All) => true,
            Some(MediaType::Screen) => context.screen,
            Some(MediaType::Print) => !context.screen,
            Some(MediaType::Other(_)) => false,
        };
        let matches = media_type_matches
            && self
                .condition
                .as_ref()
                .is_none_or(|condition| condition.evaluate(context));
        match self.qualifier {
            Some(MediaQualifier::Not) => !matches,
            _ => matches,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaQueryList {
    pub queries: Vec<MediaQuery>,
}

impl MediaQueryList {
    pub fn is_empty(&self) -> bool {
        self.queries.is_empty()
    }
}

pub fn evaluate(query_list: &MediaQueryList, context: &MediaContext) -> bool {
    if query_list.queries.is_empty() {
        return true;
    }
    query_list
        .queries
        .iter()
        .any(|query| query.matches(context))
}

pub fn parse_media_query_list(input: &str) -> MediaQueryList {
    let mut list = MediaQueryList::default();
    for fragment in split_top_level_commas(input) {
        let fragment = fragment.trim();
        if fragment.is_empty() {
            continue;
        }
        let tokens: Vec<CssToken> = crate::tokenizer::tokenize(fragment)
            .into_iter()
            .filter(|token| !matches!(token, CssToken::Whitespace | CssToken::Eof))
            .collect();
        match parse_media_query(&tokens) {
            Some(query) => list.queries.push(query),
            None => list.queries.push(MediaQuery::never()),
        }
    }
    list
}

pub(crate) fn split_top_level_commas(input: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (index, ch) in input.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                parts.push(&input[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    parts.push(&input[start..]);
    parts
}

pub(crate) struct MediaParser<'a> {
    pub(crate) tokens: &'a [CssToken],
    pub(crate) pos: usize,
}

impl<'a> MediaParser<'a> {
    pub(crate) fn new(tokens: &'a [CssToken]) -> Self {
        Self { tokens, pos: 0 }
    }

    pub(crate) fn peek(&self) -> Option<&'a CssToken> {
        self.tokens.get(self.pos)
    }

    pub(crate) fn peek_ident(&self) -> Option<&'a str> {
        match self.peek() {
            Some(CssToken::Ident(name)) => Some(name.as_str()),
            _ => None,
        }
    }

    pub(crate) fn peek_ident_is(&self, keyword: &str) -> bool {
        self.peek_ident()
            .is_some_and(|ident| ident.eq_ignore_ascii_case(keyword))
    }
}

pub(crate) fn parse_media_query(tokens: &[CssToken]) -> Option<MediaQuery> {
    let mut parser = MediaParser::new(tokens);

    let mut qualifier = None;
    if parser.peek_ident_is("not") || parser.peek_ident_is("only") {
        let qualifier_keyword = parser.peek_ident()?.to_ascii_lowercase();
        let next_is_media_type = matches!(parser.tokens.get(1), Some(CssToken::Ident(_)));
        if next_is_media_type {
            qualifier = Some(if qualifier_keyword == "not" {
                MediaQualifier::Not
            } else {
                MediaQualifier::Only
            });
            parser.pos += 1;
        }
    }

    let media_type = match parser.peek_ident() {
        Some(ident) => {
            let lower = ident.to_ascii_lowercase();
            match lower.as_str() {
                "and" | "or" | "only" => return None,
                "not" => None,
                _ => {
                    parser.pos += 1;
                    Some(match lower.as_str() {
                        "all" => MediaType::All,
                        "screen" => MediaType::Screen,
                        "print" => MediaType::Print,
                        _ => MediaType::Other(lower),
                    })
                }
            }
        }
        None => None,
    };
    if qualifier.is_some() && media_type.is_none() {
        return None;
    }

    let condition = if media_type.is_some() {
        if parser.peek().is_none() {
            None
        } else {
            if !parser.peek_ident_is("and") {
                return None;
            }
            parser.pos += 1;
            Some(parse_condition(&mut parser, 0)?)
        }
    } else if parser.peek().is_some() {
        Some(parse_condition(&mut parser, 0)?)
    } else {
        return None;
    };

    if parser.peek().is_some() {
        return None;
    }

    Some(MediaQuery {
        qualifier,
        media_type,
        condition,
    })
}

pub const MAX_MEDIA_NESTING: usize = 32;

use std::cell::Cell;

thread_local! {
    static CURRENT_COLOR_SCHEME: Cell<ColorScheme> = const { Cell::new(ColorScheme::Light) };
}

use std::sync::atomic::{AtomicU8, Ordering};

static GLOBAL_COLOR_SCHEME: AtomicU8 = AtomicU8::new(0);

pub fn set_global_color_scheme(scheme: ColorScheme) {
    GLOBAL_COLOR_SCHEME.store(
        match scheme {
            ColorScheme::Dark => 2,
            _ => 1,
        },
        Ordering::Relaxed,
    );
}

pub fn clear_global_color_scheme() {
    GLOBAL_COLOR_SCHEME.store(0, Ordering::Relaxed);
}

pub fn current_color_scheme() -> ColorScheme {
    match GLOBAL_COLOR_SCHEME.load(Ordering::Relaxed) {
        1 => ColorScheme::Light,
        2 => ColorScheme::Dark,
        _ => CURRENT_COLOR_SCHEME.with(Cell::get),
    }
}

pub fn with_color_scheme<T>(scheme: ColorScheme, f: impl FnOnce() -> T) -> T {
    let previous = CURRENT_COLOR_SCHEME.with(|cell| cell.replace(scheme));
    struct Restore(ColorScheme);
    impl Drop for Restore {
        fn drop(&mut self) {
            CURRENT_COLOR_SCHEME.with(|cell| cell.set(self.0));
        }
    }
    let _restore = Restore(previous);
    f()
}
