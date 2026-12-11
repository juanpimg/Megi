//! CSSOM §3 constructible stylesheets and §3.1 `document.adoptedStyleSheets`.
//!
//! The fixture is a real document (`html`/`body`) and the assertions observe the
//! sheet through the JS API plus the author cascade that the renderer consumes:
//! the adopted text is resolved with `megi_css` against the same document.

#![cfg(all(feature = "js", feature = "boa-tests"))]

use megi_core::{Document, Namespace, NodeId};
use megi_css::{Color, Origin, resolve_document_styles_from_collection};

use megi_js::runtime::JsRuntime;

fn runtime_with_body() -> (JsRuntime, NodeId) {
    let mut document = Document::new();
    let html = document.create_element(Namespace::Html, "html", vec![]);
    let body = document.create_element(Namespace::Html, "body", vec![]);
    document.append_child(document.root(), html);
    document.append_child(html, body);
    let runtime =
        JsRuntime::with_document(document, "https://example.test/".to_string()).expect("runtime");
    (runtime, body)
}

#[test]
fn constructible_sheet_exposes_rules_and_reaches_the_author_cascade() {
    let (mut runtime, body) = runtime_with_body();
    let observed = runtime
        .eval(
            r#"(function () {
                const sheet = new CSSStyleSheet();
                const returned = sheet.replaceSync(
                    "body { color: rgb(1, 2, 3); } p { color: rgb(4, 5, 6); }"
                );
                document.adoptedStyleSheets = [sheet];
                return [
                    returned,
                    sheet.cssRules.length,
                    sheet.cssRules[0].selectorText,
                    sheet.cssRules[0].cssText.indexOf("color") !== -1,
                    document.adoptedStyleSheets.length,
                    document.adoptedStyleSheets[0] === sheet,
                    sheet.type,
                    sheet.disabled,
                    sheet.ownerNode === null,
                    sheet.parentStyleSheet === null,
                    sheet.title === "",
                    sheet.media.mediaText === "",
                    sheet.media.length,
                    sheet.media.item(0) === null,
                    String(sheet.media) === ""
                ].join("|");
            })()"#,
            "cssom-constructible-sheet.js",
        )
        .expect("eval constructible sheet");
    assert_eq!(
        observed,
        "|2|body|true|1|true|text/css|false|true|true|true|true|0|true|true"
    );

    let document = runtime.take_document();
    let adopted = document.adopted_style_sheets();
    assert_eq!(adopted.len(), 1);
    assert!(adopted[0].css_text().contains("rgb(1, 2, 3)"));
    assert!(!adopted[0].disabled());

    let mut collection = megi_css::create_user_agent_style_collection();
    for sheet in adopted {
        collection.add_css(sheet.css_text(), Origin::Author);
    }
    let (styles, _) = resolve_document_styles_from_collection(&document, &collection);
    let styled = styles.get(&body).expect("body computed style");
    assert_eq!(styled.color, Color::new(1, 2, 3, 255));
}

#[test]
fn constructible_sheet_uses_cssom_error_names() {
    let (mut runtime, _) = runtime_with_body();
    let observed = runtime
        .eval(
            r#"(function () {
                const sheet = new CSSStyleSheet();
                const name = function (fn) {
                    try { fn(); return "none"; } catch (error) { return error.name; }
                };
                return [
                    name(function () { sheet.insertRule("body { color: red; }", 1); }),
                    name(function () { sheet.deleteRule(0); }),
                    name(function () { sheet.replaceSync("@import url(x.css);"); }),
                    name(function () { sheet.insertRule("this is not a rule", 0); }),
                    name(function () { sheet.insertRule("@import url(x.css);", 0); })
                ].join("|");
            })()"#,
            "cssom-constructible-sheet-errors.js",
        )
        .expect("eval constructible sheet errors");
    assert_eq!(
        observed,
        "IndexSizeError|IndexSizeError|NotAllowedError|SyntaxError|NotAllowedError"
    );
}

#[test]
fn replace_returns_a_resolved_promise() {
    let (mut runtime, _) = runtime_with_body();
    runtime
        .eval(
            r#"globalThis.sheetPromiseState = "pending";
               new CSSStyleSheet().replace("body { color: rgb(7, 8, 9); }").then(function (sheet) {
                   globalThis.sheetPromiseState = "resolved:" + sheet.cssRules.length;
               });"#,
            "cssom-replace-promise.js",
        )
        .expect("eval replace promise");
    runtime.run_microtasks().expect("run microtasks");
    let state = runtime
        .eval(
            "globalThis.sheetPromiseState",
            "cssom-replace-promise-state.js",
        )
        .expect("read promise state");
    assert_eq!(state, "resolved:1");
}

#[test]
fn adopted_style_sheets_reject_parsed_stylesheets() {
    let (mut runtime, _) = runtime_with_body();
    let observed = runtime
        .eval(
            r#"(function () {
                try {
                    document.adoptedStyleSheets = [null];
                    return "none";
                } catch (error) {
                    return error.name;
                }
            })()"#,
            "cssom-adopted-parsed.js",
        )
        .expect("eval adopted parsed");
    assert_eq!(observed, "NotAllowedError");
}

#[test]
fn inserted_rule_media_and_disabled_reach_the_document() {
    let (mut runtime, body) = runtime_with_body();
    runtime
        .eval(
            r#"(function () {
                const sheet = new CSSStyleSheet();
                sheet.insertRule("body { color: rgb(9, 8, 7); }", 0);
                sheet.media.mediaText = "screen and (min-width: 1px)";
                document.adoptedStyleSheets = [sheet];
                sheet.disabled = true;
                globalThis.sheetDisabled = sheet.disabled;
                globalThis.mediaLength = sheet.media.length;
                globalThis.mediaItem = sheet.media.item(0);
            })()"#,
            "cssom-inserted-rule.js",
        )
        .expect("eval inserted rule");
    assert_eq!(
        runtime
            .eval(
                "String(globalThis.sheetDisabled) + globalThis.mediaLength + globalThis.mediaItem",
                "cssom-inserted-rule-state.js"
            )
            .expect("read sheet state"),
        "true1screen and (min-width: 1px)"
    );

    let mut document = runtime.take_document();
    {
        let adopted = document.adopted_style_sheets();
        assert_eq!(adopted.len(), 1);
        assert_eq!(adopted[0].media(), "screen and (min-width: 1px)");
        assert!(adopted[0].disabled());
        assert!(adopted[0].css_text().contains("rgb(9, 8, 7)"));
    }

    // Re-enable the sheet and resolve the author cascade the renderer builds:
    // the rule inserted through `insertRule` must style the body.
    document.set_adopted_style_sheets(
        document
            .adopted_style_sheets()
            .iter()
            .map(|sheet| {
                megi_core::AdoptedStyleSheet::new(
                    sheet.css_text().to_string(),
                    sheet.media().to_string(),
                    false,
                )
            })
            .collect(),
    );
    let mut collection = megi_css::create_user_agent_style_collection();
    for sheet in document.adopted_style_sheets() {
        collection.add_css(sheet.css_text(), Origin::Author);
    }
    let (styles, _) = resolve_document_styles_from_collection(&document, &collection);
    assert_eq!(
        styles.get(&body).expect("body computed style").color,
        Color::new(9, 8, 7, 255)
    );
}

/// CSSOM §3.1 / Constructable Stylesheets: `ShadowRoot.adoptedStyleSheets`
/// accepts constructed sheets. GitHub's `share` polyfill adopts into a shadow
/// root, and an absent accessor makes `[...root.adoptedStyleSheets]` spread
/// `undefined`, aborting the `customElements.define` that installs the styles.
#[test]
fn shadow_root_adopts_constructible_sheets() {
    let (mut runtime, _body) = runtime_with_body();
    let observed = runtime
        .eval(
            r#"(function () {
                const host = document.createElement("div");
                document.body.appendChild(host);
                const root = host.attachShadow({ mode: "open" });
                const sheet = new CSSStyleSheet();
                sheet.replaceSync("p { color: rgb(7, 8, 9); }");
                const empty = Array.isArray(root.adoptedStyleSheets) && root.adoptedStyleSheets.length === 0;
                root.adoptedStyleSheets = [sheet];
                const spread = [sheet, ...root.adoptedStyleSheets].length;
                let foreign = "none";
                try {
                    root.adoptedStyleSheets = [{}];
                } catch (error) {
                    foreign = error.name;
                }
                return [
                    empty,
                    root.adoptedStyleSheets.length,
                    root.adoptedStyleSheets[0] === sheet,
                    spread,
                    document.adoptedStyleSheets.length,
                    foreign,
                    document.body.adoptedStyleSheets === undefined
                ].join("|");
            })()"#,
            "cssom-shadow-adopted-sheets.js",
        )
        .expect("eval shadow root adopted sheets");
    assert_eq!(observed, "true|1|true|2|0|NotAllowedError|true");
}
