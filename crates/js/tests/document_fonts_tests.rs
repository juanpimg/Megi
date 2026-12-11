//! `document.fonts` — CSS Font Loading Module Level 3
//! (<https://drafts.csswg.org/css-font-loading/>): `FontFaceSource` on `Document` (§4)
//! and the `FontFaceSet`/`FontFace` surface (§2–§3).
//!
//! The measured symptom: GitHub's bundle does `await document.fonts.ready` at module
//! scope. Without the attribute the `await` throws `TypeError: fonts is undefined` inside
//! an `async` IIFE, the rejection is never observed, and the GSAP timeline's `onStart`
//! never runs — so `Intro__content__klpGdB`/`Intro__mona__Wywr6D` stay at `opacity: 0`.
//! `ready` therefore has to exist, resolve with the set and never reject (§3.4).

#![cfg(all(feature = "js", feature = "boa-tests"))]

use std::sync::Arc;

use megi_js::JsRuntime;
use megi_js::{FontFaceDescriptor, FontProvider};

fn runtime() -> JsRuntime {
    JsRuntime::new().expect("runtime")
}

fn eval(runtime: &mut JsRuntime, source: &str) -> String {
    runtime
        .eval(source, "document_fonts.js")
        .unwrap_or_else(|error| panic!("{source}: {error}"))
}

/// Parses `source`, drains Boa's job queue (promise reactions), returns the script value.
fn eval_settled(runtime: &mut JsRuntime, source: &str) -> String {
    let value = eval(runtime, source);
    runtime.run_microtasks().expect("microtasks");
    value
}

#[test]
fn document_fonts_is_an_eventtarget_fontfaceset() {
    let mut runtime = runtime();
    assert_eq!(
        eval(
            &mut runtime,
            "[typeof document.fonts, document.fonts instanceof FontFaceSet, \
             document.fonts instanceof EventTarget, document.fonts.size, \
             document.fonts.status].join('|')"
        ),
        "object|true|true|0|loaded"
    );
}

#[test]
fn ready_is_a_promise_that_resolves_with_the_set() {
    let mut runtime = runtime();
    eval(
        &mut runtime,
        "var seen = 'pending'; \
         document.fonts.ready.then(function (set) { seen = Boolean(set === document.fonts) + ':' + set.status; });",
    );
    assert_eq!(eval(&mut runtime, "seen"), "pending");
    runtime.run_microtasks().expect("microtasks");
    assert_eq!(eval(&mut runtime, "seen"), "true:loaded");
}

#[test]
fn awaiting_ready_resumes_an_async_function() {
    // The exact shape GitHub uses: the continuation after `await` must run (§3.4).
    let mut runtime = runtime();
    eval_settled(
        &mut runtime,
        "var done = 'pending'; \
         (async function () { await document.fonts.ready; done = 'resumed'; })();",
    );
    assert_eq!(eval(&mut runtime, "done"), "resumed");
}

#[test]
fn check_is_synchronous_and_follows_the_fallback_rule() {
    let mut runtime = runtime();
    // §3.3: an empty face list — or fonts ruled out by `unicode-range`/availability —
    // means "no swap will occur", so `check()` reports true.
    assert_eq!(
        eval_settled(
            &mut runtime,
            "[document.fonts.check('16px sans-serif'), \
             document.fonts.check('16px NoSuchFamily'), \
             document.fonts.check('16px sans-serif', 'text'), \
             document.fonts.check('italic 700 16px serif')].join('|')"
        ),
        "true|true|true|true"
    );
}

#[test]
fn check_throws_a_syntax_error_for_an_unparsable_font() {
    let mut runtime = runtime();
    assert_eq!(
        eval(
            &mut runtime,
            "var name; try { document.fonts.check('not a font'); } catch (error) { name = error.name; } \
             name"
        ),
        "SyntaxError"
    );
}

#[test]
fn add_delete_clear_and_iteration_are_set_like() {
    let mut runtime = runtime();
    assert_eq!(
        eval_settled(
            &mut runtime,
            "var face = new FontFace('Probe', 'url(probe.woff2)'); \
             var added = document.fonts.add(face); \
             var first = document.fonts.size + '|' + document.fonts.has(face) + '|' + \
                         (added === document.fonts) + '|' + (Array.from(document.fonts).length); \
             var deleted = document.fonts.delete(face); \
             document.fonts.add(face); document.fonts.clear(); \
             first + ';' + deleted + ';' + document.fonts.size"
        ),
        "1|true|true|1;true;0"
    );
}

#[test]
fn for_each_visits_each_face_once() {
    let mut runtime = runtime();
    assert_eq!(
        eval_settled(
            &mut runtime,
            "document.fonts.add(new FontFace('A', 'url(a.woff2)')); \
             document.fonts.add(new FontFace('B', 'url(b.woff2)')); \
             var families = []; \
             document.fonts.forEach(function (face) { families.push(face.family); }); \
             document.fonts.clear(); \
             families.join(',')"
        ),
        "A,B"
    );
}

#[test]
fn font_face_load_rejects_with_network_error_when_the_engine_cannot_load() {
    // §2.2 step 5.1: a failed load rejects with a `NetworkError` DOMException and leaves
    // the face in the `error` state. Megi cannot fetch a `url()` face at script time.
    let mut runtime = runtime();
    eval_settled(
        &mut runtime,
        "var face = new FontFace('Probe', 'url(probe.woff2)'); \
         var outcome = 'pending'; \
         face.load().then(function () { outcome = 'fulfilled'; }, \
                          function (error) { outcome = error.name; });",
    );
    assert_eq!(eval(&mut runtime, "outcome"), "NetworkError");
    assert_eq!(eval(&mut runtime, "face.status"), "error");
}

#[test]
fn set_load_resolves_with_the_empty_list_and_never_rejects() {
    let mut runtime = runtime();
    eval_settled(
        &mut runtime,
        "document.fonts.add(new FontFace('Probe', 'url(probe.woff2)')); \
         var outcome = 'pending'; \
         document.fonts.load('16px Probe').then(function (faces) { \
           outcome = Array.isArray(faces) + ':' + faces.length + ':' + document.fonts.status; \
         }, function () { outcome = 'rejected'; });",
    );
    assert_eq!(eval(&mut runtime, "outcome"), "true:0:loaded");
    // §3.4: `ready` keeps resolving after a load cycle.
    eval_settled(
        &mut runtime,
        "var after = 'pending'; document.fonts.ready.then(function () { after = 'ready'; });",
    );
    assert_eq!(eval(&mut runtime, "after"), "ready");
}

#[test]
fn load_events_fire_with_the_face_lists() {
    let mut runtime = runtime();
    eval_settled(
        &mut runtime,
        "var log = []; \
         document.fonts.addEventListener('loadingdone', function (event) { \
           log.push('done:' + event.fontfaces.length + ':' + Boolean(event.target === document.fonts)); \
         }); \
         document.fonts.onloadingerror = function (event) { log.push('error:' + event.fontfaces.length); }; \
         document.fonts.add(new FontFace('Probe', 'url(probe.woff2)')); \
         document.fonts.load('16px Probe');",
    );
    assert_eq!(eval(&mut runtime, "log.join(',')"), "done:0:true,error:1");
    assert_eq!(
        eval(
            &mut runtime,
            "[String(document.fonts.onloading), document.fonts.onloadingdone === null, \
              document.fonts.onloadingerror === null].join('|')"
        ),
        "null|true|false"
    );
}

#[test]
fn declared_faces_come_from_the_provider_in_document_order() {
    let mut runtime = runtime();
    let inter = FontFaceDescriptor {
        family: "Inter".to_string(),
        source: "url(inter.woff2) format(\"woff2\")".to_string(),
        weight: "400".to_string(),
        style: "normal".to_string(),
        unicode_ranges: vec![(0x20, 0x7e)],
    };
    let title = FontFaceDescriptor {
        family: "Title".to_string(),
        source: "local(\"Title\")".to_string(),
        weight: "700".to_string(),
        style: "normal".to_string(),
        unicode_ranges: Vec::new(),
    };
    runtime.set_font_provider(FontProvider {
        declared: Arc::new(move || vec![inter.clone(), title.clone()]),
        available: Arc::new(|family| family == "Title"),
    });

    assert_eq!(
        eval_settled(
            &mut runtime,
            "var families = []; \
             document.fonts.forEach(function (face) { families.push(face.family + ':' + face.status); }); \
             families.join(',')"
        ),
        "Inter:unloaded,Title:unloaded"
    );
    // §3.3: a matched face that is not `loaded` makes `check()` false — the engine cannot
    // vouch for it — while a `unicode-range` miss drops the face and the fallback answers
    // true. Both are the literal spec outcomes, no invented state.
    assert_eq!(
        eval_settled(
            &mut runtime,
            "[document.fonts.size, document.fonts.check('16px Inter'), \
              document.fonts.check('16px Inter', '\\u00e9'), \
              document.fonts.check('16px Unknown')].join('|')"
        ),
        "2|false|true|true"
    );
}

#[test]
fn css_connected_faces_cannot_be_added_or_deleted() {
    let mut runtime = runtime();
    runtime.set_font_provider(FontProvider {
        declared: Arc::new(|| {
            vec![FontFaceDescriptor {
                family: "Inter".to_string(),
                source: "url(inter.woff2)".to_string(),
                weight: "400".to_string(),
                style: "normal".to_string(),
                unicode_ranges: Vec::new(),
            }]
        }),
        available: Arc::new(|_| false),
    });
    // §3 add(): a CSS-connected face throws `InvalidModificationError`; delete() returns
    // false; clear() leaves it in the set (§4).
    assert_eq!(
        eval_settled(
            &mut runtime,
            "var face = Array.from(document.fonts)[0]; \
             var added; try { document.fonts.add(face); } catch (error) { added = error.name; } \
             var deleted = document.fonts.delete(face); \
             document.fonts.clear(); \
             [added, deleted, document.fonts.size].join('|')"
        ),
        "InvalidModificationError|false|1"
    );
}

#[test]
fn local_face_loads_only_when_the_engine_reports_the_family() {
    let mut runtime = runtime();
    runtime.set_font_provider(FontProvider {
        declared: Arc::new(Vec::new),
        available: Arc::new(|family| family == "Inter"),
    });
    eval_settled(
        &mut runtime,
        "var loaded = new FontFace('Inter', 'local(\"Inter\")'); \
         var missing = new FontFace('Nope', 'local(\"Nope\")'); \
         var log = []; \
         loaded.load().then(function (face) { log.push('ok:' + Boolean(face === loaded) + ':' + face.status); }, \
                           function (error) { log.push(error.name); }); \
         missing.load().then(function () { log.push('unexpected'); }, \
                            function (error) { log.push('no:' + error.name); }); \
         document.fonts.add(loaded); \
         var count = 'pending'; \
         document.fonts.load('16px Inter').then(function (faces) { count = faces.length; });",
    );
    assert_eq!(
        eval(&mut runtime, "log.join(',') + '|' + count"),
        "ok:true:loaded,no:NetworkError|1"
    );
}

#[test]
fn fonts_exists_without_providers_and_with_eval_disabled() {
    let mut runtime = runtime();
    runtime.set_allow_eval(false);
    // No provider installed: the honest answer is "the engine has no font facts", which
    // still leaves a usable FontFaceSet (§3.1: an empty set is valid).
    assert_eq!(
        eval_settled(
            &mut runtime,
            "[typeof document.fonts, document.fonts.size, document.fonts.status, \
              document.fonts.check('16px sans-serif')].join('|')"
        ),
        "object|0|loaded|true"
    );
}

#[test]
fn font_face_exposes_family_and_source() {
    let mut runtime = runtime();
    assert_eq!(
        eval_settled(
            &mut runtime,
            "var face = new FontFace('Inter', 'url(inter.woff2)'); \
             [face.family, face.source, face.status, String(face.weight), String(face.style)].join('|')"
        ),
        "Inter|url(inter.woff2)|unloaded|normal|normal"
    );
}
