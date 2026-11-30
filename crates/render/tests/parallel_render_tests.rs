//! TDD & byte-identical E2E parity tests for `ExecutionProfile::Performance` (M8).

use std::fmt::Write as _;

use megi_render::{ExecutionProfile, RenderOptions, Viewport, render_url};

fn html_data_url(html: &str) -> String {
    format!("data:text/html,{}", url_encode_minimal(html))
}

fn url_encode_minimal(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'#' => out.push_str("%23"),
            b'%' => out.push_str("%25"),
            b'\n' => out.push_str("%0A"),
            _ => out.push(byte as char),
        }
    }
    out
}

#[test]
fn performance_profile_renders_byte_identical_png_for_rich_document() {
    let mut sections = String::new();
    for i in 0..48usize {
        let _ = write!(
            sections,
            "<section class=\"card\" style=\"border-color:#cbd5e1\">\
             <h2>Card {i}</h2><p>Paragraph with <b>bold</b> and <a href=\"/p/{i}\">link</a>.</p>\
             </section>"
        );
    }
    let html = format!(
        "<!doctype html><html><head><style>\
         body {{ margin: 0; font-family: sans-serif; background: #ffffff; }}\
         #app {{ width: calc(50vw + 300px); margin: 8px auto; }}\
         .card {{ padding: 6px; margin-bottom: 6px; border: 1px solid #94a3b8; background: #f8fafc; }}\
         a:hover {{ color: #dc2626; }}\
         </style></head><body><div id=\"app\">{sections}</div></body></html>"
    );
    let url = html_data_url(&html);
    let viewport = Viewport::new(800, 900).expect("viewport");

    let det = render_url(
        &url,
        &RenderOptions {
            viewport,
            no_network: true,
            execution_profile: ExecutionProfile::Deterministic,
            ..RenderOptions::default()
        },
    )
    .expect("deterministic render");

    let perf = render_url(
        &url,
        &RenderOptions {
            viewport,
            no_network: true,
            execution_profile: ExecutionProfile::Performance,
            parallel_threads: Some(4),
            ..RenderOptions::default()
        },
    )
    .expect("performance render");

    assert_eq!(
        det.png, perf.png,
        "Performance profile PNG must be byte-identical to Deterministic profile"
    );
}

#[test]
fn performance_profile_matches_deterministic_with_effects_and_scripts() {
    let mut cards = String::new();
    for i in 0..32usize {
        let _ = write!(cards, "<div class=\"fx\"><span>Box {i}</span></div>");
    }
    let html = format!(
        "<!doctype html><html><head><style>\
         body {{ margin: 0; background: #e2e8f0; font-family: sans-serif; }}\
         .fx {{ margin: 8px; padding: 8px; border-radius: 6px; background: #ffffff; \
                box-shadow: 2px 3px 6px rgba(0,0,0,0.2); opacity: 0.95; }}\
         .frost {{ position: relative; margin: 12px; padding: 12px; backdrop-filter: blur(4px); }}\
         </style></head><body><div id=\"wrap\">{cards}<div class=\"frost\" id=\"target\">INIT</div></div>\
         <script>document.getElementById('target').textContent = 'SCRIPTED';</script>\
         </body></html>"
    );
    let url = html_data_url(&html);
    let viewport = Viewport::new(640, 480).expect("viewport");

    let det = render_url(
        &url,
        &RenderOptions {
            viewport,
            no_network: true,
            execution_profile: ExecutionProfile::Deterministic,
            ..RenderOptions::default()
        },
    )
    .expect("det render");

    let perf = render_url(
        &url,
        &RenderOptions {
            viewport,
            no_network: true,
            execution_profile: ExecutionProfile::Performance,
            ..RenderOptions::default()
        },
    )
    .expect("perf render");

    assert_eq!(
        det.png, perf.png,
        "effects+script PNG must be byte-identical"
    );
}
