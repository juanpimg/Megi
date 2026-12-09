// EventTarget, Event and inline handlers for the native realm.
//
// WHATWG DOM §2.9: dispatch builds the propagation path (target, ancestors,
// document, window), runs capture listeners from the root down, the target's
// listeners, then bubble listeners back up. Listeners are stored on the target
// object itself so the Rust bridge only supplies DOM accessors.
function Event(type, init) {
  this.type = String(type);
  this.bubbles = !!(init && init.bubbles);
  this.cancelable = !!(init && init.cancelable);
  this.composed = !!(init && init.composed);
  this.target = null;
  this.currentTarget = null;
  this.eventPhase = 0;
  this.defaultPrevented = false;
  this.isTrusted = false;
  this.timeStamp = 0;
  this.__stop = false;
  this.__immediate = false;
  this.__passive = false;
  if (init) {
    for (var key in init) {
      if (key !== "bubbles" && key !== "cancelable" && key !== "composed") {
        this[key] = init[key];
      }
    }
  }
}
Event.prototype.preventDefault = function () {
  if (this.cancelable && !this.__passive) { this.defaultPrevented = true; }
};
Event.prototype.stopPropagation = function () { this.__stop = true; };
Event.prototype.stopImmediatePropagation = function () {
  this.__stop = true;
  this.__immediate = true;
};
function CustomEvent(type, init) { Event.call(this, type, init); }
CustomEvent.prototype = Object.create(Event.prototype);
CustomEvent.prototype.constructor = CustomEvent;

function __megi_reportError(error) {
  var message = error && error.message ? error.message : String(error);
  console.error(message);
}
function __megi_invoke(target, event, capture, atTarget) {
  event.currentTarget = target;
  event.eventPhase = atTarget ? 2 : (capture ? 1 : 3);
  var list = target.__megi_listeners && target.__megi_listeners[event.type];
  if (list) {
    for (var i = 0; i < list.length; i++) {
      var entry = list[i];
      if (entry && (atTarget || entry.capture === capture)) {
        if (entry.once) { list[i] = null; }
        event.__passive = entry.passive;
        try {
          if (entry.callback.call) { entry.callback.call(target, event); }
          else { entry.callback(event); }
        } catch (error) { __megi_reportError(error); }
        event.__passive = false;
        if (event.__immediate) { return; }
      }
    }
  }
  var inline = target["on" + event.type];
  if ((!capture || atTarget) && typeof inline === "function") {
    try { inline.call(target, event); } catch (error) { __megi_reportError(error); }
  }
}
function __megi_dispatch(target, event) {
  var path = [];
  var node = target;
  while (node) { path.push(node); node = node.parentNode; }
  if (target !== document && target !== window && path[path.length - 1] !== document) {
    path.push(document);
  }
  if (target !== window) { path.push(window); }
  event.target = target;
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
function __megi_addEventListener(type, callback, options) {
  if (!this.__megi_listeners) { this.__megi_listeners = {}; }
  var list = this.__megi_listeners[type];
  if (!list) { list = []; this.__megi_listeners[type] = list; }
  var capture = options === true || !!(options && options.capture === true);
  for (var i = 0; i < list.length; i++) {
    if (list[i] && list[i].callback === callback && list[i].capture === capture) { return; }
  }
  list.push({
    callback: callback,
    capture: capture,
    once: !!(options && options.once),
    passive: !!(options && options.passive)
  });
}
function __megi_removeEventListener(type, callback, options) {
  var list = this.__megi_listeners && this.__megi_listeners[type];
  if (!list) { return; }
  var capture = options === true || !!(options && options.capture === true);
  for (var i = 0; i < list.length; i++) {
    if (list[i] && list[i].callback === callback && list[i].capture === capture) {
      list[i] = null;
      return;
    }
  }
}
function __megi_dispatchEvent(event) {
  if (!event.target) { event.target = this; }
  return __megi_dispatch(this, event);
}
// requestAnimationFrame/cancelAnimationFrame come from the host bridge: they
// use the animation-frame timer family (WHATWG HTML §8.1.7), not setTimeout.
// WHATWG DOM §4.9.3: descendants carrying every requested class token.
function __megi_getElementsByClassName(names) {
  var parts = String(names).split(' ');
  var tokens = [];
  for (var i = 0; i < parts.length; i++) {
    if (parts[i]) { tokens.push(parts[i]); }
  }
  if (!tokens.length) { return []; }
  return this.querySelectorAll('.' + tokens.join('.'));
}
function __megi_closest(selector) {
  var current = this;
  while (current && current.nodeType === 1) {
    if (current.matches(selector)) { return current; }
    current = current.parentNode;
  }
  return null;
}
function __megi_hasAttribute(name) { return this.getAttribute(name) !== null; }
function __megi_toggleAttribute(name, force) {
  var present = this.hasAttribute(name);
  var add = force === undefined ? !present : !!force;
  if (add) { this.setAttribute(name, ""); } else { this.removeAttribute(name); }
  return add;
}
location.toString = function () { return this.href; };
document.URL = location.href;
document.location = location;
document.toString = function () { return this.URL; };
document.defaultView = window;
window.location = location;
window.document = document;
window.getElementsByTagName = function (tag) {
  return document.querySelectorAll(tag);
};
document.getElementsByTagName = function (tag) {
  return this.querySelectorAll(tag);
};
function DocumentFragment() {}
function ShadowRoot() {}
ShadowRoot.prototype = Object.create(DocumentFragment.prototype);
ShadowRoot.prototype.constructor = ShadowRoot;
function __megi_attachShadow(options) {
  var mode = options && options.mode === 'closed' ? 'closed' : 'open';
  if (this.__shadowRoot) {
    throw new Error('NotSupportedError: shadow root already attached');
  }
  var root = document.createDocumentFragment();
  Object.setPrototypeOf(root, ShadowRoot.prototype);
  root.host = this;
  root.mode = mode;
  this.__shadowRoot = root;
  if (mode === 'open') { this.shadowRoot = root; }
  return root;
}
function __megi_tokenError(token) {
  var text = String(token);
  if (text === "" || text.indexOf(" ") !== -1 || text.indexOf("\t") !== -1 || text.indexOf("\n") !== -1) {
    var error = new Error("The token provided must not be empty or contain whitespace");
    error.name = "SyntaxError";
    throw error;
  }
  return text;
}
function __megi_classListContains(token) {
  return __megi_classListOp(this, "contains", __megi_tokenError(token), undefined);
}
function __megi_classListAdd(first, second) {
  if (first !== undefined) { __megi_classListOp(this, "add", __megi_tokenError(first), undefined); }
  if (second !== undefined) { __megi_classListOp(this, "add", __megi_tokenError(second), undefined); }
}
function __megi_classListRemove(first, second) {
  if (first !== undefined) { __megi_classListOp(this, "remove", __megi_tokenError(first), undefined); }
  if (second !== undefined) { __megi_classListOp(this, "remove", __megi_tokenError(second), undefined); }
}
function __megi_classListToggle(token, force) {
  return __megi_classListOp(this, "toggle", __megi_tokenError(token), force);
}
function __megi_item(index) { return this[index]; }
function __megi_querySelector(selector) {
  var all = this.querySelectorAll(selector);
  return all && all.length ? all[0] : null;
}
