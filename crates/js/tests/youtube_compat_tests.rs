//! TDD tests for YT-5 live YouTube SPA Web API compatibility fixes:
//! - `performance.timing` (Navigation Timing Level 1 for `ytcsi`)
//! - `document.createEvent(interface)` + `initEvent` + `preventDefault` (for `webcomponents-all-noPatch.js`)
//! - `Element.prototype.{set,get,has,remove}AttributeNS` (for `player_ias` SVG `<use xlink:href>`)
//! - `Node.prototype.{insertBefore,appendChild,removeChild,replaceChild}` (for `kevlar_base_module`)

#![cfg(feature = "js")]

use megi_html::parse_document;
use megi_js::runtime::JsRuntime;

#[test]
fn youtube_spa_dom_timing_and_svg_ns_compatibility() {
    let mut rt = JsRuntime::new().expect("runtime");
    let doc = parse_document(
        "<!doctype html><html><body><div id='host'></div></body></html>",
        false,
    );
    *rt.document_mut() = doc;

    let res = rt
        .eval(
            r#"
            (function () {
              // 1. Navigation Timing v1 (`ytcsi`)
              var navStart = window.performance.timing.navigationStart;
              var respStart = window.performance.timing.responseStart;

              // 2. document.createEvent (`webcomponents-all-noPatch.js` + `spf.js`)
              var ev = document.createEvent('Event');
              ev.initEvent('foo', true, true);
              ev.preventDefault();
              var cev = document.createEvent('CustomEvent');
              cev.initCustomEvent('spfready', true, true, { ok: 42 });
              var hasCdata = typeof CDATASection === 'function' && typeof CDATASection.prototype === 'object';

              // 3. SVG setAttributeNS / getAttributeNS / removeAttributeNS (`player_ias/base.js`)
              var useEl = document.createElementNS('http://www.w3.org/2000/svg', 'use');
              useEl.setAttributeNS('http://www.w3.org/1999/xlink', 'xlink:href', '#yt-play');
              var hasBefore = useEl.hasAttributeNS('http://www.w3.org/1999/xlink', 'href');
              var gotHref = useEl.getAttributeNS('http://www.w3.org/1999/xlink', 'href');
              useEl.removeAttributeNS('http://www.w3.org/1999/xlink', 'href');
              var hasAfter = useEl.hasAttributeNS('http://www.w3.org/1999/xlink', 'href');

              // 4. Node.prototype.{insertBefore,appendChild,removeChild,replaceChild} (`kevlar_base`)
              var host = document.getElementById('host');
              var child = document.createElement('span');
              child.id = 'c1';
              var origInsertBefore = Node.prototype.insertBefore;
              origInsertBefore.call(host, child, null);
              var childCount = host.children.length;
              var childId = host.firstChild ? host.firstChild.id : '';

              return JSON.stringify({
                navStartOk: typeof navStart === 'number' && navStart > 0,
                respStartOk: typeof respStart === 'number' && respStart >= navStart,
                evDefaultPrevented: ev.defaultPrevented,
                evType: ev.type,
                cevType: cev.type,
                cevDetailOk: Boolean(cev.detail && cev.detail.ok === 42),
                hasCdata: hasCdata,
                hasBefore: hasBefore,
                gotHref: gotHref,
                hasAfter: hasAfter,
                nodeHasInsertBefore: typeof Node.prototype.insertBefore === 'function',
                nodeHasAppendChild: typeof Node.prototype.appendChild === 'function',
                nodeHasRemoveChild: typeof Node.prototype.removeChild === 'function',
                nodeHasReplaceChild: typeof Node.prototype.replaceChild === 'function',
                childCount: childCount,
                childId: childId,
              });
            })();
            "#,
            "yt_compat.js",
        )
        .expect("eval");
    assert!(res.contains("\"navStartOk\":true"), "{res}");
    assert!(res.contains("\"respStartOk\":true"), "{res}");
    assert!(res.contains("\"evDefaultPrevented\":true"), "{res}");
    assert!(res.contains("\"evType\":\"foo\""), "{res}");
    assert!(res.contains("\"cevType\":\"spfready\""), "{res}");
    assert!(res.contains("\"cevDetailOk\":true"), "{res}");
    assert!(res.contains("\"hasCdata\":true"), "{res}");
    assert!(res.contains("\"hasBefore\":true"), "{res}");
    assert!(res.contains("\"gotHref\":\"#yt-play\""), "{res}");
    assert!(res.contains("\"hasAfter\":false"), "{res}");
    assert!(res.contains("\"nodeHasInsertBefore\":true"), "{res}");
    assert!(res.contains("\"nodeHasAppendChild\":true"), "{res}");
    assert!(res.contains("\"nodeHasRemoveChild\":true"), "{res}");
    assert!(res.contains("\"nodeHasReplaceChild\":true"), "{res}");
    assert!(res.contains("\"childCount\":1"), "{res}");
    assert!(res.contains("\"childId\":\"c1\""), "{res}");
}
