//! Download fetching from the shell's point of view.

use megi_webview::download;
use megi_webview::net::Url;
use megi_webview::render::RenderOptions;

/// Names a download after the last path segment, sanitised.
#[test]
fn suggested_name_uses_the_last_path_segment() {
    let url = Url::parse("https://example.com/files/informe%20final.pdf").expect("url");
    assert_eq!(download::suggested_name(&url), "informe-final.pdf");
}

#[test]
fn suggested_name_falls_back_to_descarga() {
    let url = Url::parse("https://example.com/").expect("url");
    assert_eq!(download::suggested_name(&url), "descarga");
}

#[test]
fn suggested_name_strips_leading_dots() {
    let url = Url::parse("https://example.com/..hidden").expect("url");
    assert_eq!(download::suggested_name(&url), "hidden");
}

#[test]
fn data_urls_are_rejected() {
    let url = Url::parse("data:text/plain,hola").expect("url");
    let error =
        download::fetch(&url, &RenderOptions::default()).expect_err("data: is not a download");
    assert!(error.contains("no se puede descargar"), "got {error}");
}

#[test]
fn file_urls_are_fetched_from_disk() {
    let dir = std::env::temp_dir().join(format!("megi-download-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let path = dir.join("nota.txt");
    std::fs::write(&path, b"hola").expect("write");
    let url = Url::parse(&format!("file://{}", path.display())).expect("url");

    let saved = download::fetch(&url, &RenderOptions::default()).expect("file download");

    assert_eq!(saved.bytes, b"hola");
    assert_eq!(saved.name, "nota.txt");
    let _ = std::fs::remove_dir_all(&dir);
}
