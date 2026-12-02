//! TDD tests for DASH MPD parsing and ABR representation selection (YouTube plan Task 7).

use megi_net::dash::{DashError, DashManifest};

const SAMPLE_MPD: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<MPD type="static" mediaPresentationDuration="PT4.0S">
  <Period>
    <AdaptationSet mimeType="video/webm">
      <Representation id="244" bandwidth="800000" width="854" height="480" codecs="vp9">
        <BaseURL>https://cdn.example.test/v480/</BaseURL>
        <SegmentList timescale="1000" duration="2000">
          <Initialization sourceURL="init.webm"/>
          <SegmentURL media="seg1.webm"/>
          <SegmentURL media="seg2.webm"/>
        </SegmentList>
      </Representation>
      <Representation id="248" bandwidth="4500000" width="1920" height="1080" codecs="vp9">
        <BaseURL>https://cdn.example.test/v1080/</BaseURL>
        <SegmentList timescale="1000" duration="2000">
          <Initialization sourceURL="init.webm"/>
          <SegmentURL media="seg1.webm"/>
          <SegmentURL media="seg2.webm"/>
        </SegmentList>
      </Representation>
    </AdaptationSet>
  </Period>
</MPD>"#;

#[test]
fn parse_mpd_selects_fitting_representation_and_builds_segment_urls() {
    let manifest = DashManifest::parse(SAMPLE_MPD).expect("valid MPD");
    assert_eq!(manifest.representations().len(), 2);

    // 2 Mbps + 1280x720 cap must choose 480p (800 kbps), not 1080p (4.5 Mbps).
    let rep = manifest
        .select_for(2_000_000, 1280, 720)
        .expect("matching representation");
    assert_eq!(rep.id, "244");
    assert_eq!(rep.width, 854);
    assert_eq!(rep.height, 480);

    let urls = manifest.segment_urls(rep, None);
    assert_eq!(
        urls,
        vec![
            "https://cdn.example.test/v480/init.webm",
            "https://cdn.example.test/v480/seg1.webm",
            "https://cdn.example.test/v480/seg2.webm",
        ]
    );

    // Selecting high bandwidth + 1080p cap promotes to 1080p.
    let hd = manifest.select_for(10_000_000, 1920, 1080).expect("hd rep");
    assert_eq!(hd.id, "248");

    // Time range slice filters only matching segment.
    let sub = manifest.segment_urls(rep, Some((2.0, 4.0)));
    assert_eq!(
        sub,
        vec![
            "https://cdn.example.test/v480/init.webm",
            "https://cdn.example.test/v480/seg2.webm",
        ]
    );

    assert_eq!(DashManifest::parse("").unwrap_err(), DashError::EmptyInput);
    assert!(DashManifest::parse("<html>not mpd</html>").is_err());
}

#[test]
fn parse_segment_base_with_byte_ranges() {
    let mpd = r#"<MPD><Period><AdaptationSet mimeType="video/mp4">
      <Representation id="137" bandwidth="1500000" width="1280" height="720" codecs="avc1.64001f">
        <BaseURL>https://cdn.example.test/720.mp4</BaseURL>
        <SegmentBase indexRange="700-999">
          <Initialization range="0-699"/>
        </SegmentBase>
      </Representation>
    </AdaptationSet></Period></MPD>"#;
    let m = DashManifest::parse(mpd).expect("segment base mpd");
    let r = m.select_for(2_000_000, 1920, 1080).expect("rep");
    let reqs = m.segment_requests(r, None);
    assert_eq!(reqs.len(), 2);
    assert_eq!(reqs[0].url, "https://cdn.example.test/720.mp4");
    assert_eq!(reqs[0].range.map(|b| (b.start, b.end)), Some((0, 699)));
    assert_eq!(reqs[1].range.map(|b| (b.start, b.end)), Some((700, 999)));
}
