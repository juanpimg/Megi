//! WHATWG DOM §6.1: `document.createTreeWalker` and `NodeFilter`.

#![cfg(all(feature = "js", feature = "boa-tests"))]

use megi_js::runtime::JsRuntime;

#[test]
fn tree_walker_iterates_matching_nodes_in_document_order() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "document.body.innerHTML = '<div id=a>x<span id=b></span></div><!--note-->';
             var walker = document.createTreeWalker(document.body, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_COMMENT);
             var names = [];
             while (walker.nextNode()) { names.push(walker.currentNode.nodeName); }
             names.join(',');",
            "walker.js",
        )
        .expect("createTreeWalker");
    assert_eq!(out, "DIV,SPAN,#comment", "walker order: {out}");
}

#[test]
fn tree_walker_respects_current_node_and_local_name_filter() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "document.body.innerHTML = '<p id=first></p><p id=second><b></b></p>';
             var walker = document.createTreeWalker(document.body, NodeFilter.SHOW_ELEMENT, {
               acceptNode: function (node) { return node.localName === 'p'; }
             });
             var ids = [];
             while (walker.nextNode()) { ids.push(walker.currentNode.id); }
             walker.currentNode = document.getElementById('second');
             ids.join(',') + '|' + walker.currentNode.id;",
            "walker-filter.js",
        )
        .expect("createTreeWalker");
    assert_eq!(out, "first,second|second");
}
