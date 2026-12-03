//! Real-site fixtures through the full render pipeline.
//!
//! The rows are deterministic, offline and use the same `render_url` entry point as
//! the shell, so the audit runner can compare them with the live measurements
//! without trusting a different code path.

use super::*;

/// Fixture files captured from the real sites, relative to the workspace root.
const FIXTURES: [(&str, &str); 3] = [
    ("hn", "tests/fixtures/real-sites/hn.html"),
    ("rust", "tests/fixtures/real-sites/rust.html"),
    ("wikipedia", "tests/fixtures/real-sites/wikipedia.html"),
];

pub(super) fn register_real_sites(suite: &mut Suite) {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let viewport = megi_render::Viewport::new(1280, 800).expect("1280x800 viewport");
    for (site, relative) in FIXTURES {
        let path = root.join(relative);
        let name = match site {
            "hn" => "real-site/hn",
            "rust" => "real-site/rust",
            "wikipedia" => "real-site/wikipedia",
            _ => continue,
        };
        if !path.exists() {
            suite.skip(name, format!("missing fixture {}", path.display()));
            continue;
        }
        let url = format!("file://{}", path.display());
        let bytes = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
        suite.add(
            BenchEntry::new(
                name,
                "real-site",
                format!(
                    "{site}: {} KiB, 1280x800, offline, full render_url pipeline",
                    bytes / 1024
                ),
                move || {
                    let options = megi_render::RenderOptions {
                        viewport,
                        no_network: true,
                        encode_png: false,
                        ..megi_render::RenderOptions::default()
                    };
                    black_box(
                        megi_render::render_url(&url, &options)
                            .expect("real-site fixture must render"),
                    );
                },
            )
            .heavy(),
        );
    }
}
