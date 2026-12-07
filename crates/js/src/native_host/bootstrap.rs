//! JavaScript bootstrap installed by [`super::DocumentRealm::bind_document`].
//!
//! It defines the realm's `EventTarget` subset (WHATWG DOM §2.9: capture,
//! at-target, bubble, inline `on<event>` handlers) and the timer API (WHATWG
//! HTML §8.1.7) on top of the native callbacks. Keeping it in JS lets the Rust
//! side stay a thin host: the dispatch path is the realm's own object graph.

/// EventTarget + timer prelude, evaluated once per binding.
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
  if (target !== document && target !== window) { path.push(document); }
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
document.body = __body();
document.addEventListener = __megi_addEventListener;
document.removeEventListener = __megi_removeEventListener;
document.dispatchEvent = __megi_dispatchEvent;
window.addEventListener = __megi_addEventListener;
window.removeEventListener = __megi_removeEventListener;
window.dispatchEvent = __megi_dispatchEvent;
window.document = document;
globalThis.document = document;
for (var __megi_i = 0; __megi_i < __megi_nodes.length; __megi_i++) {
  var __megi_node = __megi_nodes[__megi_i];
  __megi_node.addEventListener = __megi_addEventListener;
  __megi_node.removeEventListener = __megi_removeEventListener;
  __megi_node.dispatchEvent = __megi_dispatchEvent;
  __megi_node.click = __megi_click;
}
"#;
