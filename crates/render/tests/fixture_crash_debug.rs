use megi_render::{RenderOptions, Viewport, render_url};
use std::thread;

#[test]
fn debug_fixture_crash() {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("tests/fixtures/render");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.path().extension().is_some_and(|x| x == "html"))
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    for name in &names {
        let url = format!("file://{}", dir.join(name).display());
        let handle = thread::Builder::new()
            .stack_size(64 * 1024 * 1024)
            .spawn(move || {
                let _ = render_url(
                    &url,
                    &RenderOptions {
                        viewport: Viewport::new(320, 240).expect("viewport"),
                        ..RenderOptions::default()
                    },
                );
            });
        match handle {
            Ok(h) => {
                if h.join().is_err() {
                    println!("CRASHED: {name}");
                }
            }
            Err(e) => println!("SPAWN_ERR {name}: {e}"),
        }
    }
    println!("DONE");
}
