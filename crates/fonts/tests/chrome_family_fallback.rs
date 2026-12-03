//! Linux family-fallback parity with Blink.
//!
//! Blink does not hand every missing named family to fontconfig: it accepts only
//! the metric-compatible MS-core aliases (Arial, Helvetica, Times New Roman,
//! Courier, Courier New) and otherwise uses its `standard_font_family` ("Times
//! New Roman"), substituted by Liberation Serif. The legacy Megi table added
//! fontconfig's generic fallback instead, which made `font-family: Verdana`
//! ~15 % wider than Chrome on a system where `fc-match Verdana` answers
//! Noto Sans. Reference widths were measured in headless Chrome at 10pt,
//! 1024x768, device scale 1, with the same string as [`SAMPLE`].
//!
//! CSS Fonts 4 §3.1 (generic families), CSS Fonts 3 §5.2 (UA default font).

#![cfg(target_os = "linux")]

use megi_fonts::db::{
    ensure_chrome_default_fallback, ensure_generic_fallback, parse_font_families,
};
use megi_fonts::{FontDatabase, FontStyle};

const SAMPLE: &str = "Amazon Ergo: A fast, cost-effective open-weights model";
const SIZE_PX: f32 = 13.333_333;
const CHROME_VERDANA_PX: f32 = 302.66;
const CHROME_VERDANA_SANS_PX: f32 = 329.44;
const WIDTH_TOLERANCE_PX: f32 = 3.0;

fn fc_match_family(name: &str) -> String {
    let output = std::process::Command::new("fc-match")
        .args(["-f", "%{family}", name])
        .output()
        .expect("fc-match must be available on Linux");
    assert!(output.status.success(), "fc-match {name} failed");
    let family = String::from_utf8(output.stdout).expect("UTF-8 fontconfig family");
    family.split(',').next().unwrap_or("").trim().to_owned()
}

fn resolve(families: &[String]) -> (String, f32) {
    let database = FontDatabase::from_system();
    let refs: Vec<&str> = families.iter().map(String::as_str).collect();
    let font = database
        .font(&refs, 400, FontStyle::Normal, fontdb::Stretch::Normal)
        .expect("a system face must resolve");
    let width = database
        .shape(&refs, 400, FontStyle::Normal, SIZE_PX, SAMPLE)
        .expect("text must shape")
        .width;
    (font.family_name().to_owned(), width)
}

#[test]
fn missing_verdana_uses_the_blink_standard_face() {
    let mut families = parse_font_families("Verdana");
    ensure_chrome_default_fallback(&mut families);
    ensure_generic_fallback(&mut families);

    let (family, width) = resolve(&families);
    let expected = fc_match_family("Times New Roman");

    assert_eq!(
        family, expected,
        "Chrome rejects fontconfig's generic match"
    );
    assert!(
        (width - CHROME_VERDANA_PX).abs() <= WIDTH_TOLERANCE_PX,
        "Chrome measured {CHROME_VERDANA_PX}px at 10pt, Megi measured {width:.2}px \
         with {family}; families = {families:?}"
    );
}

#[test]
fn an_author_generic_fallback_still_beats_the_standard_face() {
    let mut families = parse_font_families("Verdana, sans-serif");
    ensure_chrome_default_fallback(&mut families);
    ensure_generic_fallback(&mut families);

    let (family, width) = resolve(&families);
    let expected = fc_match_family("Arial");

    assert_eq!(
        family, expected,
        "an explicit generic must win over the UA default"
    );
    assert!(
        (width - CHROME_VERDANA_SANS_PX).abs() <= WIDTH_TOLERANCE_PX,
        "Chrome measured {CHROME_VERDANA_SANS_PX}px at 10pt, Megi measured {width:.2}px \
         with {family}; families = {families:?}"
    );
}
