//! `Length::parse` rejects non-finite numbers.
//!
//! `"1e400"` parses as `f32::INFINITY` in Rust; accepting it as a length poisoned
//! percentage resolution (`0 * inf / 100 = NaN`) and layout math. A number outside the
//! allowed range makes the declaration invalid (CSS Values 3 §4.1), so callers must see
//! `None` and fall back to the initial/inherited value.

use megi_css::Length;

#[test]
fn non_finite_numbers_are_invalid_lengths() {
    for value in [
        "1e400px", "infpx", "NaNpx", "-1e400%", "1e400em", "1e400rem",
    ] {
        assert_eq!(Length::parse(value, 16.0, 16.0), None, "{value}");
    }
}

#[test]
fn finite_scientific_notation_and_percentages_still_parse() {
    assert_eq!(Length::parse("1e3px", 16.0, 16.0), Some(Length::Px(1000.0)));
    assert_eq!(
        Length::parse("12.5%", 16.0, 16.0),
        Some(Length::Percent(12.5))
    );
    assert_eq!(
        Length::parse("-1e3px", 16.0, 16.0),
        Some(Length::Px(-1000.0))
    );
    assert_eq!(Length::parse("auto", 16.0, 16.0), Some(Length::Auto));
}

#[test]
fn standalone_viewport_units_resolve_against_viewport() {
    // CSS Values 4 §5.1.2: vw/vh are <length> units usable standalone, not only in calc().
    // #1927: width:50vw must resolve against the viewport width, not fall back to auto.
    megi_css::with_calc_viewport(1024.0, 768.0, || {
        assert_eq!(Length::parse("50vw", 16.0, 16.0), Some(Length::Px(512.0)));
        assert_eq!(Length::parse("25vh", 16.0, 16.0), Some(Length::Px(192.0)));
    });
    megi_css::with_calc_viewport(1000.0, 500.0, || {
        assert_eq!(Length::parse("10vw", 16.0, 16.0), Some(Length::Px(100.0)));
        assert_eq!(Length::parse("50vh", 16.0, 16.0), Some(Length::Px(250.0)));
    });
}

// #2325: CSS Values 4 §5.1–§5.2 lists the full absolute and relative unit set;
// accepting only px/em/rem/pt/vw/vh silently dropped normal declarations.
#[test]
fn absolute_units_convert_to_px() {
    let cases = [
        ("1in", 96.0),
        ("1pc", 16.0),
        ("2.54cm", 96.0),
        ("25.4mm", 96.0),
        ("1q", 96.0 / 101.6),
    ];
    for (value, expected) in cases {
        match Length::parse(value, 16.0, 16.0) {
            Some(Length::Px(px)) => {
                assert!((px - expected).abs() < 0.01, "{value}: {px} != {expected}")
            }
            other => panic!("{value} -> {other:?}"),
        }
    }
}

#[test]
fn font_relative_units_resolve_against_font_metrics() {
    assert_eq!(Length::parse("2em", 20.0, 16.0), Some(Length::Px(40.0)));
    assert_eq!(Length::parse("2rem", 20.0, 16.0), Some(Length::Px(32.0)));
    // ch/ex/cap/ic/lh are approximations of real font metrics in the headless engine.
    assert_eq!(Length::parse("2ch", 20.0, 16.0), Some(Length::Px(20.0)));
    assert_eq!(Length::parse("2ex", 20.0, 16.0), Some(Length::Px(20.0)));
    assert_eq!(Length::parse("1cap", 20.0, 16.0), Some(Length::Px(14.0)));
    assert_eq!(Length::parse("1ic", 20.0, 16.0), Some(Length::Px(20.0)));
    assert_eq!(Length::parse("1lh", 20.0, 16.0), Some(Length::Px(24.0)));
    assert_eq!(Length::parse("1rlh", 20.0, 16.0), Some(Length::Px(19.2)));
}

#[test]
fn viewport_relative_units_resolve_against_viewport() {
    megi_css::with_calc_viewport(1000.0, 500.0, || {
        assert_eq!(Length::parse("10vmin", 16.0, 16.0), Some(Length::Px(50.0)));
        assert_eq!(Length::parse("10vmax", 16.0, 16.0), Some(Length::Px(100.0)));
        // Dynamic/small/large viewports share the static viewport in headless layout.
        assert_eq!(Length::parse("10dvh", 16.0, 16.0), Some(Length::Px(50.0)));
        assert_eq!(Length::parse("10svh", 16.0, 16.0), Some(Length::Px(50.0)));
        assert_eq!(Length::parse("10lvh", 16.0, 16.0), Some(Length::Px(50.0)));
        assert_eq!(Length::parse("10dvw", 16.0, 16.0), Some(Length::Px(100.0)));
    });
}

#[test]
fn calc_accepts_the_same_units() {
    megi_css::with_calc_viewport(1000.0, 500.0, || {
        let in_px = megi_css::Length::parse("calc(1in + 2cm + 10vmin)", 16.0, 16.0);
        match in_px {
            Some(Length::Px(px)) => assert!((px - (96.0 + 75.59055 + 50.0)).abs() < 0.05, "{px}"),
            other => panic!("calc units: {other:?}"),
        }
    });
}
