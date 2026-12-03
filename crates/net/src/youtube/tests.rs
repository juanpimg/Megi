//! Offline tests: parsing, format selection and cipher degradation.

use super::*;

// tests.rs lives in crates/net/src/youtube/, so ../../../../ reaches the workspace root.
const FIXTURE: &str = include_str!("../../../../tests/fixtures/net/youtube/player_response.json");

struct FakeEvaluator;

impl YtScriptEvaluator for FakeEvaluator {
    fn evaluate(&self, op: &str, input: &str) -> Result<String, String> {
        let reversed: String = input.chars().rev().collect();
        Ok(format!("{op}-{reversed}"))
    }
}

#[test]
fn parse_video_id_accepts_bare_and_urls() {
    assert_eq!(parse_video_id("dQw4w9WgXcQ").unwrap(), "dQw4w9WgXcQ");
    assert_eq!(
        parse_video_id("https://youtu.be/dQw4w9WgXcQ?t=3").unwrap(),
        "dQw4w9WgXcQ"
    );
    assert_eq!(
        parse_video_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ").unwrap(),
        "dQw4w9WgXcQ"
    );
    assert_eq!(
        parse_video_id("https://www.youtube.com/embed/dQw4w9WgXcQ").unwrap(),
        "dQw4w9WgXcQ"
    );
}

#[test]
fn parse_video_id_rejects_invalid() {
    assert!(matches!(
        parse_video_id(""),
        Err(YoutubeError::InvalidVideoId(_))
    ));
    assert!(matches!(
        parse_video_id("too-short"),
        Err(YoutubeError::InvalidVideoId(_))
    ));
    assert!(matches!(
        parse_video_id("https://example.com/watch?v=bad"),
        Err(YoutubeError::InvalidVideoId(_))
    ));
}

#[test]
fn fixture_parses_expected_formats() {
    let response = parse_player_response(FIXTURE).unwrap();
    assert_eq!(response.status(), "OK");
    assert_eq!(response.video_details().video_id, "dQw4w9WgXcQ");
    assert_eq!(response.video_details().length_seconds, 213);
    assert!(response.progressive_formats().iter().any(|f| f.itag == 18));
    assert!(response.adaptive_formats().iter().any(|f| f.itag == 247));
    assert!(response.adaptive_formats().iter().any(|f| f.itag == 251));
}

#[test]
fn select_formats_respects_max_height_and_returns_pair() {
    let response = parse_player_response(FIXTURE).unwrap();
    let chosen = response
        .select_formats(&FormatPreference::new(720))
        .unwrap();
    assert_eq!(chosen.len(), 2);
    assert_eq!(chosen[0].itag, 247);
    assert!(chosen[0].is_video());
    assert_eq!(chosen[1].itag, 251);
    assert!(chosen[1].is_audio_only());
    let low = response
        .select_formats(&FormatPreference::new(360))
        .unwrap();
    assert!(low.iter().all(|f| f.height.unwrap_or(0) <= 360));
    assert!(!low.iter().any(|f| f.itag == 247));
}

#[test]
fn byte_range_spec_converts_to_dash_span() {
    let response = parse_player_response(FIXTURE).unwrap();
    let format = response
        .adaptive_formats()
        .iter()
        .find(|f| f.itag == 247)
        .unwrap();
    assert_eq!(format.init_range.as_ref().unwrap().span().start, 0);
    assert_eq!(format.index_range.as_ref().unwrap().span().end, 860);
}

#[test]
fn cipher_without_evaluator_is_typed_error() {
    let response = parse_player_response(FIXTURE).unwrap();
    let format = response
        .progressive_formats()
        .iter()
        .find(|f| f.itag == 18)
        .unwrap();
    assert!(matches!(
        format.resolved_url_with(None),
        Err(YoutubeError::MissingDecrypter)
    ));
}

#[test]
fn cipher_with_evaluator_yields_sig_url() {
    let response = parse_player_response(FIXTURE).unwrap();
    let format = response
        .progressive_formats()
        .iter()
        .find(|f| f.itag == 18)
        .unwrap();
    let url = format.resolved_url_with(Some(&FakeEvaluator)).unwrap();
    assert!(url.contains("&sig="), "{url}");
    assert!(url.contains("n=transform_n-"), "{url}"); // n param transformed
}

#[test]
fn unplayable_status_maps_to_error() {
    let json = r#"{"playabilityStatus":{"status":"LOGIN_REQUIRED","reason":"Sign in"},"videoDetails":{},"streamingData":{}}"#;
    let response = parse_player_response(json).unwrap();
    assert!(matches!(
        response.select_formats(&FormatPreference::default()),
        Err(YoutubeError::Unplayable { .. })
    ));
}

#[test]
fn extractor_reads_var_assignment() {
    let html = format!("var ytInitialPlayerResponse = {FIXTURE};</script>");
    let response = extract_player_response_from_html(&html).unwrap();
    assert_eq!(response.status(), "OK");
    assert!(matches!(
        extract_player_response_from_html("no player here"),
        Err(YoutubeError::MissingPlayerResponse)
    ));
}
