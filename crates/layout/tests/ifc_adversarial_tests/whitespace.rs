use super::common::*;

#[test]
fn test_adversarial_pathological_whitespace_normal_collapsing() {
    let pathological_text = "   \t\r\n   Alpha     \t\t\t\n\r   Beta   \n\r\t   Gamma   \t\n\r   ";

    let mut p_style = make_block_style(Length::Px(400.0), Length::Auto);
    p_style.font_family = "monospace".to_string();
    p_style.font_size = 10.0;
    p_style.line_height = Some(20.0);
    p_style.white_space = WhiteSpace::Normal;

    let (doc, styles) = setup_simple_doc(pathological_text, p_style);
    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
    let tree = layout_document(&doc, &styles, viewport).expect("layout should succeed");

    let p_box = &tree.children[0].children[0];
    assert_eq!(p_box.children.len(), 1, "Should collapse into single line");

    let line_box = &p_box.children[0];
    assert_eq!(line_box.children.len(), 1, "Text should be coalesced");

    let text_box = &line_box.children[0];
    if let BoxType::TextNode(ref txt) = text_box.box_type {
        assert_eq!(txt, "Alpha Beta Gamma");
    } else {
        panic!("Expected TextNode");
    }
    assert_eq!(text_box.dimensions.content.width, 96.0);
}

#[test]
fn test_adversarial_pure_whitespace_inputs() {
    for ws_mode in [WhiteSpace::Normal, WhiteSpace::Nowrap, WhiteSpace::PreLine] {
        let ws_only = "   \t\t\r\n   \n\r\t   ";
        let mut p_style = make_block_style(Length::Px(400.0), Length::Auto);
        p_style.font_size = 16.0;
        p_style.line_height = Some(24.0);
        p_style.white_space = ws_mode;

        let (doc, styles) = setup_simple_doc(ws_only, p_style);
        let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
        let tree = layout_document(&doc, &styles, viewport).expect("layout should succeed");
        let p_box = &tree.children[0].children[0];

        if ws_mode == WhiteSpace::PreLine {
            assert!(
                p_box.dimensions.content.height > 0.0,
                "PreLine should preserve forced breaks"
            );
        } else {
            assert_eq!(
                p_box.children.len(),
                0,
                "Pure whitespace under {:?} should produce 0 lines",
                ws_mode
            );
            assert_eq!(
                p_box.dimensions.content.height, 0.0,
                "Pure whitespace under {:?} should have 0 height",
                ws_mode
            );
        }
    }
}

#[test]
fn test_adversarial_pre_consecutive_newlines_and_spaces() {
    let pre_text = "Line 1\n\n\n   Indented Line 4   ";
    let mut p_style = make_block_style(Length::Px(400.0), Length::Auto);
    p_style.font_family = "monospace".to_string();
    p_style.font_size = 10.0;
    p_style.line_height = Some(20.0);
    p_style.white_space = WhiteSpace::Pre;

    let (doc, styles) = setup_simple_doc(pre_text, p_style);
    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
    let tree = layout_document(&doc, &styles, viewport).expect("layout should succeed");
    let p_box = &tree.children[0].children[0];

    assert_eq!(
        p_box.children.len(),
        4,
        "Pre should produce exactly 4 line boxes"
    );
    assert_eq!(
        p_box.dimensions.content.height, 80.0,
        "4 lines * 20px = 80px"
    );

    assert_eq!(p_box.children[1].dimensions.content.height, 20.0);
    assert_eq!(p_box.children[2].dimensions.content.height, 20.0);
}

#[test]
fn test_adversarial_pre_wrap_space_preservation_and_soft_wrap() {
    let pre_wrap_text = "One     Two     Three";
    let mut p_style = make_block_style(Length::Px(100.0), Length::Auto);
    p_style.font_family = "monospace".to_string();
    p_style.font_size = 10.0;
    p_style.line_height = Some(20.0);
    p_style.white_space = WhiteSpace::PreWrap;

    let (doc, styles) = setup_simple_doc(pre_wrap_text, p_style);
    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
    let tree = layout_document(&doc, &styles, viewport).expect("layout should succeed");
    let p_box = &tree.children[0].children[0];

    assert!(p_box.children.len() >= 2, "Must wrap across multiple lines");
}
