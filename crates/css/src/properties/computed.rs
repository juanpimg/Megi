//! `ComputedStyle` and CSS cascade computation (extracted from `properties`).

use std::collections::HashMap;

use crate::rule::Declaration;

use super::declarations::Declarations;

use super::calc::*;
use super::parse::*;
use super::values::*;

mod chunk1;
mod wide;
#[allow(unused_imports)]
pub use chunk1::ComputedStyle;
#[allow(unused_imports)]
pub(crate) use chunk1::StyleFingerprint;
#[allow(unused_imports)]
pub(crate) use chunk1::find_declaration;
mod chunk2;
mod chunk3;
mod chunk4;
mod chunk5;
mod spacing;

/// The family Chromium uses for the initial `font-family` (`font-family: initial`,
/// or a document that declares none at all).
///
/// CSS Fonts 4 §4.1 leaves the initial family to the user agent; Blink resolves it
/// through its platform *standard font family*, which on Linux is `Times New Roman`
/// (fontconfig then substitutes the metric-compatible Liberation Serif). Megi used
/// to answer `sans-serif`, so every page without an authored `font-family` — the
/// legacy Hacker News snapshot, plain HTML documents, 68k.news — was painted in the
/// wrong font class, ~3–5 % wider than Chrome, and the visual-parity floor for those
/// pages sat well above the antialiasing limit (#live-parity, HN MAE gate).
pub(crate) const INITIAL_FONT_FAMILY: &str = "Times New Roman";
