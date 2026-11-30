//! Form POST and script-navigation parity for process renderers (#2392, #1538, #1828).

use super::*;
#[cfg(feature = "window")]
use crate::worker::can_patch_same_document;
use std::sync::{Arc, Mutex};

fn request(form_post: Option<(String, Vec<u8>)>) -> IpcRenderRequest {
    IpcRenderRequest {
        generation: 1,
        input: "https://example.test/form".to_owned(),
        css_width: 320,
        css_height: 200,
        base_override: None,
        scripting: true,
        find_query: None,
        options: IpcRenderOptions::default(),
        form_post,
    }
}

fn empty_frame(generation: u64) -> crate::worker::RenderFrame {
    crate::worker::RenderFrame {
        generation,
        width: 1,
        height: 1,
        pixels: vec![0],
        png_bytes: Vec::new(),
        content_height: 1,
        capped: false,
        links: Vec::new(),
        images: Vec::new(),
        title: None,
        document_url: "https://example.test/form".to_owned(),
        scripts_executed: 0,
        script_timers_pending: 0,
        warnings: 0,
        script_errors: 0,
        forms: Vec::new(),
        document: Arc::new(megi_webview::core::Document::new()),
        find_matches: Vec::new(),
        find_rects: Vec::new(),
        location_actions: Vec::new(),
        history_actions: Vec::new(),
    }
}

#[test]
fn wire_request_carries_form_post_body() {
    // #1538/#2392: a POST in --ipc-render mode must ship the content type and body,
    // otherwise the child navigates to the action URL with no payload.
    let post = Some((
        "application/x-www-form-urlencoded".to_owned(),
        b"user=ada&remember=1".to_vec(),
    ));
    let mut buffer = Vec::new();
    write_message(&mut buffer, &request(post.clone())).expect("write request");
    let back: IpcRenderRequest = read_message(&mut &buffer[..]).expect("read request");
    assert_eq!(back.form_post, post);
}

#[test]
fn wire_response_carries_script_navigation_actions() {
    // #1828/#2392: location.* and history.* requests are produced by the child's
    // JS realm, so they have to travel back over the wire for the shell to apply them.
    let mut response = IpcRenderResponse {
        generation: 1,
        png_bytes: Vec::new(),
        content_height: 200,
        css_width: 320,
        title: None,
        document_url: "https://example.test/form".to_owned(),
        scripts_executed: 1,
        script_timers_pending: 0,
        warnings: 0,
        script_errors: 0,
        links: Vec::new(),
        images: Vec::new(),
        forms: Vec::new(),
        find_matches: Vec::new(),
        find_rects: Vec::new(),
        document_html: String::new(),
        error: None,
        sandbox_mode: "enforced".to_owned(),
        location_actions: vec![
            IpcLocationAction::Assign("https://example.test/next".to_owned()),
            IpcLocationAction::Reload,
        ],
        history_actions: vec![
            IpcHistoryAction::Push {
                state: "{}".to_owned(),
                url: Some("#frag".to_owned()),
            },
            IpcHistoryAction::Back,
        ],
    };
    let mut buffer = Vec::new();
    write_message(&mut buffer, &response).expect("write response");
    let back: IpcRenderResponse = read_message(&mut &buffer[..]).expect("read response");
    assert_eq!(back.location_actions, response.location_actions);
    assert_eq!(back.history_actions, response.history_actions);

    // The wire types convert into the exact host-side actions the shell consumes.
    let location: Vec<megi_webview::render::LocationAction> = back
        .location_actions
        .iter()
        .cloned()
        .map(Into::into)
        .collect();
    assert_eq!(
        location,
        vec![
            megi_webview::render::LocationAction::Assign("https://example.test/next".to_owned()),
            megi_webview::render::LocationAction::Reload,
        ]
    );
    let history: Vec<megi_webview::render::HistoryAction> = back
        .history_actions
        .iter()
        .cloned()
        .map(Into::into)
        .collect();
    assert_eq!(
        history,
        vec![
            megi_webview::render::HistoryAction::Push {
                state: "{}".to_owned(),
                url: Some("#frag".to_owned()),
            },
            megi_webview::render::HistoryAction::Back,
        ]
    );
    response.location_actions.clear();
}

#[test]
fn process_frame_restores_script_navigation_actions() {
    // #2392: the parent must hand the child's requests to the same
    // `apply_script_navigation` path used by in-process frames.
    let png = megi_webview::paint::Pixmap::new(1, 1).to_png();
    let response = IpcRenderResponse {
        generation: 1,
        png_bytes: png,
        content_height: 1,
        css_width: 1,
        title: None,
        document_url: "https://example.test/".to_owned(),
        scripts_executed: 1,
        script_timers_pending: 0,
        warnings: 0,
        script_errors: 0,
        links: Vec::new(),
        images: Vec::new(),
        forms: Vec::new(),
        find_matches: Vec::new(),
        find_rects: Vec::new(),
        document_html: String::new(),
        error: None,
        sandbox_mode: "enforced".to_owned(),
        location_actions: vec![IpcLocationAction::Replace(
            "https://example.test/x".to_owned(),
        )],
        history_actions: vec![IpcHistoryAction::Go(-2)],
    };
    let validated = validate_response(response, 0).expect("valid response");
    let rendered = ProcessFrame::from_response(validated)
        .to_render_frame(0)
        .expect("render frame");
    assert_eq!(
        rendered.location_actions,
        vec![megi_webview::render::LocationAction::Replace(
            "https://example.test/x".to_owned()
        )]
    );
    assert_eq!(
        rendered.history_actions,
        vec![megi_webview::render::HistoryAction::Go(-2)]
    );
}

#[test]
fn worker_stream_forwards_form_post_and_navigation_actions() {
    let post = Some(("text/plain".to_owned(), b"payload".to_vec()));
    let seen_post = Arc::new(Mutex::new(None));
    let capture = Arc::clone(&seen_post);
    let mut input = Vec::new();
    super::write_framed_envelope(
        &mut input,
        IPC_KIND_REQUEST,
        1,
        [0u8; 32],
        &request(post.clone()),
    )
    .expect("write frame");
    let mut output = Vec::new();
    run_ipc_worker_stream_with(
        &mut &input[..],
        &mut output,
        move |render_request, _options| {
            *capture.lock().expect("lock") = render_request.form_post.clone();
            let mut frame = empty_frame(render_request.generation);
            frame.location_actions = vec![megi_webview::render::LocationAction::Assign(
                "https://example.test/next".to_owned(),
            )];
            frame.history_actions = vec![megi_webview::render::HistoryAction::Forward];
            Ok(frame)
        },
    )
    .expect("worker stream");
    assert_eq!(*seen_post.lock().expect("lock"), post);

    let (_, response): (super::WireHeader, IpcRenderResponse) =
        super::read_framed_envelope(&mut &output[..])
            .expect("read frame")
            .expect("one response");
    assert_eq!(
        response.location_actions,
        vec![IpcLocationAction::Assign(
            "https://example.test/next".to_owned()
        )]
    );
    assert_eq!(response.history_actions, vec![IpcHistoryAction::Forward]);
}

#[cfg(feature = "window")]
#[test]
fn same_document_shortcut_works_with_process_renderer() {
    // #1503/#2392: back/forward with only a fragment changed must dispatch
    // hashchange/popstate even when there is no in-process worker pool.
    assert!(can_patch_same_document(true, false, true, true, true));
    assert!(can_patch_same_document(false, true, true, true, true));
    assert!(!can_patch_same_document(false, false, true, true, true));
    assert!(!can_patch_same_document(false, true, false, true, true));
    assert!(!can_patch_same_document(false, true, true, false, true));
    assert!(!can_patch_same_document(false, true, true, true, false));
}
