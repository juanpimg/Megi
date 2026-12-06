#![cfg(all(not(feature = "js"), feature = "native-vm"))]

use std::sync::{Arc, Mutex};

use megi_js::host::{PermissionGrant, WebSocketEvent, WebSocketTransport};
use megi_js::{FontFaceDescriptor, FontProvider, JsError, JsEventTarget, JsRuntime, JsUiEventKind};

struct MockWs {
    events: Arc<Mutex<Vec<WebSocketEvent>>>,
    sent: Arc<Mutex<Vec<String>>>,
}

impl WebSocketTransport for MockWs {
    fn send(&mut self, text: &str) -> Result<(), JsError> {
        self.sent.lock().unwrap().push(text.to_owned());
        self.events
            .lock()
            .unwrap()
            .push(WebSocketEvent::Message(format!("echo:{text}")));
        Ok(())
    }

    fn poll(&mut self) -> Vec<WebSocketEvent> {
        std::mem::take(&mut *self.events.lock().unwrap())
    }

    fn close(&mut self) {
        self.events
            .lock()
            .unwrap()
            .push(WebSocketEvent::Close(1000));
    }
}

#[test]
fn structured_ui_events_and_cancelable() {
    let doc = megi_html::parse_document(
        "<html><body><input id='inp' type='text'></body></html>",
        false,
    );
    let inp = doc.get_element_by_id("inp").expect("inp");
    let mut rt = JsRuntime::with_document(doc, "https://app.megi/").expect("rt");
    rt.eval(
        r#"
        let log = [];
        let inp = document.getElementById("inp");
        inp.addEventListener("keydown", function(e) {
            log.push("kd:" + e.key + ":" + e.code + ":" + e.ctrlKey);
            e.preventDefault();
        });
        inp.addEventListener("input", function(e) {
            log.push("in:" + e.data + ":" + e.inputType);
            e.preventDefault();
        });
        inp.addEventListener("animationend", function(e) {
            log.push("anim:" + e.animationName + ":" + e.elapsedTime);
        });
        inp.addEventListener("transitionend", function(e) {
            log.push("tr:" + e.propertyName + ":" + e.pseudoElement);
        });
        "#,
        "ui.js",
    )
    .expect("setup");

    let ok_kd = rt
        .dispatch_ui_event(
            JsEventTarget::Node(inp),
            "keydown",
            true,
            true,
            &JsUiEventKind::Keyboard {
                key: "Enter".into(),
                code: "Enter".into(),
                ctrl_key: true,
                shift_key: false,
                alt_key: false,
                meta_key: false,
                repeat: false,
            },
        )
        .expect("kd");
    assert!(!ok_kd);

    let ok_in = rt
        .dispatch_ui_event(
            JsEventTarget::Node(inp),
            "input",
            true,
            false,
            &JsUiEventKind::Input {
                data: Some("a".into()),
                input_type: "insertText".into(),
            },
        )
        .expect("input");
    assert!(ok_in);

    rt.dispatch_ui_event(
        JsEventTarget::Node(inp),
        "animationend",
        true,
        false,
        &JsUiEventKind::Animation {
            animation_name: "fade".into(),
            elapsed_time: 1.5,
            pseudo_element: String::new(),
        },
    )
    .expect("anim");

    rt.dispatch_ui_event(
        JsEventTarget::Node(inp),
        "transitionend",
        true,
        false,
        &JsUiEventKind::Transition {
            property_name: "opacity".into(),
            elapsed_time: 0.2,
            pseudo_element: "::before".into(),
        },
    )
    .expect("tr");

    assert_eq!(
        rt.eval("log.join('|')", "res.js").unwrap(),
        "kd:Enter:Enter:true|in:a:insertText|anim:fade:1.5|tr:opacity:::before"
    );
}

#[test]
fn websocket_poll_and_binary_delivery() {
    let sent = Arc::new(Mutex::new(Vec::<String>::new()));
    let sent_c = Arc::clone(&sent);
    let mut rt = JsRuntime::new().expect("rt");
    rt.set_max_websockets(4);
    rt.set_websocket_provider(Arc::new(move |_| {
        Ok(Box::new(MockWs {
            events: Arc::new(Mutex::new(vec![
                WebSocketEvent::Open,
                WebSocketEvent::Binary(vec![7, 8, 9]),
            ])),
            sent: Arc::clone(&sent_c),
        }))
    }));

    rt.eval(
        r#"
        let wsLog = [];
        let ws = new WebSocket("wss://echo.megi/");
        ws.onopen = function() { wsLog.push("open:" + ws.readyState); };
        ws.onmessage = function(e) {
            if (e.data.byteLength) {
                let bytes = new Uint8Array(e.data);
                wsLog.push("bin:" + e.data.byteLength + ":" + bytes[1]);
            } else {
                wsLog.push("txt:" + e.data);
            }
        };
        ws.send("ping");
        "#,
        "ws.js",
    )
    .expect("ws setup");
    assert!(rt.has_websockets());
    assert_eq!(rt.poll_websockets(), 3);
    assert_eq!(sent.lock().unwrap().as_slice(), ["ping"]);
    assert_eq!(
        rt.eval("wsLog.join('|')", "ws_log.js").unwrap(),
        "open:1|bin:3:8|txt:echo:ping"
    );
}

#[test]
fn iframes_workers_service_workers_fonts_and_browser_hooks() {
    let html = r#"<html><head></head><body>
        <iframe id='ok' src='https://frame.megi/ok'></iframe>
        <iframe id='locked' sandbox='' srcdoc="<script>document.body.innerHTML='<p>pwn</p>';</script>"></iframe>
        <input id='act' value='1'>
    </body></html>"#;
    let doc = megi_html::parse_document(html, false);
    let act_id = doc.get_element_by_id("act").expect("act");
    let mut rt = JsRuntime::with_document(doc, "https://main.megi/").expect("rt");

    rt.set_title("Custom Title");
    rt.set_active_element(Some(act_id));
    rt.set_current_script(Some(act_id));
    rt.set_font_provider(FontProvider {
        declared: Arc::new(|| {
            vec![FontFaceDescriptor {
                family: "Inter".into(),
                ..FontFaceDescriptor::default()
            }]
        }),
        available: Arc::new(|f| f == "Inter"),
    });
    rt.set_permission_grants(vec![PermissionGrant {
        name: "notifications".into(),
        state: "granted".into(),
    }]);
    rt.set_frame_loader(Arc::new(|url| {
        Ok((
            url.to_owned(),
            "<html><body><p id='f'>init</p><script>document.getElementById('f').textContent='loaded';</script></body></html>".to_owned(),
        ))
    }));
    rt.set_worker_loader(Arc::new(|url| match url {
        "https://main.megi/w.js" => Ok(r#"
            onmessage = function(e) { postMessage("w:" + e.data); };
        "#
        .to_owned()),
        "https://main.megi/sw.js" => Ok(r#"
            self.addEventListener("fetch", function(e) {
                e.respondWith(new Response("sw:" + e.request.url, { status: 202 }));
            });
        "#
        .to_owned()),
        _ => Err(JsError::ModuleNotFound(url.to_owned())),
    }));

    rt.init_connected_frames();
    assert!(rt.run_frame_tasks(10).expect("frames") >= 1);
    let snaps = rt.snapshot_frame_documents();
    assert_eq!(snaps.len(), 2);
    assert!(snaps.iter().any(|(_, d, _, u)| {
        u == "https://frame.megi/ok"
            && d.get_element_by_id("f")
                .is_some_and(|n| d.text_content(n) == "loaded")
    }));
    assert!(snaps.iter().any(|(_, d, sb, u)| {
        u == "about:srcdoc" && !sb.allow_scripts && d.get_elements_by_tag_name("p").is_empty()
    }));

    rt.eval(
        r#"
        let permOut = "";
        navigator.permissions.query({ name: "notifications" }).then(function(r) { permOut = r.state; });
        navigator.serviceWorker.register("https://main.megi/sw.js");
        window.print();
        new Notification("Hi", { body: "Ready", tag: "t1" });
        let s = document.createElement("script");
        s.src = "https://main.megi/dyn.js";
        document.body.appendChild(s);
        let w = new Worker("https://main.megi/w.js");
        let wOut = "";
        w.onmessage = function(e) { wOut = e.data; };
        w.postMessage("hello");
        "#,
        "hooks.js",
    )
    .expect("hooks");
    rt.run_microtasks().expect("microtasks");
    assert!(rt.run_worker_tasks(10).expect("worker") >= 1);

    let summary = rt
        .eval(
            "[document.title, document.fonts.size, document.fonts.check('16px Inter'), document.activeElement.id, document.currentScript.id, permOut, wOut].join('|')",
            "sum.js",
        )
        .expect("summary");
    assert_eq!(summary, "Custom Title|1|true|act|act|granted|w:hello");
    assert_eq!(rt.print_requests(), 1);
    assert_eq!(rt.take_notifications().len(), 1);
    let pending = rt.take_pending_scripts();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].src.as_deref(), Some("https://main.megi/dyn.js"));

    let sw_resp = rt
        .service_worker_navigation("https://main.megi/page")
        .expect("sw resp");
    assert_eq!(sw_resp.status, 202);
    assert_eq!(sw_resp.body, b"sw:https://main.megi/page");

    rt.set_max_dom_nodes(0);
    assert_eq!(
        rt.eval("document.createElement('div')", "cap.js").unwrap(),
        "null"
    );
}
