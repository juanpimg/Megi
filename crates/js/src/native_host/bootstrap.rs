//! JavaScript bootstrap installed by [`super::DocumentRealm::bind_document`].
//!
//! It defines the realm's `EventTarget` subset (WHATWG DOM §2.9: capture,
//! at-target, bubble, inline `on<event>` handlers), the timer API (WHATWG
//! HTML §8.1.7) and the JS half of the DOM bridge (WHATWG DOM §4): node
//! methods, `document` factories and tree-walking query helpers. Keeping it in
//! JS lets the Rust side stay a thin host: the dispatch path and the query
//! helpers are the realm's own object graph.

/// EventTarget + DOM + timer prelude, evaluated once per binding.
pub(super) const BOOTSTRAP: &str = r#"
function __megi_reportError(error) {
  var message = error && error.message ? error.message : String(error);
  console.error(message);
}
function __megi_mouseEvent(target, type, bubbles, cancelable) {
  return {
    type: type,
    bubbles: bubbles,
    cancelable: cancelable,
    composed: true,
    target: target,
    currentTarget: null,
    defaultPrevented: false,
    isTrusted: false,
    button: 0,
    buttons: 0,
    detail: 0,
    __stop: false,
    __immediate: false,
    preventDefault: function () {
      if (this.cancelable) { this.defaultPrevented = true; }
    },
    stopPropagation: function () { this.__stop = true; },
    stopImmediatePropagation: function () {
      this.__stop = true;
      this.__immediate = true;
    }
  };
}
function __megi_invoke(target, event, capture, atTarget) {
  event.currentTarget = target;
  var list = target.__megi_listeners && target.__megi_listeners[event.type];
  if (list) {
    for (var i = 0; i < list.length; i++) {
      var entry = list[i];
      if (entry && (atTarget || entry.capture === capture)) {
        try {
          if (entry.callback.call) { entry.callback.call(target, event); }
          else { entry.callback(event); }
        } catch (error) { __megi_reportError(error); }
        if (event.__immediate) { return; }
      }
    }
  }
  var inline = target["on" + event.type];
  if ((!capture || atTarget) && typeof inline === "function") {
    try {
      if (inline.call) { inline.call(target, event); }
      else { inline(event); }
    } catch (error) { __megi_reportError(error); }
  }
}
function __megi_dispatch(target, event) {
  var path = [];
  var node = target;
  while (node) { path.push(node); node = node.parentNode; }
  if (target !== document && target !== window && path[path.length - 1] !== document) { path.push(document); }
  if (target !== window) { path.push(window); }
  for (var i = path.length - 1; i > 0; i--) {
    __megi_invoke(path[i], event, true, false);
    if (event.__stop) { return !event.defaultPrevented; }
  }
  __megi_invoke(target, event, true, true);
  if (event.__stop || !event.bubbles) { return !event.defaultPrevented; }
  for (var j = 1; j < path.length; j++) {
    __megi_invoke(path[j], event, false, false);
    if (event.__stop) { return !event.defaultPrevented; }
  }
  return !event.defaultPrevented;
}
function __megi_addEventListener(type, callback, capture) {
  if (!this.__megi_listeners) { this.__megi_listeners = {}; }
  var list = this.__megi_listeners[type];
  if (!list) { list = []; this.__megi_listeners[type] = list; }
  list.push({ callback: callback, capture: capture === true });
}
function __megi_removeEventListener(type, callback) {
  var list = this.__megi_listeners && this.__megi_listeners[type];
  if (!list) { return; }
  for (var i = 0; i < list.length; i++) {
    if (list[i] && list[i].callback === callback) { list[i] = null; return; }
  }
}
function __megi_dispatchEvent(event) {
  if (!event.target) { event.target = this; }
  return __megi_dispatch(this, event);
}
function __megi_click() {
  return __megi_dispatch(this, __megi_mouseEvent(this, "click", true, true));
}
function __megi_initNode(node) {
  if (!node || node.__megi_ready) { return node; }
  node.__megi_ready = true;
  node.addEventListener = __megi_addEventListener;
  node.removeEventListener = __megi_removeEventListener;
  node.dispatchEvent = __megi_dispatchEvent;
  node.click = __megi_click;
  node.appendChild = __megi_appendChild;
  node.insertBefore = __megi_insertBefore;
  node.removeChild = __megi_removeChild;
  node.setAttribute = __megi_setAttribute;
  node.getAttribute = __megi_getAttribute;
  node.removeAttribute = __megi_removeAttribute;
  node.hasAttribute = function (name) { return this.getAttribute(name) !== null; };
  node.matches = __megi_matches;
  node.closest = function (selector) {
    var current = this;
    while (current && current.nodeType === 1) {
      if (current.matches(selector)) { return current; }
      current = current.parentNode;
    }
    return null;
  };
  return node;
}
function __megi_walkNodes(root, callback) {
  var node = root.firstChild;
  while (node) {
    callback(node);
    __megi_walkNodes(node, callback);
    node = node.nextSibling;
  }
}
function setTimeout(callback, delay) {
  return __megi_scheduleTimer(callback, delay, false);
}
function setInterval(callback, delay) {
  return __megi_scheduleTimer(callback, delay, true);
}
function clearTimeout(id) { __megi_clearTimer(id); }
function clearInterval(id) { __megi_clearTimer(id); }
function __megi_runNextTimer() {
  var callback = __megi_nextTimer();
  if (callback === undefined) { return false; }
  try {
    if (callback.call) { callback.call(window); } else { callback(); }
  } catch (error) { __megi_reportError(error); }
  return true;
}
var document = __megi_document_object;
document.getElementById = __getElementById;
document.querySelector = __querySelector;
document.createElement = function (tag) {
  return __megi_initNode(__megi_createElement(tag));
};
document.createTextNode = function (text) {
  return __megi_initNode(__megi_createTextNode(text));
};
document.getElementsByTagName = function (tag) {
  var out = [];
  var wanted = String(tag).toLowerCase();
  __megi_walkNodes(this.documentElement, function (node) {
    if (node.nodeType === 1 &&
        (wanted === "*" || node.tagName.toLowerCase() === wanted)) {
      out.push(node);
    }
  });
  return out;
};
document.getElementsByClassName = function (name) {
  var out = [];
  __megi_walkNodes(this.documentElement, function (node) {
    if (node.nodeType === 1 &&
        (node.className || "").split(" ").indexOf(name) !== -1) {
      out.push(node);
    }
  });
  return out;
};
document.querySelectorAll = function (selector) {
  var out = [];
  __megi_walkNodes(this.documentElement, function (node) {
    if (node.nodeType === 1 && node.matches(selector)) { out.push(node); }
  });
  return out;
};
document.addEventListener = __megi_addEventListener;
document.removeEventListener = __megi_removeEventListener;
document.dispatchEvent = __megi_dispatchEvent;
document.readyState = "complete";
document.currentScript = null;
document.defaultView = window;
document.location = __megi_location;
document.URL = __megi_location.href;
window.addEventListener = __megi_addEventListener;
window.removeEventListener = __megi_removeEventListener;
window.dispatchEvent = __megi_dispatchEvent;
window.setTimeout = setTimeout;
window.setInterval = setInterval;
window.clearTimeout = clearTimeout;
window.clearInterval = clearInterval;
window.location = __megi_location;
window.document = document;
globalThis.document = document;
if (typeof window.name !== "string") { window.name = ""; }
for (var __megi_i = 0; __megi_i < __megi_nodes.length; __megi_i++) {
  __megi_initNode(__megi_nodes[__megi_i]);
}
for (var __megi_c = 0; __megi_c < __megi_collections.length; __megi_c++) {
  var __megi_col = __megi_collections[__megi_c];
  __megi_col.item = function (index) { return this[index]; };
  __megi_col.forEach = function (callback) {
    for (var i = 0; i < this.length; i++) { callback(this[i], i, this); }
  };
}
for (var __megi_s = 0; __megi_s < __megi_style_objects.length; __megi_s++) {
  var __megi_style = __megi_style_objects[__megi_s];
  __megi_style.setProperty = function (name, value) {
    __megi_styleSet(this, name, value);
  };
  __megi_style.getPropertyValue = function (name) {
    return __megi_styleGet(this, name);
  };
  __megi_style.removeProperty = function (name) {
    __megi_styleSet(this, name, "");
  };
}
"#;
