#![cfg(all(not(feature = "js"), feature = "native-vm"))]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use megi_js::host::{
    CookieProvider, FetchResult, HistoryAction, LayoutRect, LocationAction, StorageKind,
    StorageProvider, ViewportInfo,
};
use megi_js::{Budget, JsError, JsEventTarget, JsRuntime};

#[test]
fn es_modules_with_import_map_and_cycle_detection() {
    let mut rt = JsRuntime::new().expect("rt");
    rt.set_import_map_json(r#"{"imports":{"math":"https://cdn.example/math.js"}}"#)
        .expect("import map");
    rt.set_module_resolver(Arc::new(|spec, base| {
        if spec.starts_with("./")
            && let Some((dir, _)) = base.rsplit_once('/')
        {
            return Ok(Some(format!("{dir}/{}", &spec[2..])));
        }
        Ok(None)
    }));
    rt.set_module_loader(Arc::new(|url| match url {
        "https://cdn.example/math.js" => Ok(r#"
import { factor } from "./scale.js";
export default 10;
export function mul(v) { return v * factor; }
"#
        .to_owned()),
        "https://cdn.example/scale.js" => Ok("export const factor = 3;\n".to_owned()),
        "https://cdn.example/a.js" => {
            Ok("import { b } from \"./b.js\";\nexport const a = b;\n".to_owned())
        }
        "https://cdn.example/b.js" => {
            Ok("import { a } from \"./a.js\";\nexport const b = a;\n".to_owned())
        }
        _ => Err(JsError::ModuleNotFound(url.to_owned())),
    }));

    let outcome = rt
        .eval_module(
            r#"
import defVal, { mul } from "math";
import * as mathNs from "math";
export const res = mul(defVal) + mathNs.mul(1);
export const selfUrl = import.meta.url;
"#,
            "https://cdn.example/entry.js",
            "https://cdn.example/entry.js",
            &Budget::default(),
        )
        .expect("eval_module");
    let map: HashMap<_, _> = outcome.exports.into_iter().collect();
    assert_eq!(map.get("res").map(String::as_str), Some("33"));
    assert_eq!(
        map.get("selfUrl").map(String::as_str),
        Some("https://cdn.example/entry.js")
    );

    let err = rt
        .eval_module(
            "import { a } from \"./a.js\";\nexport const x = a;\n",
            "https://cdn.example/cyc.js",
            "https://cdn.example/cyc.js",
            &Budget::default(),
        )
        .expect_err("cycle rejected");
    assert!(matches!(err, JsError::ModuleCycle(_)), "{err:?}");
}

#[test]
fn csp_allow_eval_blocks_eval() {
    let mut rt = JsRuntime::new().expect("rt");
    assert_eq!(rt.eval("eval('6 * 7')", "inline.js").unwrap(), "42");
    rt.set_allow_eval(false);
    let err = rt.eval("eval('1 + 1')", "blocked.js").unwrap_err();
    assert!(matches!(err, JsError::Runtime(_)), "{err:?}");
}

#[test]
fn host_providers_cssom_layout_viewport_media_storage_nav_and_cookies() {
    let doc = megi_html::parse_document(
        "<html><body><div id='box'>hi</div><canvas id='cv' width='20' height='20'></canvas></body></html>",
        false,
    );
    let box_id = doc.get_element_by_id("box").expect("box");
    let cv_id = doc.get_element_by_id("cv").expect("cv");
    let mut rt = JsRuntime::with_document(doc, "https://app.megi/home").expect("rt");

    rt.set_computed_style_provider(Arc::new(move |_, nid| {
        if nid == box_id {
            vec![
                ("color".into(), "rgb(1, 2, 3)".into()),
                ("display".into(), "grid".into()),
            ]
        } else {
            Vec::new()
        }
    }));
    rt.set_layout_provider(Arc::new(move |_, nid| {
        (nid == box_id).then_some(LayoutRect {
            border_box: (12.0, 24.0, 320.0, 48.0),
            content_box: (12.0, 24.0, 320.0, 48.0),
        })
    }));
    rt.set_viewport_provider(Arc::new(|| ViewportInfo {
        width: 1440,
        height: 900,
        device_pixel_ratio: 2.0,
        scroll_x: 0.0,
        scroll_y: 0.0,
    }));
    rt.set_media_provider(Arc::new(|q| q.contains("min-width: 1000px")));

    let saved = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let saved_c = Arc::clone(&saved);
    rt.set_storage_provider(StorageProvider {
        load: Arc::new(|kind| match kind {
            StorageKind::Local => vec![("token".into(), "seed".into())],
            StorageKind::Session => Vec::new(),
        }),
        save: Arc::new(move |_kind, pairs| {
            *saved_c.lock().unwrap() = pairs.to_vec();
        }),
    });

    let nav_log = Arc::new(Mutex::new(Vec::<String>::new()));
    let nav1 = Arc::clone(&nav_log);
    rt.set_location_provider(Arc::new(move |act| match act {
        LocationAction::Assign(u) => nav1.lock().unwrap().push(format!("assign:{u}")),
        LocationAction::Replace(u) => nav1.lock().unwrap().push(format!("replace:{u}")),
        LocationAction::Reload => nav1.lock().unwrap().push("reload".into()),
    }));
    let nav2 = Arc::clone(&nav_log);
    rt.set_history_provider(Arc::new(move |act| {
        if let HistoryAction::Push { state, url } = act {
            nav2.lock()
                .unwrap()
                .push(format!("push:{state}:{}", url.unwrap_or_default()));
        }
    }));

    let cookie_jar = Arc::new(Mutex::new("a=1".to_owned()));
    let c_get = Arc::clone(&cookie_jar);
    let c_set = Arc::clone(&cookie_jar);
    rt.set_cookie_provider(CookieProvider {
        get: Arc::new(move |_| c_get.lock().unwrap().clone()),
        set: Arc::new(move |_, v| {
            *c_set.lock().unwrap() = v.to_owned();
        }),
    });

    rt.set_fetch_provider(Arc::new(|req| {
        Ok(FetchResult {
            status: 201,
            status_text: "Created".into(),
            url: req.url,
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: br#"{"answer":99}"#.to_vec(),
        })
    }));

    let out = rt
        .eval(
            r##"
        let el = document.getElementById("box");
        let cs = getComputedStyle(el);
        let rect = el.getBoundingClientRect();
        let seedTok = localStorage.getItem("token");
        localStorage.setItem("token", "next");
        let ck0 = document.cookie;
        document.cookie = "b=2";
        history.pushState("s1", "", "/step1");
        location.assign("https://app.megi/next");
        let mm = matchMedia("(min-width: 1000px)").matches;
        let xhr = new XMLHttpRequest();
        xhr.open("GET", "https://api.megi/data");
        xhr.send();
        let fRes = "";
        fetch("https://api.megi/data").then(function(r) {
            r.json().then(function(j) { fRes = j.answer; });
        });
        let ctx = document.getElementById("cv").getContext("2d");
        ctx.fillStyle = "#ff0000";
        ctx.fillRect(0, 0, 10, 10);
        [
            cs.getPropertyValue("color"),
            rect.width,
            el.offsetWidth,
            innerWidth,
            mm,
            seedTok,
            ck0,
            document.cookie,
            fRes,
        ].join("|");
        "##,
            "providers.js",
        )
        .expect("providers eval");
    rt.run_microtasks().expect("microtasks");
    assert_eq!(rt.eval("fRes", "check_fetch.js").unwrap(), "99");
    // Async XHR completes at the microtask checkpoint (XHR section 4.6):
    // status/responseText are only readable after the drain above.
    assert_eq!(
        rt.eval("xhr.status + '|' + xhr.responseText", "check_xhr.js")
            .unwrap(),
        "201|{\"answer\":99}"
    );
    assert_eq!(
        out,
        "rgb(1, 2, 3)|320|320|1440|true|seed|a=1|b=2|"
    );
    assert_eq!(
        saved.lock().unwrap().as_slice(),
        [("token".into(), "next".into())]
    );
    // pushState observes the JSON-serialized state and the URL resolved
    // against the document URL, matching the Boa history binding.
    assert_eq!(
        nav_log.lock().unwrap().as_slice(),
        [
            "push:\"s1\":https://app.megi/step1",
            "assign:https://app.megi/next"
        ]
    );
    let surfaces = rt.canvas_surfaces();
    let surf = surfaces.get(&cv_id).expect("canvas surface");
    assert_eq!(&surf.pixels[0..4], &[255, 0, 0, 255]);
}

#[test]
fn dispatch_events_fires_js_listeners_with_budget() {
    let doc = megi_html::parse_document(
        "<html><body><button id='btn'>go</button></body></html>",
        false,
    );
    let btn = doc.get_element_by_id("btn").expect("btn");
    let mut rt = JsRuntime::with_document(doc, "https://app.megi/").expect("rt");
    rt.eval(
        r#"
        let log = [];
        document.getElementById("btn").addEventListener("click", function(e) {
            log.push("btn:" + e.type);
            e.preventDefault();
        });
        window.addEventListener("click", function(e) {
            log.push("win:" + e.type);
        });
        "#,
        "events.js",
    )
    .expect("setup listeners");
    assert!(rt.has_any_event_listener(&["click"]));
    let not_prevented = rt
        .dispatch_simple_event(Some(btn), "click", true)
        .expect("dispatch_simple_event");
    assert!(!not_prevented);
    assert_eq!(
        rt.eval("log.join(',')", "log.js").unwrap(),
        "btn:click,win:click"
    );

    let doc_ok = rt
        .dispatch_event(JsEventTarget::Document, "custom", false)
        .expect("dispatch_event");
    assert!(doc_ok);
}
