//! `Intl.Segmenter` — ECMA-402 §18 (Unicode locale-aware segmentation).
//!
//! GitHub's landing-pages bundle builds one at module scope
//! (`"u" > typeof Intl ? new Intl.Segmenter : 0`); Boa 0.22 ships no ICU segmenter, so the
//! missing constructor rejects the whole module graph with
//! `TypeError: not a constructor` and the page stays blank. The gap API provides the
//! deterministic, locale-independent fallback the prelude already uses for other
//! missing platform pieces.

#![cfg(all(feature = "js", feature = "boa-tests"))]

use megi_js::runtime::JsRuntime;

fn eval(runtime: &mut JsRuntime, source: &str) -> String {
    runtime
        .eval(source, "intl_segmenter.js")
        .unwrap_or_else(|error| panic!("{source}: {error}"))
}

#[test]
fn segmenter_is_a_constructor() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(eval(&mut runtime, "typeof Intl.Segmenter"), "function");
    assert_eq!(
        eval(
            &mut runtime,
            "String(new Intl.Segmenter() instanceof Intl.Segmenter)"
        ),
        "true"
    );
}

#[test]
fn segmenter_splits_graphemes_by_code_point() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(
        eval(
            &mut runtime,
            "Array.from(new Intl.Segmenter().segment('a\\u{1F44B}b'), (s) => s.segment).join('|')"
        ),
        "a|👋|b"
    );
    assert_eq!(
        eval(
            &mut runtime,
            "Array.from(new Intl.Segmenter('en').segment('ab'), (s) => s.index).join(',')"
        ),
        "0,1"
    );
}

#[test]
fn segmenter_reports_word_like_segments() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(
        eval(
            &mut runtime,
            "Array.from(new Intl.Segmenter('en', { granularity: 'word' }).segment('hi there!'), \
             (s) => (s.isWordLike ? s.segment : '')).join('')"
        ),
        "hithere"
    );
    assert_eq!(
        eval(
            &mut runtime,
            "Array.from(new Intl.Segmenter('en', { granularity: 'sentence' }).segment('One. Two!'), \
             (s) => s.segment).length"
        ),
        "2"
    );
}

#[test]
fn segments_of_reconstruct_the_input() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(
        eval(
            &mut runtime,
            "const it = new Intl.Segmenter('en', { granularity: 'word' }).segment('a b'); \
             Array.from(it, (s) => s.segment).join('')"
        ),
        "a b"
    );
    assert_eq!(
        eval(
            &mut runtime,
            "const it2 = new Intl.Segmenter().segment('abc'); String(it2.containing(2).segment)"
        ),
        "c"
    );
}
