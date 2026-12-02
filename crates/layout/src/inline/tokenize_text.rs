//! Text-node tokenization: white-space processing, words, spaces and breaks.
//!
//! CSS Text 3 §3–§5. Split out of `tokens` to keep both modules focused.
use super::*;

fn flush_word(
    pool: &str,
    word_start: usize,
    style: &ComputedStyle,
    style_id: u32,
    line_metrics: (f32, f32),
    measurer: &dyn TextMeasurer,
    tokens: &mut Vec<InlineToken>,
) {
    let (ascent, descent) = line_metrics;
    if word_start >= pool.len() {
        return;
    }
    let width = shaped_width(measurer, &pool[word_start..], style);
    tokens.push(InlineToken::Word {
        start: word_start,
        end: pool.len(),
        width,
        style: style_id,
        ascent,
        descent,
    });
}

/// Pushes a collapsible space token (CSS Text 3 §4.1 white-space collapsing).
fn push_collapsible_space(
    style_id: u32,
    width: f32,
    ascent: f32,
    descent: f32,
    allow_wrap: bool,
    tokens: &mut Vec<InlineToken>,
) {
    tokens.push(InlineToken::Space {
        text: ' ',
        width,
        style: style_id,
        ascent,
        descent,
        collapsible: true,
        allow_wrap,
    });
}

/// Tokenizes a text node into words, spaces, break opportunities and forced breaks
/// following the element's `white-space` processing model (CSS Text 3 §4).
///
/// ## Soft hyphens (U+00AD)
///
/// A soft hyphen is a formatting character: it is invisible while the line is not
/// broken there, and only produces a rendered `-` when the line ends at it. It is
/// modeled as a zero-width [`InlineToken::HyphenationPoint`] break opportunity; the
/// rendered hyphen is only materialized when a line actually breaks at that point
/// (see [`break_into_lines`]).
pub(crate) fn tokenize_text(
    txt: &str,
    style: &ComputedStyle,
    style_id: u32,
    measurer: &dyn TextMeasurer,
    pool: &mut String,
    tokens: &mut Vec<InlineToken>,
) {
    let white_space = style.white_space;
    // CSS `text-transform` is applied to the rendered text while shaping; the DOM tree is
    // untouched (documented) and all line breaking/measurement below works on the
    // transformed run stored in the per-IFC pool.
    let transformed = transform_text(txt, style.text_transform);
    let txt: &str = &transformed;
    let (line_ascent, line_descent) = line_box_extents(&metrics_styled(measurer, style));

    if white_space == WhiteSpace::Pre {
        for (index, line) in txt.split('\n').enumerate() {
            if index > 0 {
                tokens.push(InlineToken::ForcedBreak);
            }
            let start = pool.len();
            for ch in line.chars() {
                if ch != '\u{00AD}' {
                    pool.push(ch);
                }
            }
            if start < pool.len() {
                let width = shaped_width(measurer, &pool[start..], style);
                tokens.push(InlineToken::Word {
                    start,
                    end: pool.len(),
                    width,
                    style: style_id,
                    ascent: line_ascent,
                    descent: line_descent,
                });
            }
        }
        return;
    }

    let collapses_spaces = white_space != WhiteSpace::PreWrap;
    let break_on_newline = matches!(white_space, WhiteSpace::PreWrap | WhiteSpace::PreLine);
    let allow_wrap = white_space != WhiteSpace::Nowrap;

    let mut word_start = pool.len();
    let mut pending_collapsible_space = false;
    let mut collapsible_space_width: Option<f32> = None;

    // Helper: CJK ideographs and kana are break opportunities per UAX #14.
    fn is_cjk_break(ch: char) -> bool {
        matches!(ch as u32,
            0x2E80..=0x2EFF |
            0x2F00..=0x2FDF |
            0x3000..=0x303F |
            0x3040..=0x309F |
            0x30A0..=0x30FF |
            0x3100..=0x312F |
            0x3130..=0x318F |
            0x3190..=0x319F |
            0x31A0..=0x31BF |
            0x31C0..=0x31EF |
            0x31F0..=0x31FF |
            0x3200..=0x32FF |
            0x3300..=0x33FF |
            0x3400..=0x4DBF |
            0x4E00..=0x9FFF |
            0xA000..=0xA4CF |
            0xAC00..=0xD7AF |
            0xF900..=0xFAFF |
            0xFE30..=0xFE4F |
            0xFF00..=0xFFEF |
            0x20000..=0x2A6DF |
            0x2A700..=0x2B73F |
            0x2B740..=0x2B81F |
            0x2B820..=0x2CEAF |
            0x2CEB0..=0x2EBEF
        )
    }

    for ch in txt.chars() {
        // Bidi formatting controls are not rendered; their direction was applied when
        // the paragraph was reordered, so strip them before shaping (#1448).
        if crate::bidi::is_bidi_control(ch) {
            continue;
        }

        if is_cjk_break(ch) && word_start < pool.len() {
            flush_word(
                pool,
                word_start,
                style,
                style_id,
                (line_ascent, line_descent),
                measurer,
                tokens,
            );
            word_start = pool.len();
        }
        match ch {
            '\n' if break_on_newline => {
                flush_word(
                    pool,
                    word_start,
                    style,
                    style_id,
                    (line_ascent, line_descent),
                    measurer,
                    tokens,
                );
                word_start = pool.len();
                pending_collapsible_space = false;
                tokens.push(InlineToken::ForcedBreak);
            }

            ' ' | '\t' | '\r' | '\n' => {
                flush_word(
                    pool,
                    word_start,
                    style,
                    style_id,
                    (line_ascent, line_descent),
                    measurer,
                    tokens,
                );
                word_start = pool.len();
                if collapses_spaces {
                    pending_collapsible_space = true;
                } else {
                    let mut buf = [0u8; 4];
                    let text: &str = ch.encode_utf8(&mut buf);
                    let width = shaped_width(measurer, text, style);
                    tokens.push(InlineToken::Space {
                        text: ch,
                        width,
                        style: style_id,
                        ascent: line_ascent,
                        descent: line_descent,
                        collapsible: false,
                        allow_wrap,
                    });
                }
            }
            // After a CJK character, flush the word so the next character can start
            // a new line (UAX #14 ideographic break opportunity).
            _ if is_cjk_break(ch) => {
                pool.push(ch);
                flush_word(
                    pool,
                    word_start,
                    style,
                    style_id,
                    (line_ascent, line_descent),
                    measurer,
                    tokens,
                );
                word_start = pool.len();
            }

            '\u{00AD}' => {
                if allow_wrap {
                    flush_word(
                        pool,
                        word_start,
                        style,
                        style_id,
                        (line_ascent, line_descent),
                        measurer,
                        tokens,
                    );
                    word_start = pool.len();
                    if pending_collapsible_space {
                        let width = *collapsible_space_width
                            .get_or_insert_with(|| shaped_width(measurer, " ", style));
                        push_collapsible_space(
                            style_id,
                            width,
                            line_ascent,
                            line_descent,
                            allow_wrap,
                            tokens,
                        );
                        pending_collapsible_space = false;
                    }
                    tokens.push(InlineToken::HyphenationPoint { style: style_id });
                }
            }
            _ => {
                if pending_collapsible_space {
                    let width = *collapsible_space_width
                        .get_or_insert_with(|| shaped_width(measurer, " ", style));
                    push_collapsible_space(
                        style_id,
                        width,
                        line_ascent,
                        line_descent,
                        allow_wrap,
                        tokens,
                    );
                    pending_collapsible_space = false;
                }
                pool.push(ch);

                if ch == '-' && allow_wrap {
                    flush_word(
                        pool,
                        word_start,
                        style,
                        style_id,
                        (line_ascent, line_descent),
                        measurer,
                        tokens,
                    );
                    word_start = pool.len();
                    tokens.push(InlineToken::Space {
                        text: '\0',
                        width: 0.0,
                        style: style_id,
                        ascent: line_ascent,
                        descent: line_descent,
                        collapsible: false,
                        allow_wrap: true,
                    });
                }
            }
        }
    }

    flush_word(
        pool,
        word_start,
        style,
        style_id,
        (line_ascent, line_descent),
        measurer,
        tokens,
    );
    if pending_collapsible_space {
        let width =
            *collapsible_space_width.get_or_insert_with(|| shaped_width(measurer, " ", style));
        push_collapsible_space(
            style_id,
            width,
            line_ascent,
            line_descent,
            allow_wrap,
            tokens,
        );
    }
}
