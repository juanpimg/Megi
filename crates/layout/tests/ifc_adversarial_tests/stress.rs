use super::common::*;

#[test]
fn test_adversarial_massive_single_word_unbreakable() {
    let massive_word = "A".repeat(10_000);
    let mut p_style = make_block_style(Length::Px(100.0), Length::Auto);
    p_style.font_family = "monospace".to_string();
    p_style.font_size = 10.0;
    p_style.line_height = Some(20.0);

    let (doc, styles) = setup_simple_doc(&massive_word, p_style);
    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
    let tree = layout_document(&doc, &styles, viewport).expect("layout should succeed");

    let p_box = &tree.children[0].children[0];

    assert_eq!(
        p_box.children.len(),
        1,
        "Unbreakable word must occupy 1 line box and overflow"
    );
    assert_eq!(p_box.dimensions.content.height, 20.0);
    let line_box = &p_box.children[0];
    let text_box = &line_box.children[0];

    assert_eq!(text_box.dimensions.content.width, 60_000.0);
}

#[test]
fn test_adversarial_massive_document_5000_words() {
    let words: Vec<String> = (0..5_000).map(|i| format!("w{}", i)).collect();
    let text = words.join(" ");

    let mut p_style = make_block_style(Length::Px(100.0), Length::Auto);
    p_style.font_family = "monospace".to_string();
    p_style.font_size = 10.0;
    p_style.line_height = Some(15.0);

    let (doc, styles) = setup_simple_doc(&text, p_style);
    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
    let tree = layout_document(&doc, &styles, viewport).expect("layout should succeed");

    let p_box = &tree.children[0].children[0];
    assert!(p_box.children.len() > 100, "Should generate many lines");
}

#[test]
fn test_adversarial_massive_hyphenated_document_linear_scaling() {
    let segment = "hyphen-test-case-auto ";
    let massive_text = segment.repeat(500);

    let mut p_style = make_block_style(Length::Px(60.0), Length::Auto);
    p_style.font_family = "monospace".to_string();
    p_style.font_size = 10.0;
    p_style.line_height = Some(15.0);

    let (doc, styles) = setup_simple_doc(&massive_text, p_style);
    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
    let tree = layout_document(&doc, &styles, viewport).expect("layout should succeed");

    let p_box = &tree.children[0].children[0];
    assert!(
        p_box.children.len() > 1000,
        "Hyphens must generate abundant wrap points"
    );
}

#[test]
fn test_adversarial_consecutive_hyphen_train_wrapping() {
    let text = "-".repeat(50);
    let mut p_style = make_block_style(Length::Px(12.0), Length::Auto);
    p_style.font_family = "monospace".to_string();
    p_style.font_size = 10.0;
    p_style.line_height = Some(20.0);

    let (doc, styles) = setup_simple_doc(&text, p_style);
    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
    let tree = layout_document(&doc, &styles, viewport).expect("layout should succeed");
    let p_box = &tree.children[0].children[0];

    assert_eq!(
        p_box.children.len(),
        25,
        "50 hyphens in 12px container should wrap into 25 lines of 2 hyphens each"
    );
    assert_eq!(p_box.dimensions.content.height, 500.0);
}

#[test]
fn test_adversarial_massive_document_20000_words_linear_time() {
    let words: Vec<String> = (0..20_000).map(|i| format!("token{}", i)).collect();
    let text = words.join(" ");

    let mut p_style = make_block_style(Length::Px(100.0), Length::Auto);
    p_style.font_family = "monospace".to_string();
    p_style.font_size = 10.0;
    p_style.line_height = Some(15.0);

    let (doc, styles) = setup_simple_doc(&text, p_style);
    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
    let tree = layout_document(&doc, &styles, viewport).expect("layout should succeed");

    let p_box = &tree.children[0].children[0];
    assert!(
        p_box.children.len() > 1000,
        "Should generate thousands of lines"
    );
}

#[test]
fn test_adversarial_single_word_50000_chars_unbreakable() {
    let massive_word = "Z".repeat(50_000);
    let mut p_style = make_block_style(Length::Px(100.0), Length::Auto);
    p_style.font_family = "monospace".to_string();
    p_style.font_size = 10.0;
    p_style.line_height = Some(20.0);

    let (doc, styles) = setup_simple_doc(&massive_word, p_style);
    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
    let tree = layout_document(&doc, &styles, viewport).expect("layout should succeed");

    let p_box = &tree.children[0].children[0];
    assert_eq!(
        p_box.children.len(),
        1,
        "Unbreakable word must occupy 1 line box"
    );
    let line_box = &p_box.children[0];
    let text_box = &line_box.children[0];

    assert_eq!(text_box.dimensions.content.width, 300_000.0);
}

#[test]
fn test_adversarial_long_leading_soft_hyphen_run_terminates() {
    let text = "\u{00AD}".repeat(100_000);
    let mut p_style = make_block_style(Length::Px(400.0), Length::Auto);
    p_style.font_family = "monospace".to_string();
    p_style.font_size = 10.0;
    let (doc, styles) = setup_simple_doc(&text, p_style);
    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
    let tree = layout_document(&doc, &styles, viewport).expect("layout should succeed");
    let p_box = &tree.children[0].children[0];

    assert!(
        p_box
            .children
            .iter()
            .all(|line| line.box_type == BoxType::LineBox)
    );
}

#[test]
fn test_adversarial_long_trailing_space_hyphen_runs_terminate() {
    let text = format!("word{}", ("\u{00AD}".repeat(100) + " ").repeat(5_000));
    let mut p_style = make_block_style(Length::Px(400.0), Length::Auto);
    p_style.font_family = "monospace".to_string();
    p_style.font_size = 10.0;
    let (doc, styles) = setup_simple_doc(&text, p_style);
    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
    let tree = layout_document(&doc, &styles, viewport).expect("layout should succeed");
    let p_box = &tree.children[0].children[0];
    assert_eq!(
        p_box.children.len(),
        1,
        "the trailing run stays on one line"
    );
}
