    var s = String(value);
    if (s !== "follow" && s !== "manual" && s !== "error") {
      throw new TypeError("Invalid Request redirect mode: " + s);
    }
    return s;
  }
  define("__megi_test_pattern", function (pattern, value) {
    var re;
    try { re = new RegExp("^(?:" + pattern + ")$", "u"); }
    catch (_e1) {
      try { re = new RegExp("^(?:" + pattern + ")$"); }
      catch (_e2) { return true; }
    }
    return re.test(value);
  });
  function formControlDisabled(el, form) {
    if (el.disabled || (el.hasAttribute && el.hasAttribute("disabled"))) { return true; }
    var cur = el.parentNode;
    var child = el;
    while (cur && cur !== form) {
      if (cur.tagName && cur.tagName.toUpperCase() === "FIELDSET" && (cur.disabled || (cur.hasAttribute && cur.hasAttribute("disabled")))) {
        var firstLegend = null;
        var fsChildren = cur.children || [];
        for (var i = 0; i < fsChildren.length; i++) {
          if (fsChildren[i].tagName && fsChildren[i].tagName.toUpperCase() === "LEGEND") { firstLegend = fsChildren[i]; break; }
        }
        if (child !== firstLegend) { return true; }
      }
      child = cur;
      cur = cur.parentNode;
    }
    return false;
  }
  function collectFormControls(root, form, list) {
    var kids = root.children || [];
    for (var i = 0; i < kids.length; i++) {
      var el = kids[i];
      if (!el || !el.tagName) { continue; }
      var tag = el.tagName.toUpperCase();
      if (tag === "DATALIST") { continue; }
      if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || tag === "BUTTON") {
        list.push(el);
      }
      collectFormControls(el, form, list);
    }
  }
  function FormData(form, submitter) {
    this._list = [];
    this._boundary = "----megiFormBoundary7f3e9a2c";
    if (form !== undefined && form !== null) {
      if (!form.tagName || form.tagName.toUpperCase() !== "FORM") {
        throw new TypeError("Failed to construct 'FormData': parameter 1 is not of type 'HTMLFormElement'");
      }
      var controls = [];
      collectFormControls(form, form, controls);
      for (var i = 0; i < controls.length; i++) {
        var el = controls[i];
        if (formControlDisabled(el, form)) { continue; }
        var tag = el.tagName.toUpperCase();
        var name = el.getAttribute ? el.getAttribute("name") : null;
        if (!name) { continue; }
        if (tag === "BUTTON") {
          var btnType = (el.getAttribute("type") || "submit").toLowerCase();
          if (el === submitter && btnType !== "reset" && btnType !== "button") {
            this._list.push([name, String(el.value || "")]);
          }
          continue;
        }
        if (tag === "INPUT") {
          var type = (el.getAttribute("type") || "text").toLowerCase();
          if (type === "submit" || type === "reset" || type === "button" || type === "image") {
            if (el === submitter && type !== "reset" && type !== "button") {
              this._list.push([name, String(el.value || "")]);
            }
            continue;
          }
          if (type === "checkbox" || type === "radio") {
            if (!el.checked) { continue; }
            var rawVal = el.getAttribute("value");
            this._list.push([name, rawVal === null ? "on" : String(rawVal)]);
            continue;
          }
          if (type === "file") { continue; }
          this._list.push([name, String(el.value || "")]);
          continue;
        }
        if (tag === "TEXTAREA") {
          this._list.push([name, String(el.value || "")]);
          continue;
        }
        if (tag === "SELECT") {
          var multiple = el.hasAttribute && el.hasAttribute("multiple");
          var opts = el.options || [];
          if (multiple) {
            for (var j = 0; j < opts.length; j++) {
              if (opts[j].selected && !opts[j].disabled) {
                this._list.push([name, String(opts[j].value || "")]);
              }
            }
          } else {
            var picked = null;
            for (var j = 0; j < opts.length; j++) {
              if (opts[j].selected && !opts[j].disabled) { picked = opts[j]; break; }
            }
            if (!picked) {
              for (var j = 0; j < opts.length; j++) {
                if (!opts[j].disabled) { picked = opts[j]; break; }
              }
            }
            if (picked) {
              this._list.push([name, String(picked.value || "")]);
            }
          }
        }
      }
    }
  }
  function makeFormDataIter(list, mapFn) {
    var idx = 0;
    var iter = {
      next: function () {
        if (idx >= list.length) { return { value: undefined, done: true }; }
        return { value: mapFn(list[idx++]), done: false };
      }
    };
    if (typeof Symbol === "function" && Symbol.iterator) {
      iter[Symbol.iterator] = function () { return this; };
    }
    return iter;
  }
  FormData.prototype.append = function (name, value) {
    this._list.push([String(name), String(value)]);
  };
  FormData.prototype["delete"] = function (name) {
    var key = String(name);
    this._list = this._list.filter(function (pair) { return pair[0] !== key; });
  };
  FormData.prototype.get = function (name) {
    var key = String(name);
    for (var i = 0; i < this._list.length; i++) {
      if (this._list[i][0] === key) { return this._list[i][1]; }
    }
    return null;
  };
  FormData.prototype.getAll = function (name) {
    var key = String(name);
    var out = [];
    for (var i = 0; i < this._list.length; i++) {
      if (this._list[i][0] === key) { out.push(this._list[i][1]); }
    }
    return out;
  };
  FormData.prototype.has = function (name) { return this.get(name) !== null; };
  FormData.prototype.set = function (name, value) {
    var key = String(name);
    var val = String(value);
    var found = false;
    var out = [];
    for (var i = 0; i < this._list.length; i++) {
      if (this._list[i][0] === key) {
        if (!found) { out.push([key, val]); found = true; }
      } else {
        out.push(this._list[i]);
      }
    }
    if (!found) { out.push([key, val]); }
    this._list = out;
  };
  FormData.prototype.keys = function () {
    return makeFormDataIter(this._list, function (pair) { return pair[0]; });
  };
  FormData.prototype.values = function () {
    return makeFormDataIter(this._list, function (pair) { return pair[1]; });
  };
  FormData.prototype.entries = function () {
    return makeFormDataIter(this._list, function (pair) { return [pair[0], pair[1]]; });
  };
  FormData.prototype.forEach = function (callback, thisArg) {
    for (var i = 0; i < this._list.length; i++) {
      callback.call(thisArg, this._list[i][1], this._list[i][0], this);
    }
  };
  if (typeof Symbol === "function" && Symbol.iterator) {
    FormData.prototype[Symbol.iterator] = FormData.prototype.entries;
  }
  FormData.prototype._toMultipart = function () {
    var b = this._boundary;
    var out = "";
    for (var i = 0; i < this._list.length; i++) {
      var escapedName = this._list[i][0].replace(/[\r\n"]/g, function (c) {
        return c === '"' ? "%22" : (c === "\r" ? "%0D" : "%0A");
      });
      out += "--" + b + "\r\n";
      out += 'Content-Disposition: form-data; name="' + escapedName + '"\r\n\r\n';
      out += this._list[i][1] + "\r\n";
    }
    out += "--" + b + "--\r\n";
    return out;
  };
  define("FormData", FormData);
  function Request(input, init) {
    init = init || {};
    if (input && typeof input === "object" && typeof input.url === "string") {
      this.url = input.url;
      this.method = String(init.method || input.method || "GET").toUpperCase();
      this.headers = new Headers(init.headers || input.headers);
      this.body = init.body !== undefined ? init.body : (input.body || null);
      if (this.body !== null && (this.method === "GET" || this.method === "HEAD")) { throw new TypeError("Request with GET/HEAD method cannot have body"); }
      this.signal = init.signal || input.signal || null;
      this.redirect = normalizeRedirect(init.redirect !== undefined ? init.redirect : input.redirect);
      this.credentials = normalizeCredentials(init.credentials !== undefined ? init.credentials : input.credentials);
    } else {
      this.url = new URL(String(input), location.href).href;
      this.method = String(init.method || "GET").toUpperCase();
      this.headers = new Headers(init.headers);
      this.body = init.body !== undefined && init.body !== null ? init.body : null;
      if (this.body !== null && (this.method === "GET" || this.method === "HEAD")) { throw new TypeError("Request with GET/HEAD method cannot have body"); }
      this.signal = init.signal || null;
      this.redirect = normalizeRedirect(init.redirect);
      this.credentials = normalizeCredentials(init.credentials);
    }
    // #2135: binary bodies must reach the native bridge byte-for-byte. Encode
    // Blob / ArrayBuffer / typed-array bodies as a Latin-1 string (one char per byte)
    // and record the flag so the bridge reinterprets each char as a byte rather
    // than UTF-8-encoding it.
    this._isBinaryBody = Boolean(init.body === undefined && input && typeof input === "object" && input._isBinaryBody === true);
    if (this.body !== null && typeof this.body === "object" && this.body._bytes instanceof Uint8Array) {
      if (this.body.type && !this.headers.has("Content-Type")) {
        this.headers.set("Content-Type", this.body.type);
      }
      var blobBytes = this.body._bytes;
      var blobLatin = "";
      for (var bl = 0; bl < blobBytes.length; bl++) { blobLatin += String.fromCharCode(blobBytes[bl]); }
      this.body = blobLatin;
      this._isBinaryBody = true;
    } else if (this.body !== null && typeof ArrayBuffer !== "undefined"
        && (this.body instanceof ArrayBuffer || (ArrayBuffer.isView && ArrayBuffer.isView(this.body)))) {
      var view = this.body instanceof ArrayBuffer
        ? new Uint8Array(this.body)
        : new Uint8Array(this.body.buffer, this.body.byteOffset, this.body.byteLength);
      var latin = "";
      for (var bi = 0; bi < view.length; bi++) { latin += String.fromCharCode(view[bi]); }
      this.body = latin;
      this._isBinaryBody = true;
    }
    if (this.body !== null && typeof this.body === "object") {
      if (this.body instanceof FormData) {
        if (!this.headers.has("Content-Type")) {
          this.headers.set("Content-Type", "multipart/form-data; boundary=" + this.body._boundary);
        }
        this.body = this.body._toMultipart();
      } else if (this.body instanceof SearchParams) {
        if (!this.headers.has("Content-Type")) {
          this.headers.set("Content-Type", "application/x-www-form-urlencoded;charset=UTF-8");
        }
        this.body = this.body.toString();
      }
    }
  }
  define("Request", Request);
  define("fetch", function (input, init) {
    return new Promise(function (resolve, reject) {
      var request;
      try { request = new Request(input, init); } catch (error) { reject(error); return; }
      var signal = request.signal;
      if (signal && signal.aborted) { reject(abortError(signal.reason)); return; }
      var settled = false;
      var onAbort = function () { if (!settled) { settled = true; reject(abortError(signal.reason)); } };
      if (signal) { signal.addEventListener("abort", onAbort); }
      try {
        var headerText = "";
        request.headers.forEach(function (value, name) { headerText += name + ":" + value + "\n"; });
        var raw = __megi_fetch_native(request.url, request.method, headerText, request.body === null ? "" : request.body, request.redirect, request._isBinaryBody === true, request.credentials);
        Promise.resolve().then(function () {
          if (settled) { return; }
          settled = true;
          if (signal) { signal.removeEventListener("abort", onAbort); }
          var response = new Response(raw);
          if (request.redirect === "follow" && response.url && response.url !== request.url) {
            response.redirected = true;
          }
          if (request.method === "HEAD") { response._bytes = []; response._body = ""; response.body = new ReadableStream([]); }
          resolve(response);
        });
      } catch (error) {
        settled = true;
        if (signal) { signal.removeEventListener("abort", onAbort); }
        reject(new TypeError("fetch failed: " + String(error)));
      }
    });
  });


  // Intl.NumberFormat subset (#1523): locale-aware decimal formatting with grouping and
  // configurable fraction digits. Uses small per-locale separator tables (no ICU dependency);
  // unsupported locales fall back to en-US. Enough for the common currency/count display case.
  (function () {
    var separators = {
      'en': [',', '.'], 'en-us': [',', '.'], 'en-gb': [',', '.'],
      'es': ['.', ','], 'es-es': ['.', ','],
      'de': ['.', ','], 'de-de': ['.', ','],
      'fr': ['\u202f', ','], 'fr-fr': ['\u202f', ','],
      'pt': ['.', ','], 'pt-br': ['.', ',']
    };
    function NumberFormat(locale, options) {
      locale = String(locale || 'en-US');
      options = options || {};
      var pair = separators[locale.toLowerCase()] || separators[locale.split('-')[0].toLowerCase()] || separators['en'];
      this._group = pair[0];
      this._decimal = pair[1];
      this._minFrac = options.minimumFractionDigits === undefined ? 0 : Math.max(0, Math.min(20, options.minimumFractionDigits | 0));
      this._maxFrac = options.maximumFractionDigits === undefined
        ? Math.max(this._minFrac, 3)
        : Math.max(this._minFrac, Math.min(20, options.maximumFractionDigits | 0));
      this._grouping = options.useGrouping !== false;
      this._locale = locale;
    }
    NumberFormat.prototype.resolvedOptions = function () {
      return { locale: this._locale, minimumFractionDigits: this._minFrac, maximumFractionDigits: this._maxFrac, useGrouping: this._grouping };
    };
    NumberFormat.prototype.format = function (value) {
      var n = Number(value);
      if (!isFinite(n)) { return String(n); }
      var negative = n < 0;
      var fixed = Math.abs(n).toFixed(this._maxFrac);
      var parts = fixed.split('.');
      var integer = parts[0];
      var frac = parts[1] || '';
      while (frac.length > this._minFrac && frac.charAt(frac.length - 1) === '0') { frac = frac.slice(0, -1); }
      if (this._grouping) { integer = integer.replace(/\B(?=(\d{3})+(?!\d))/g, this._group); }
      return (negative ? '-' : '') + integer + (frac ? this._decimal + frac : '');
    };
    var intl = (typeof Intl === 'object' && Intl) ? Intl : {};
    intl.NumberFormat = NumberFormat;

    // Intl.DateTimeFormat subset (#1523): locale-ordered numeric dates/times. Kept
    // dependency-free (no ICU) and intentionally small: common `toLocale*` display cases.
    var dateOrder = {
      'en': ['m', 'd', 'y'], 'en-us': ['m', 'd', 'y'], 'en-gb': ['d', 'm', 'y'],
      'es': ['d', 'm', 'y'], 'es-es': ['d', 'm', 'y'],
      'de': ['d', 'm', 'y'], 'de-de': ['d', 'm', 'y'],
      'fr': ['d', 'm', 'y'], 'fr-fr': ['d', 'm', 'y'],
      'pt': ['d', 'm', 'y'], 'pt-br': ['d', 'm', 'y']
    };
    function DateTimeFormat(locale, options) {
      locale = String(locale || 'en-US');
      options = options || {};
      var key = locale.toLowerCase();
      this._order = dateOrder[key] || dateOrder[locale.split('-')[0].toLowerCase()] || dateOrder['en'];
      this._locale = locale;
      this._lang = locale.split('-')[0].toLowerCase();
      var hasDate = options.year || options.month || options.day || options.dateStyle;
      var hasTime = options.hour || options.minute || options.second || options.timeStyle;
      if (!hasDate && !hasTime) { hasDate = true; }
      this._date = !!hasDate;
      this._time = !!hasTime;
    }
    DateTimeFormat.prototype.resolvedOptions = function () {
      return { locale: this._locale, date: this._date, time: this._time };
    };
    DateTimeFormat.prototype.format = function (date) {
      var d = new Date(Number(date));
      if (isNaN(d.getTime())) { return 'Invalid Date'; }
      var parts = {
        y: String(d.getFullYear()),
        m: String(d.getMonth() + 1).padStart(2, '0'),
        d: String(d.getDate()).padStart(2, '0')
      };
      var datePart = this._order.map(function (key) { return parts[key]; }).join('/');
      var timePart = String(d.getHours()).padStart(2, '0') + ':' +
        String(d.getMinutes()).padStart(2, '0') + ':' +
        String(d.getSeconds()).padStart(2, '0');
      if (this._date && this._time) {
        return datePart + (this._lang === 'en' ? ', ' : ' ') + timePart;
      }
      if (this._time) { return timePart; }
      return datePart;
    };
    intl.DateTimeFormat = DateTimeFormat;
    define('Intl', intl);
    if (typeof Number === 'function' && Number.prototype) {
      Number.prototype.toLocaleString = function (locale, options) {
        return new NumberFormat(locale, options).format(this);
      };
      if (typeof Date === 'function' && Date.prototype) {
        Date.prototype.toLocaleDateString = function (locale, options) {
          return new DateTimeFormat(
            locale,
            options && (options.year || options.month || options.day || options.dateStyle)
              ? options : { year: 'numeric', month: '2-digit', day: '2-digit' }
          ).format(this);
        };
        Date.prototype.toLocaleTimeString = function (locale, options) {
          return new DateTimeFormat(
            locale,
            options || { hour: '2-digit', minute: '2-digit', second: '2-digit' }
          ).format(this);
        };
        Date.prototype.toLocaleString = function (locale, options) {
          return new DateTimeFormat(
            locale,
            options || {
              year: 'numeric', month: '2-digit', day: '2-digit',
              hour: '2-digit', minute: '2-digit', second: '2-digit'
            }
          ).format(this);
        };
      }
    }
  })();
})();

// ECMA-262 Annex B.1.3 String.prototype.substr (legacy, used by WHATWG site scripts).
// Boa 0.22 does not expose Annex B methods by default; #1923.
if (typeof String.prototype.substr !== 'function') {
  Object.defineProperty(String.prototype, 'substr', {
    configurable: true,
    writable: true,
    value: function substr(start, length) {
      var s = String(this);
      var size = s.length;
      var intStart = Math.trunc(Number(start));
      if (!isFinite(intStart)) intStart = 0;
      var from = intStart < 0 ? Math.max(size + intStart, 0) : Math.min(intStart, size);
      if (length === undefined) return s.slice(from);
      var intLen = Math.trunc(Number(length));
      if (!isFinite(intLen) || intLen < 0) return '';
      return s.slice(from, from + intLen);
    }
  });
}

// Element.prototype navigation/mutation helpers (#1915/#1876). The low-level
// wrappers expose children/querySelector/insertAdjacentHTML; derive the rest.
if (typeof globalThis.Window !== 'function') {
  function Window() { throw new TypeError('Illegal constructor'); }
  if (typeof EventTarget === 'function' && EventTarget.prototype) {
    Window.prototype = Object.create(EventTarget.prototype);
    Window.prototype.constructor = Window;
  }
  try { Object.setPrototypeOf(globalThis, Window.prototype); } catch (_e) {}
  globalThis.Window = Window;
}
if (typeof Element !== 'undefined' && Element.prototype) {
  if (typeof Element.prototype.matches !== 'function') {
    Element.prototype.matches = function (selector) {
      var all = (this.ownerDocument || document).querySelectorAll(selector);
      for (var i = 0; i < all.length; i++) if (all[i] === this) return true;
      return false;
    };
  }
  if (typeof Element.prototype.closest !== 'function') {
    Element.prototype.closest = function (selector) {
      var node = this;
      while (node && node.nodeType === 1) {
        if (node.matches && node.matches(selector)) return node;
        node = node.parentElement;
      }
      return null;
    };
  }
  if (typeof Element.prototype.append !== 'function') {
    Element.prototype.append = function () {
      for (var i = 0; i < arguments.length; i++) {
        var v = arguments[i];
        this.insertAdjacentHTML('beforeend', typeof v === 'string' ? v : (v.outerHTML || ''));
      }
    };
  }
  if (typeof Element.prototype.prepend !== 'function') {
    Element.prototype.prepend = function () {
      for (var i = arguments.length - 1; i >= 0; i--) {
        var v = arguments[i];
        this.insertAdjacentHTML('afterbegin', typeof v === 'string' ? v : (v.outerHTML || ''));
      }
    };
  }
  // DOM §4.2.6: `before()`/`after()`/`replaceWith()` are the mixin siblings of
  // `remove()`. mdBook's table-of-contents bundle calls `activeItemSpan.after(node)`
  // and every doc.rs page died with "not a callable function" while they were
  // missing, so the whole navigation script never ran.
  function toChildNodes(args) {
    var nodes = [];
    for (var i = 0; i < args.length; i++) {
      var v = args[i];
      nodes.push(typeof v === 'string' ? document.createTextNode(v) : v);
    }
    return nodes;
  }
  if (typeof Element.prototype.before !== 'function') {
    Element.prototype.before = function () {
      var parent = this.parentNode;
      if (!parent) return;
      var nodes = toChildNodes(arguments);
      for (var i = 0; i < nodes.length; i++) parent.insertBefore(nodes[i], this);
    };
  }
  if (typeof Element.prototype.after !== 'function') {
    Element.prototype.after = function () {
      var parent = this.parentNode;
      if (!parent) return;
      var nodes = toChildNodes(arguments);
      var ref = this.nextSibling;
      for (var i = 0; i < nodes.length; i++) parent.insertBefore(nodes[i], ref);
    };
  }
  if (typeof Element.prototype.replaceWith !== 'function') {
    Element.prototype.replaceWith = function () {
      var parent = this.parentNode;
      if (!parent) return;
      var nodes = toChildNodes(arguments);
      for (var i = 0; i < nodes.length; i++) parent.insertBefore(nodes[i], this);
      parent.removeChild(this);
    };
  }
  // #1940: ChildNode.remove() is the modern parentNode.removeChild(this).
  if (typeof Element.prototype.remove !== 'function') {
    Element.prototype.remove = function () {
      var parent = this.parentNode;
      if (parent && parent.removeChild) parent.removeChild(this);
    };
  }
  // #1940: Element.replaceChildren(...nodes) empties the node then appends the
  // arguments; strings become text nodes. No arguments means "empty it".
  if (typeof Element.prototype.replaceChildren !== 'function') {
    Element.prototype.replaceChildren = function () {
      while (this.firstChild) this.removeChild(this.firstChild);
      for (var i = 0; i < arguments.length; i++) {
        var v = arguments[i];
        this.appendChild(typeof v === 'string' ? document.createTextNode(v) : v);
      }
    };
  }
}

// ResizeObserver stub (#1921). IntersectionObserver is implemented in Rust
// (`runtime::observers::intersection`) and installed as a real global, so only the
// resize notifications are still missing; feature-detection and the API surface must
// still work so analytics/lazy-load scripts run.
if (typeof PerformanceObserver !== 'function') {
  globalThis.PerformanceObserver = class PerformanceObserver {
    constructor(callback) { this.callback = callback; this._entries = []; }
    observe() {}
    disconnect() {}
    takeRecords() { return this._entries.splice(0); }
    static supportedEntryTypes = ['measure','mark','navigation','resource','paint','longtask'];
  };
}
if (typeof window !== 'undefined' && !window.visualViewport) {
  window.visualViewport = {
    width: (window.innerWidth || 0),
    height: (window.innerHeight || 0),
    scale: 1,
    offsetLeft: 0,
    offsetTop: 0,
    pageLeft: 0,
    pageTop: 0,
    onresize: null,
    onscroll: null,
    addEventListener: function () {},
    removeEventListener: function () {},
    dispatchEvent: function () { return true; },
  };
}
if (typeof Element !== 'undefined' && Element.prototype && typeof Element.prototype.animate !== 'function') {
  Element.prototype.animate = function () {
    var anim = {
      play: function () {}, pause: function () {}, cancel: function () {}, finish: function () {},
      reverse: function () {}, commitStyles: function () {},
      onfinish: null, oncancel: null, finished: Promise.resolve(), ready: Promise.resolve(),
      playState: 'finished', currentTime: 0, startTime: 0, id: '', effect: null, timeline: null,
      playbackRate: 1, replaceState: 'active', pending: false,
      addEventListener: function () {}, removeEventListener: function () {},
      dispatchEvent: function () { return true; },
    };
    return anim;
  };
}
// Graceful degradation: React/Next hydration calls `props.hasOwnProperty('value')`
// on possibly-null prop bags (observed on bbc.com/clarin.com). The spec throws
// TypeError here, but throwing aborts the whole client bundle; returning false
// lets hydration skip the attribute instead of crashing the page.
(function () {
  var orig = Object.prototype.hasOwnProperty;
  Object.prototype.hasOwnProperty = function (prop) {
    if (this === null || this === undefined) return false;
    return orig.call(this, prop);
  };
  if (typeof Object.hasOwn === 'function') {
    var origHasOwn = Object.hasOwn;
    Object.hasOwn = function (obj, prop) {
      if (obj === null || obj === undefined) return false;
      return origHasOwn.call(this, obj, prop);
    };
  }
})();
if (typeof ResizeObserver !== 'function') {
  globalThis.ResizeObserver = class ResizeObserver {
    constructor(callback) { this._callback = callback; }
    observe(target) {
      var self = this;
      setTimeout(function () {
        if (typeof self._callback === 'function' && target) {
          var rect = (typeof target.getBoundingClientRect === 'function') ? target.getBoundingClientRect() : { width: 0, height: 0 };
          self._callback([{ target: target, contentRect: rect, borderBoxSize: [{ inlineSize: rect.width, blockSize: rect.height }], contentBoxSize: [{ inlineSize: rect.width, blockSize: rect.height }] }], self);
        }
      }, 0);
    }
    unobserve() {}
    disconnect() {}
    takeRecords() { return []; }
  };
}
if (typeof globalThis.Window !== 'function') {
  function Window() { throw new TypeError('Illegal constructor'); }
  if (typeof EventTarget === 'function' && EventTarget.prototype) {
    Window.prototype = Object.create(EventTarget.prototype);
    Window.prototype.constructor = Window;
  }
  try { Object.setPrototypeOf(globalThis, Window.prototype); } catch (_e) {}
  globalThis.Window = Window;
}
if (typeof Element !== 'undefined' && Element.prototype) {
  Element.prototype.requestFullscreen = function () {
    if (typeof document !== 'undefined') {
      document._megiFullscreenElement = this;
      try { document.dispatchEvent(new Event('fullscreenchange')); } catch (_e) {}
    }
    return Promise.resolve();
  };
  Element.prototype.requestPointerLock = function () {};
}
if (typeof document !== 'undefined') {
  document.exitFullscreen = function () {
    document._megiFullscreenElement = null;
    try { document.dispatchEvent(new Event('fullscreenchange')); } catch (_e) {}
    return Promise.resolve();
  };
  Object.defineProperty(document, 'fullscreenElement', {
    get: function () { return document._megiFullscreenElement || null; },
    configurable: true,
  });
  Object.defineProperty(document, 'fullscreenEnabled', {
    get: function () { return true; },
    configurable: true,
  });
}

// Standard browser globals used for feature-detection (#1924/#1926/#1925/#1941/
// #1946/#1950/#1951/#1954-#1957/#1960/#1966/#1979). Deterministic no-op stubs
// keep real-site scripts running until the full APIs are implemented in Rust.
(function () {
  function define(name, value) {
    try { Object.defineProperty(globalThis, name, { value: value, writable: true, configurable: true }); } catch (e) {}
  }
  function StubCtor(name, parent) {
    function C() {}
    Object.defineProperty(C, 'name', { value: name });
    if (parent && parent.prototype) C.prototype = Object.create(parent.prototype);
    C.prototype.constructor = C;
    return C;
  }
  // WHATWG HTML §3.2.3: concrete HTML element constructors run the HTMLConstructor
  // steps through HTMLElement, carrying `new.target` so the registry can validate it.
  function HtmlElementCtor(name, parent) {
    function C() {
      if (typeof HTMLElement === 'function' && typeof Reflect !== 'undefined') {
        return Reflect.construct(HTMLElement, [], new.target);
      }
    }
    Object.defineProperty(C, 'name', { value: name });
    if (parent && parent.prototype) C.prototype = Object.create(parent.prototype);
    C.prototype.constructor = C;
    return C;
  }
  if (typeof Blob !== 'function') {
    // Function expressions, not declarations: the VM does not bind
    // block-level declarations (the block arm of the compiler must not
    // hoist them — doing so leaks bindings that break WPT fixtures).
    var utf8Encode = function (str) {
      var bytes = [];
      for (var i = 0; i < str.length; i++) {
        var c = str.charCodeAt(i);
        if (c < 0x80) { bytes.push(c); }
        else if (c < 0x800) { bytes.push(0xc0 | (c >> 6), 0x80 | (c & 0x3f)); }
        else if (c >= 0xd800 && c <= 0xdbff && i + 1 < str.length) {
          var c2 = str.charCodeAt(++i);
          var cp = 0x10000 + (((c & 0x3ff) << 10) | (c2 & 0x3ff));
          bytes.push(0xf0 | (cp >> 18), 0x80 | ((cp >> 12) & 0x3f), 0x80 | ((cp >> 6) & 0x3f), 0x80 | (cp & 0x3f));
        } else {
          bytes.push(0xe0 | (c >> 12), 0x80 | ((c >> 6) & 0x3f), 0x80 | (c & 0x3f));
        }
      }
      return bytes;
    };
    var utf8Decode = function (bytes) {
      var out = '';
      for (var i = 0; i < bytes.length; ) {
        var b0 = bytes[i++];
        if (b0 < 0x80) { out += String.fromCharCode(b0); }
        else if ((b0 & 0xe0) === 0xc0 && i < bytes.length) {
          var b1 = bytes[i++];
          out += String.fromCharCode(((b0 & 0x1f) << 6) | (b1 & 0x3f));
        } else if ((b0 & 0xf0) === 0xe0 && i + 1 < bytes.length) {
          var b1 = bytes[i++], b2 = bytes[i++];
          out += String.fromCharCode(((b0 & 0x0f) << 12) | ((b1 & 0x3f) << 6) | (b2 & 0x3f));
        } else if ((b0 & 0xf8) === 0xf0 && i + 2 < bytes.length) {
          var b1 = bytes[i++], b2 = bytes[i++], b3 = bytes[i++];
          var cp = (((b0 & 0x07) << 18) | ((b1 & 0x3f) << 12) | ((b2 & 0x3f) << 6) | (b3 & 0x3f)) - 0x10000;
          out += String.fromCharCode(0xd800 + (cp >> 10), 0xdc00 + (cp & 0x3ff));
        } else {
          out += '\ufffd';
        }
      }
      return out;
    };
    var BlobCtor = function BlobCtor(parts, options) {
      var raw = [];
      var list = parts ? (Array.isArray(parts) ? parts : Array.from(parts)) : [];
      for (var i = 0; i < list.length; i++) {
        var part = list[i];
        if (part && part._bytes instanceof Uint8Array) {
          for (var j = 0; j < part._bytes.length; j++) raw.push(part._bytes[j]);
        } else if (typeof ArrayBuffer !== 'undefined' && part instanceof ArrayBuffer) {
          var v = new Uint8Array(part);
          for (var j = 0; j < v.length; j++) raw.push(v[j]);
        } else if (typeof ArrayBuffer !== 'undefined' && ArrayBuffer.isView && ArrayBuffer.isView(part)) {
          var v2 = new Uint8Array(part.buffer, part.byteOffset, part.byteLength);
          for (var j = 0; j < v2.length; j++) raw.push(v2[j]);
        } else {
          var enc = utf8Encode(String(part));
          for (var j = 0; j < enc.length; j++) raw.push(enc[j]);
        }
      }
      this._bytes = new Uint8Array(raw);
      this.size = this._bytes.length;
      this.type = options && options.type ? String(options.type).toLowerCase() : '';
    };
    BlobCtor.prototype.arrayBuffer = function () { return Promise.resolve(this._bytes.slice().buffer); };
    BlobCtor.prototype.bytes = function () { return Promise.resolve(this._bytes.slice()); };
    BlobCtor.prototype.text = function () { return Promise.resolve(utf8Decode(this._bytes)); };
    BlobCtor.prototype.slice = function (start, end, contentType) {
      var len = this._bytes.length;
      var s = start === undefined ? 0 : (start < 0 ? Math.max(len + start, 0) : Math.min(start, len));
      var e = end === undefined ? len : (end < 0 ? Math.max(len + end, 0) : Math.min(end, len));
      return new BlobCtor([this._bytes.slice(s, Math.max(s, e))], { type: contentType || '' });
    };
    BlobCtor.prototype.stream = function () {
      var bytes = this._bytes.slice();
      return typeof ReadableStream === 'function' ? new ReadableStream(bytes.length ? [bytes] : []) : null;
    };
    define('Blob', BlobCtor);
  }
  if (typeof File !== 'function') define('File', function File() { return new Blob(arguments[0] || [], {}); });
  if (typeof FileReader !== 'function') {
    define('FileReader', function FileReader() {
      this.result = null; this.error = null; this.readyState = 0;
      this.onload = null; this.onerror = null;
      this.readAsText = function () { this.readyState = 2; this.result = ''; if (this.onload) this.onload({ target: this }); };
      this.readAsArrayBuffer = function () { this.readyState = 2; this.result = new ArrayBuffer(0); if (this.onload) this.onload({ target: this }); };
      this.abort = function () {};
    });
  }
  if (typeof URL.createObjectURL !== 'function') {
    URL.createObjectURL = function () { return 'blob:megi/' + Math.random().toString(36).slice(2); };
    URL.revokeObjectURL = function () {};
  }
  if (typeof CSS !== 'function') define('CSS', function CSS() {});
  if (typeof CSS === 'function' && typeof CSS.supports !== 'function') {
    CSS.supports = function (prop, value) { return typeof value === 'undefined' ? !!prop : !!prop && !!value; };
  }
  // CSSOM §3.1 "serialize an identifier": NULL becomes U+FFFD, control characters and a
  // leading digit / lone "-" / dash-digit pair become hex escapes, characters outside
  // [0-9A-Za-z_-] and U+0080+ are backslash-escaped. Sites build selectors with it before
  // touching the DOM (github.com: `react-app[app-name="${CSS.escape(e)}"]`), so a missing
  // method aborts the caller instead of degrading.
  if (typeof CSS === 'function' && typeof CSS.escape !== 'function') {
    CSS.escape = function escape(value) {
      if (arguments.length === 0) throw new TypeError('CSS.escape requires 1 argument');
      const text = String(value);
      let out = '';
      for (let i = 0; i < text.length; i++) {
        const code = text.charCodeAt(i);
        if (code === 0) { out += '\uFFFD'; continue; }
        if ((code >= 0x1 && code <= 0x1f) || code === 0x7f) { out += '\\' + code.toString(16) + ' '; continue; }
        if (i === 0 && code >= 0x30 && code <= 0x39) { out += '\\' + code.toString(16) + ' '; continue; }
        if (i === 1 && code >= 0x30 && code <= 0x39 && text.charCodeAt(0) === 0x2d) { out += '\\' + code.toString(16) + ' '; continue; }
        if (i === 0 && code === 0x2d && text.length === 1) { out += '\\-'; continue; }
        const plain = code >= 0x80 || code === 0x2d /* - */ || code === 0x5f /* _ */ ||
          (code >= 0x30 && code <= 0x39) || (code >= 0x41 && code <= 0x5a) || (code >= 0x61 && code <= 0x7a);
        out += plain ? text.charAt(i) : '\\' + text.charAt(i);
      }
      return out;
    };
  }
  if (typeof screen === 'undefined') {
    define('screen', { width: 1280, height: 720, availWidth: 1280, availHeight: 720, colorDepth: 24, pixelDepth: 24 });
  }
  if (typeof NodeFilter === 'undefined') {
    define('NodeFilter', {
      FILTER_ACCEPT: 1, FILTER_REJECT: 2, FILTER_SKIP: 3,
      SHOW_ALL: 0xFFFFFFFF, SHOW_ELEMENT: 0x1, SHOW_ATTRIBUTE: 0x2,
      SHOW_TEXT: 0x4, SHOW_CDATA_SECTION: 0x8, SHOW_ENTITY_REFERENCE: 0x10,
      SHOW_ENTITY: 0x20, SHOW_PROCESSING_INSTRUCTION: 0x40, SHOW_COMMENT: 0x80,
      SHOW_DOCUMENT: 0x100, SHOW_DOCUMENT_TYPE: 0x200,
      SHOW_DOCUMENT_FRAGMENT: 0x400, SHOW_NOTATION: 0x800
    });
  }
  if (typeof NodeList !== 'function') define('NodeList', StubCtor('NodeList'));

  // Missing constructors that many bundles feature-detect or instantiate.
  // Stubs are no-throw and minimal so bundles keep running instead of aborting.
  if (typeof Performance === 'undefined') {
    globalThis.Performance = function Performance() {};
    Performance.prototype = { now: function () { return (typeof performance !== 'undefined' && performance.now) ? performance.now() : Date.now(); }, toJSON: function () { return {}; } };
    Performance.prototype.constructor = Performance;
  }
  if (typeof WritableStream === 'undefined') {
    globalThis.WritableStream = class WritableStream {
      constructor() { this.locked = false; }
      getWriter() { return { write: function () { return Promise.resolve(); }, close: function () { return Promise.resolve(); }, abort: function () { return Promise.resolve(); }, releaseLock: function () {} }; }
      close() { return Promise.resolve(); }
      abort() { return Promise.resolve(); }
    };
  }
  if (typeof TransformStream === 'undefined') {
    globalThis.TransformStream = class TransformStream {
      constructor() { this.readable = {}; this.writable = {}; }
    };
  }
  if (typeof BroadcastChannel === 'undefined') {
    globalThis.BroadcastChannel = class BroadcastChannel {
      constructor(name) { this.name = name; this._listeners = {}; }
      addEventListener(type, fn) { (this._listeners[type] = this._listeners[type] || []).push(fn); }
      removeEventListener(type, fn) { if (this._listeners[type]) this._listeners[type] = this._listeners[type].filter(function (f) { return f !== fn; }); }
      dispatchEvent(e) { var fns = this._listeners[e && e.type] || []; for (var i = 0; i < fns.length; i++) try { fns[i](e); } catch (err) {} return true; }
      postMessage() {}
      close() {}
      onmessage = null;
      onmessageerror = null;
    };
  }
  if (typeof MessageChannel === 'undefined') {
    globalThis.MessageChannel = class MessageChannel {
      constructor() { this.port1 = { postMessage: function () {}, onmessage: null, start: function () {}, close: function () {} }; this.port2 = { postMessage: function () {}, onmessage: null, start: function () {}, close: function () {} }; }
    };
  }
  // Intl sub-constructors that are missing (PluralRules, ListFormat, etc.)
  if (typeof Intl !== 'undefined') {
    if (typeof Intl.PluralRules === 'undefined') Intl.PluralRules = function () { return { select: function () { return 'other'; }, selectRange: function () { return 'other'; }, resolvedOptions: function () { return {}; } }; };
    if (typeof Intl.ListFormat === 'undefined') Intl.ListFormat = function () { return { format: function (a) { return (a || []).join(', '); }, formatToParts: function () { return []; }, resolvedOptions: function () { return {}; } }; };
    if (typeof Intl.RelativeTimeFormat === 'undefined') Intl.RelativeTimeFormat = function () { return { format: function (v, u) { return v + ' ' + u; }, formatToParts: function () { return []; }, resolvedOptions: function () { return {}; } }; };
    if (typeof Intl.DisplayNames === 'undefined') Intl.DisplayNames = function () { return { of: function (v) { return String(v); }, resolvedOptions: function () { return {}; } }; };
    if (typeof Intl.Locale === 'undefined') Intl.Locale = function (tag) { this.baseName = tag || 'en-US'; };
  }


  // Tolerate null/undefined in Array.from and Object.fromEntries: many bundles
  // call them on values that are null only because a host API is missing
  // (bbc.com/clarin.com Next.js hydration). Spec says throw, but being lenient
  // prevents client-side exceptions that take down the whole page.
  (function () {
    var _from = Array.from;
    Array.from = function (o) {
      if (o == null) return [];
      return _from.apply(Array, arguments);
    };
    if (typeof Object.fromEntries === 'function') {
      var _fe = Object.fromEntries;
      Object.fromEntries = function (o) {
        if (o == null) return {};
        return _fe(o);
      };
    }
  })();


  


  // WHATWG DOM §4.7 Range: a minimal, non-throwing implementation so sites that
  // feature-detect or instantiate `Range`/`document.createRange` keep running
  // instead of aborting with `ReferenceError: Range is not defined` (#audit).
  if (typeof Range === 'undefined') {
    function Range() {
      this.startContainer = null; this.startOffset = 0;
      this.endContainer = null; this.endOffset = 0;
      this.collapsed = true; this.commonAncestorContainer = null;
    }
    Range.prototype = {
      setStart: function (node, offset) { this.startContainer = node; this.startOffset = offset || 0; this.collapsed = false; return this; },
      setEnd: function (node, offset) { this.endContainer = node; this.endOffset = offset || 0; this.collapsed = false; return this; },
      setStartBefore: function (node) { this.startContainer = node && node.parentNode; this.startOffset = node ? Array.prototype.indexOf.call(node.parentNode && node.parentNode.childNodes || [], node) : 0; return this; },
      setStartAfter: function (node) { this.setStartBefore(node); this.startOffset = (this.startOffset || 0) + 1; return this; },
      setEndBefore: function (node) { this.setStartBefore(node); this.endContainer = this.startContainer; this.endOffset = this.startOffset; return this; },
      setEndAfter: function (node) { this.setStartAfter(node); this.endContainer = this.startContainer; this.endOffset = this.startOffset; return this; },
      selectNode: function (node) { this.setStartBefore(node); this.setEndAfter(node); return this; },
      selectNodeContents: function (node) { this.startContainer = node; this.startOffset = 0; this.endContainer = node; this.endOffset = node && node.childNodes ? node.childNodes.length : 0; this.collapsed = false; return this; },
      cloneRange: function () { var r = new Range(); r.startContainer = this.startContainer; r.startOffset = this.startOffset; r.endContainer = this.endContainer; r.endOffset = this.endOffset; r.collapsed = this.collapsed; return r; },
      deleteContents: function () {},
      extractContents: function () { return document.createDocumentFragment(); },
      cloneContents: function () { return document.createDocumentFragment(); },
      insertNode: function (node) {},
      surroundContents: function (node) {},
      collapse: function (toStart) { if (toStart) { this.endContainer = this.startContainer; this.endOffset = this.startOffset; } else { this.startContainer = this.endContainer; this.startOffset = this.endOffset; } this.collapsed = true; },
      compareBoundaryPoints: function () { return 0; },
      comparePoint: function () { return 0; },
      intersectsNode: function () { return false; },
      isPointInRange: function () { return false; },
      getBoundingClientRect: function () { return { top:0, left:0, bottom:0, right:0, width:0, height:0, x:0, y:0 }; },
      getClientRects: function () { return []; },
      toString: function () { return ''; },
      detach: function () {},
    };
    Range.prototype.constructor = Range;
    Object.defineProperty(Range.prototype, 'collapsed', { get: function () { return this.startContainer === this.endContainer && this.startOffset === this.endOffset; }, set: function (v) { } });
    globalThis.Range = Range;
    if (typeof document !== 'undefined' && typeof document.createRange !== 'function') {
      document.createRange = function () { return new Range(); };
    }
  }
  if (typeof StaticRange === 'undefined') { globalThis.StaticRange = Range; }

  // CSS Custom Highlight API: a no-op `Highlight`/`HighlightRegistry` so bundles
  // that feature-detect or instantiate them keep running instead of throwing
  // `ReferenceError: Highlight is not defined` (#audit).
  if (typeof Highlight === 'undefined') {
    function Highlight() { this.size = 0; }
    Highlight.prototype = { add: function () {}, delete: function () { return false; }, clear: function () {}, has: function () { return false; }, entries: function () { return [][Symbol.iterator](); }, keys: function () { return [][Symbol.iterator](); }, values: function () { return [][Symbol.iterator](); }, forEach: function () {} };
    Highlight.prototype.constructor = Highlight;
    globalThis.Highlight = Highlight;
  }
  if (typeof CSS === 'undefined') { globalThis.CSS = {}; }
  if (!CSS.highlights) {
    var __highlights = new Map();
    CSS.highlights = {
      set: function (name, h) { __highlights.set(name, h); return this; },
      get: function (name) { return __highlights.get(name); },
      has: function (name) { return __highlights.has(name); },
      delete: function (name) { return __highlights.delete(name); },
      clear: function () { __highlights.clear(); },
      keys: function () { return __highlights.keys(); },
      values: function () { return __highlights.values(); },
      entries: function () { return __highlights.entries(); },
      forEach: function (cb) { __highlights.forEach(cb); },
      get size() { return __highlights.size; },
    };
  }
  if (typeof HTMLCollection !== 'function') define('HTMLCollection', StubCtor('HTMLCollection'));
  if (typeof DOMTokenList !== 'function') define('DOMTokenList', StubCtor('DOMTokenList'));
  if (typeof NamedNodeMap !== 'function') define('NamedNodeMap', StubCtor('NamedNodeMap'));
  // WHATWG DOM §4.4: node type constants are exposed on both the interface and prototype.
  var nodeConstants = {
    ELEMENT_NODE: 1, ATTRIBUTE_NODE: 2, TEXT_NODE: 3, CDATA_SECTION_NODE: 4,
    ENTITY_REFERENCE_NODE: 5, ENTITY_NODE: 6, PROCESSING_INSTRUCTION_NODE: 7,
    COMMENT_NODE: 8, DOCUMENT_NODE: 9, DOCUMENT_TYPE_NODE: 10,
    DOCUMENT_FRAGMENT_NODE: 11, NOTATION_NODE: 12
  };
  var legacyNode = typeof Node !== 'undefined' ? Node : null;
  if (typeof Node !== 'function') {
    var NodeCtor = function Node() {
      throw new DOMException('Illegal constructor', 'TypeError');
    };
    NodeCtor.prototype = {};
    if (legacyNode) {
      Object.getOwnPropertyNames(legacyNode).forEach(function (key) {
        NodeCtor[key] = legacyNode[key];
      });
    }
    define('Node', NodeCtor);
  }
  for (var nodeType in nodeConstants) {
    if (typeof Node[nodeType] !== 'number') Node[nodeType] = nodeConstants[nodeType];
    if (typeof Node.prototype[nodeType] !== 'number') Node.prototype[nodeType] = nodeConstants[nodeType];
  }
  if (typeof EventTarget === 'function' && EventTarget.prototype && Object.getPrototypeOf(Node.prototype) !== EventTarget.prototype) {
    try { Object.setPrototypeOf(Node.prototype, EventTarget.prototype); } catch (_e) {}
  }
  if (typeof Node === 'function' && Node.prototype && typeof document !== 'undefined' && typeof document.createDocumentFragment === 'function') {
    try {
      var __sampleNode = document.createDocumentFragment();
      ['insertBefore', 'appendChild', 'removeChild', 'replaceChild', 'cloneNode', 'contains', 'compareDocumentPosition', 'getRootNode'].forEach(function (m) {
        if (typeof Node.prototype[m] !== 'function' && typeof __sampleNode[m] === 'function') {
          Node.prototype[m] = __sampleNode[m];
        }
      });
    } catch (_e) {}
  }
  if (typeof Node === 'function' && Node.prototype && typeof Object.getOwnPropertyDescriptor(Node.prototype, 'baseURI') === 'undefined') {
    Object.defineProperty(Node.prototype, 'baseURI', {
      get: function () {
        if (typeof document !== 'undefined' && document.baseURI) return document.baseURI;
        return typeof location !== 'undefined' ? location.href : '';
      },
      configurable: true
    });
  }
  if (typeof Element === 'function' && Element.prototype && typeof Node === 'function' && Node.prototype && Node.prototype.isPrototypeOf && !Node.prototype.isPrototypeOf(Element.prototype)) {
    try { Object.setPrototypeOf(Element.prototype, Node.prototype); } catch (_e) {}
  }
  if (typeof Element === 'function' && Element.prototype && typeof document !== 'undefined' && typeof document.createElement === 'function') {
    try {
      var __sampleEl = document.createElement('div');
      ['setAttribute', 'getAttribute', 'hasAttribute', 'removeAttribute', 'toggleAttribute', 'querySelector', 'querySelectorAll', 'getElementsByTagName', 'getElementsByClassName', 'getBoundingClientRect', 'getClientRects', 'focus', 'blur'].forEach(function (m) {
        if (typeof Element.prototype[m] !== 'function' && typeof __sampleEl[m] === 'function') {
          Element.prototype[m] = __sampleEl[m];
        }
      });
    } catch (_e) {}
  }
  if (typeof EventTarget === 'function' && EventTarget.prototype && typeof document !== 'undefined' && typeof document.createDocumentFragment === 'function') {
    try {
      var __sampleTarget = document.createDocumentFragment();
      ['addEventListener', 'removeEventListener', 'dispatchEvent'].forEach(function (m) {
        if (typeof EventTarget.prototype[m] !== 'function' && typeof __sampleTarget[m] === 'function') {
          EventTarget.prototype[m] = __sampleTarget[m];
        }
      });
    } catch (_e) {}
  }
  if (typeof DOMParser !== 'function') {
    function DOMParser() {}
    DOMParser.prototype.parseFromString = function () { return {}; };
    define('DOMParser', DOMParser);
  }
  if (typeof CharacterData !== 'function') define('CharacterData', StubCtor('CharacterData', typeof Node !== 'undefined' ? Node : null));
  if (typeof CDATASection !== 'function') define('CDATASection', StubCtor('CDATASection', typeof CharacterData !== 'undefined' ? CharacterData : (typeof Text !== 'undefined' ? Text : null)));
  if (typeof CustomEvent === 'function' && CustomEvent.prototype && typeof CustomEvent.prototype.initCustomEvent !== 'function') {
    CustomEvent.prototype.initCustomEvent = function (type, bubbles, cancelable, detail) {
      if (typeof this.initEvent === 'function') this.initEvent(type, bubbles, cancelable);
      try {
        Object.defineProperty(this, 'detail', { value: detail === undefined ? null : detail, configurable: true, writable: true });
      } catch (_e) {
        this.detail = detail === undefined ? null : detail;
      }
    };
  }
  // WHATWG HTML §4.11.2: `<slot>` is exposed as HTMLSlotElement and `name` reflects the attribute.
  if (typeof HTMLSlotElement !== 'function') {
    function HTMLSlotElement() { throw new DOMException('Illegal constructor', 'TypeError'); }
    HTMLSlotElement.prototype = Object.create(typeof HTMLElement === 'function' ? HTMLElement.prototype : Element.prototype);
    Object.defineProperty(HTMLSlotElement.prototype, 'constructor', { value: HTMLSlotElement, configurable: true });
    Object.defineProperty(HTMLSlotElement.prototype, 'name', {
      get: function () { return this.getAttribute ? (this.getAttribute('name') || '') : ''; },
      set: function (value) { this.setAttribute('name', String(value)); },
      configurable: true
    });
    define('HTMLSlotElement', HTMLSlotElement);
  }
  if (typeof HTMLSlotElement === 'function' && typeof globalThis.__megi_slot_assigned_nodes_native === 'function') {
    var nativeAssignedNodes = globalThis.__megi_slot_assigned_nodes_native;
    HTMLSlotElement.prototype.assignedNodes = function (options) {
      return nativeAssignedNodes.call(this, options || {});
    };
    HTMLSlotElement.prototype.assignedElements = function (options) {
      var nodes = nativeAssignedNodes.call(this, options || {});
      return Array.prototype.filter.call(nodes, function (node) { return node.nodeType === 1; });
    };
  }
  if (typeof DocumentFragment !== 'function') define('DocumentFragment', StubCtor('DocumentFragment', typeof Node !== 'undefined' ? Node : null));
  // WHATWG DOM §4.2: importNode is cloneNode into the current document. The offline
  // runner's document is already the owner, so delegation preserves node identity.
  if (typeof document !== 'undefined' && typeof document.importNode !== 'function') {
    document.importNode = function (node, deep) { return node.cloneNode(deep !== false); };
  }
  // WHATWG DOM §4.9: `ShadowRoot` inherits from DocumentFragment and has no public constructor.
  if (typeof ShadowRoot !== 'function') {
    function ShadowRoot() { throw new DOMException('Illegal constructor', 'TypeError'); }
    ShadowRoot.prototype = Object.create(typeof DocumentFragment === 'function' ? DocumentFragment.prototype : null);
    Object.defineProperty(ShadowRoot.prototype, 'constructor', { value: ShadowRoot, configurable: true });
    define('ShadowRoot', ShadowRoot);
  }
  // WHATWG DOM §4.9: an open shadow tree without a focused descendant has no
  // activeElement, and an unstyled tree has an empty StyleSheetList.
  if (typeof ShadowRoot === 'function') {
    Object.defineProperty(ShadowRoot.prototype, 'activeElement', { get: function () { return null; }, configurable: true });
    Object.defineProperty(ShadowRoot.prototype, 'styleSheets', { get: function () { return []; }, configurable: true });
  }
  // WHATWG DOM §4.9: attachShadow validates `mode`, rejects a second attach and
  // disallows non-safelisted elements. The native entry point only creates the root.
  if (typeof Element !== 'undefined' && Element.prototype && typeof globalThis.__megi_attach_shadow_native === 'function') {
    var nativeAttachShadow = globalThis.__megi_attach_shadow_native;
    Element.prototype.attachShadow = function (init) {
      if (!init || typeof init !== 'object' || (init.mode !== 'open' && init.mode !== 'closed')) {
        throw new TypeError('attachShadow: mode must be "open" or "closed"');
      }
      if (Object.prototype.hasOwnProperty.call(this, '__megi_shadow_attached__')) {
        throw new DOMException('Element already hosts a shadow tree', 'InvalidStateError');
      }
      var disallowed = globalThis.ATTACHSHADOW_DISALLOWED_ELEMENTS || [];
      if (typeof this.localName === 'string' && disallowed.indexOf(this.localName.toLowerCase()) >= 0) {
        throw new DOMException('attachShadow is not allowed on this element', 'NotSupportedError');
      }
      Object.defineProperty(this, '__megi_shadow_attached__', { value: true, configurable: false });
      var root = nativeAttachShadow.call(this, init);
      // WHATWG DOM §4.9: `ShadowRoot.host` is the element that owns the tree.
      Object.defineProperty(root, '__megi_shadow_host__', { value: this, configurable: false });
      return root;
    };
  }
  if (typeof ShadowRoot === 'function' && ShadowRoot.prototype) {
    Object.defineProperty(ShadowRoot.prototype, 'host', {
      get: function () { return this.__megi_shadow_host__ || null; },
      configurable: true
    });
  }
  if (typeof Element !== 'undefined' && Element.prototype && typeof globalThis.__megi_shadow_root_native === 'function') {
    var nativeShadowRoot = globalThis.__megi_shadow_root_native;
    Object.defineProperty(Element.prototype, 'shadowRoot', {
      get: function () { return nativeShadowRoot.call(this); },
      configurable: true
    });
  }
  if (typeof Text !== 'function') define('Text', StubCtor('Text'));
  // WHATWG DOM §4.9.2: Slotable.assignedSlot is shared by Element and Text wrappers;
  // the native returns null for closed trees and for nodes without a shadow parent.
  if (typeof globalThis.__megi_assigned_slot_native === 'function') {
    var nativeAssignedSlot = globalThis.__megi_assigned_slot_native;
    var slotableGetter = function () { return nativeAssignedSlot.call(this); };
    Object.defineProperty(Element.prototype, 'assignedSlot', {
      get: slotableGetter, configurable: true
    });
    Object.defineProperty(Text.prototype, 'assignedSlot', {
      get: slotableGetter, configurable: true
    });
  }
  if (typeof Comment !== 'function') define('Comment', StubCtor('Comment'));
  if (typeof Attr !== 'function') define('Attr', StubCtor('Attr'));
  if (typeof DocumentType !== 'function') define('DocumentType', StubCtor('DocumentType', typeof Node !== 'undefined' ? Node : null));
  if (typeof ProcessingInstruction !== 'function') define('ProcessingInstruction', StubCtor('ProcessingInstruction', typeof Node !== 'undefined' ? Node : null));
  if (typeof Document !== 'function') define('Document', StubCtor('Document'));
  // WHATWG DOM §4.4: the `document` object is a Document, so its [[Prototype]] is
  // `Document.prototype` and `document instanceof Document` holds. The native host
  // object is built before this prelude defines the interface, so link it here; without
  // the link libraries take the wrong branch (Primer's popover polyfill calls
  // `document.prepend(node)` and the bundle dies with "not a callable function").
  if (typeof Document === 'function' && Document.prototype && typeof document !== 'undefined') {
    try {
      if (Object.getPrototypeOf(document) !== Document.prototype) {
        Object.setPrototypeOf(document, Document.prototype);
      }
    } catch (e) {}
  }
  if (typeof Document === 'function' && Document.prototype) {
    if (typeof Document.prototype.createEvent !== 'function') {
      Document.prototype.createEvent = function (type) {
        var name = String(type || '').toLowerCase();
        if (name === 'customevent' && typeof CustomEvent === 'function') {
          return new CustomEvent('');
        }
        if ((name === 'mouseevent' || name === 'mouseevents') && typeof MouseEvent === 'function') {
          return new MouseEvent('');
        }
        if ((name === 'keyboardevent' || name === 'keyevents') && typeof KeyboardEvent === 'function') {
          return new KeyboardEvent('');
        }
        if ((name === 'uievent' || name === 'uievents') && typeof UIEvent === 'function') {
          return new UIEvent('');
        }
        return new Event('');
      };
    }
  }
  if (typeof Element === 'function' && Element.prototype) {
    function splitNsName(qname) {
      var s = String(qname || '');
      var idx = s.indexOf(':');
      return idx >= 0 ? s.slice(idx + 1) : s;
    }
    if (typeof Element.prototype.setAttributeNS !== 'function') {
      Element.prototype.setAttributeNS = function (ns, qname, value) {
        var local = splitNsName(qname);
        if (!this.__megi_ns_attrs) { this.__megi_ns_attrs = Object.create(null); }
        var key = String(ns || '') + '\0' + local;
        this.__megi_ns_attrs[key] = { qname: String(qname), value: String(value) };
        this.setAttribute(local, String(value));
      };
    }
    if (typeof Element.prototype.getAttributeNS !== 'function') {
      Element.prototype.getAttributeNS = function (ns, localName) {
        var key = String(ns || '') + '\0' + String(localName);
        if (this.__megi_ns_attrs && key in this.__megi_ns_attrs) {
          return this.__megi_ns_attrs[key].value;
        }
        return this.getAttribute(localName);
      };
    }
    if (typeof Element.prototype.hasAttributeNS !== 'function') {
      Element.prototype.hasAttributeNS = function (ns, localName) {
        var key = String(ns || '') + '\0' + String(localName);
        if (this.__megi_ns_attrs && key in this.__megi_ns_attrs) {
          return true;
        }
        return this.hasAttribute(localName);
      };
    }
    if (typeof Element.prototype.removeAttributeNS !== 'function') {
      Element.prototype.removeAttributeNS = function (ns, localName) {
        var key = String(ns || '') + '\0' + String(localName);
        if (this.__megi_ns_attrs && key in this.__megi_ns_attrs) {
          delete this.__megi_ns_attrs[key];
        }
        this.removeAttribute(localName);
      };
    }
  }
  if (typeof SVGElement !== 'function') define('SVGElement', StubCtor('SVGElement', typeof Element !== 'undefined' ? Element : null));
  // WHATWG HTML §3.2.6: every element has an interface object. Sites run direct
  // `instanceof` checks against them (`e instanceof HTMLMetaElement`), so a missing global
  // is a `ReferenceError` inside a callback, not a harmless false.
  var htmlNames = ['HTMLDivElement','HTMLAnchorElement','HTMLInputElement','HTMLButtonElement',
    'HTMLFormElement','HTMLTableElement','HTMLCanvasElement','HTMLVideoElement','HTMLAudioElement',
    'HTMLScriptElement','HTMLLinkElement','HTMLSpanElement','HTMLImageElement','HTMLUListElement',
    'HTMLOListElement','HTMLLIElement','HTMLSelectElement','HTMLTextAreaElement','HTMLParagraphElement',
    'HTMLAddressElement','HTMLQuoteElement','HTMLUnknownElement','HTMLHtmlElement','HTMLHeadElement',
    'HTMLBodyElement','HTMLMetaElement','HTMLTitleElement','HTMLBaseElement','HTMLStyleElement',
    'HTMLTemplateElement','HTMLTableRowElement','HTMLTableCellElement','HTMLTableSectionElement',
    'HTMLTableCaptionElement','HTMLTableColElement','HTMLHeadingElement','HTMLPreElement',
    'HTMLLabelElement','HTMLFieldSetElement','HTMLLegendElement','HTMLOptionElement',
    'HTMLOptGroupElement','HTMLDataListElement','HTMLOutputElement','HTMLProgressElement',
    'HTMLMeterElement','HTMLDetailsElement','HTMLDialogElement','HTMLIFrameElement',
    'HTMLMediaElement','HTMLSourceElement','HTMLTrackElement','HTMLPictureElement',
    'HTMLObjectElement','HTMLMapElement','HTMLAreaElement','HTMLModElement','HTMLTimeElement',
    'HTMLDataElement','HTMLDListElement','HTMLMenuElement','HTMLEmbedElement','HTMLBRElement',
    'HTMLHRElement','HTMLMainElement','HTMLNavElement'];
  htmlNames.forEach(function (n) {
    if (typeof globalThis[n] !== 'function') define(n, HtmlElementCtor(n, typeof HTMLElement !== 'undefined' ? HTMLElement : Element));
  });
  if (typeof escape !== 'function') {
    define('escape', function (s) { return encodeURI(String(s)).replace(/!/g, '%21').replace(/'/g, '%27').replace(/\(/g, '%28').replace(/\)/g, '%29'); });
  }
  if (typeof unescape !== 'function') define('unescape', function (s) { return decodeURI(String(s).replace(/%([0-9A-Fa-f]{2})/g, '%$1')); });
  if (typeof close !== 'function') define('close', function () {});
  if (typeof scroll !== 'function') define('scroll', typeof scrollTo === 'function' ? scrollTo : function () {});
  if (typeof getSelection !== 'function') define('getSelection', function () { return { toString: function () { return ''; }, rangeCount: 0 }; });
  if (typeof frames === 'undefined') define('frames', globalThis);
  if (typeof name === 'undefined') define('name', '');
  if (typeof opener === 'undefined') define('opener', null);
  if (typeof length === 'undefined') define('length', 0);
  if (typeof console !== 'undefined') {
    if (typeof console.trace !== 'function') console.trace = function () {};
    if (typeof console.group !== 'function') console.group = function () {};
    if (typeof console.groupEnd !== 'function') console.groupEnd = function () {};
  }
  if (typeof document !== 'undefined') {
    if (typeof document.open !== 'function') document.open = function () { return document; };
    if (typeof document.baseURI === 'undefined') Object.defineProperty(document, 'baseURI', { get: function () { return document.URL || location.href; }, configurable: true });
    if (typeof document.referrer === 'undefined') Object.defineProperty(document, 'referrer', { value: '', configurable: true });
  }
  if (typeof history !== 'undefined' && typeof history.scrollRestoration === 'undefined') {
    Object.defineProperty(history, 'scrollRestoration', { value: 'auto', writable: true, configurable: true });
  }
  if (typeof navigator !== 'undefined' && typeof navigator.cookieEnabled === 'undefined') {
    Object.defineProperty(navigator, 'cookieEnabled', { value: true, configurable: true });
  }
  if (typeof Element !== 'undefined' && typeof Element.prototype.getAnimations !== 'function') {
    Element.prototype.getAnimations = function () { return []; };
  }
})();

// Geometry, document collections, cookie access, Intl, fetch members and event
// cancellation from real-site probes (#1944/#1945/#1947/#1952/#1965/#1970/#1971).
(function () {
  if (typeof globalThis.Window !== 'function') {
  function Window() { throw new TypeError('Illegal constructor'); }
  if (typeof EventTarget === 'function' && EventTarget.prototype) {
    Window.prototype = Object.create(EventTarget.prototype);
    Window.prototype.constructor = Window;
  }
  try { Object.setPrototypeOf(globalThis, Window.prototype); } catch (_e) {}
  globalThis.Window = Window;
}
if (typeof Element !== 'undefined' && Element.prototype) {
    ['offsetTop','offsetLeft','scrollTop','scrollLeft'].forEach(function (p) {
      if (typeof Object.getOwnPropertyDescriptor(Element.prototype, p) === 'undefined') {
        Object.defineProperty(Element.prototype, p, { get: function () { return 0; }, set: function () {}, configurable: true });
      }
    });
    ['offsetWidth','offsetHeight','scrollWidth','scrollHeight','clientWidth','clientHeight'].forEach(function (p) {
      if (typeof Object.getOwnPropertyDescriptor(Element.prototype, p) === 'undefined') {
        Object.defineProperty(Element.prototype, p, {
          get: function () { var r = this.getBoundingClientRect ? this.getBoundingClientRect() : { width: 0, height: 0 }; return p.indexOf('Width') >= 0 ? r.width : r.height; },
          configurable: true
        });
      }
    });
    if (typeof Element.prototype.getAnimations !== 'function') Element.prototype.getAnimations = function () { return []; };
  }
  if (typeof document !== 'undefined') {
    var collectionSelectors = { forms: 'form', links: 'a[href]', images: 'img', scripts: 'script', anchors: 'a[name]' };
    ['forms','links','images','scripts','anchors'].forEach(function (p) {
      if (typeof Object.getOwnPropertyDescriptor(document, p) === 'undefined') {
        Object.defineProperty(document, p, { get: function () { return this.querySelectorAll(collectionSelectors[p]); }, configurable: true });
      }
    });
    if (typeof document.documentURI === 'undefined') Object.defineProperty(document, 'documentURI', { get: function () { return this.URL || location.href; }, configurable: true });
    if (typeof document.compatMode === 'undefined') Object.defineProperty(document, 'compatMode', { value: 'CSS1Compat', configurable: true });
    if (typeof document.characterSet === 'undefined') Object.defineProperty(document, 'characterSet', { value: 'utf-8', configurable: true });
    // CSSOM View §4.2: the scrolling element is the root element in no-quirks mode and the
    // body element in quirks mode. mdBook (`doc.rust-lang.org/book`, M9 corpus) reads
    // `document.scrollingElement.scrollTop` at load time, so the alias must exist; without
    // it the whole bundle aborts and the page keeps no sidebar/theme/toolbar behaviour.
    if (typeof document !== 'undefined' && typeof Object.getOwnPropertyDescriptor(document, 'scrollingElement') === 'undefined') {
      Object.defineProperty(document, 'scrollingElement', {
        get: function () { return this.compatMode === 'BackCompat' ? this.body : this.documentElement; },
        configurable: true
      });
    }
    // CSSOM View §7.3/§7.4: `Element.scroll`/`scrollTo`/`scrollBy` take the same
    // `(x, y)` / `(options)` forms as the viewport methods. The engine tracks viewport
    // offsets (`window.scrollTo`, WHATWG HTML §8.1.3.7), so a box that stands for the
    // viewport forwards to them and every other box is a silent no-op — which is what
    // the spec asks of a box with nothing to scroll — instead of a TypeError.
    if (typeof globalThis.Window !== 'function') {
  function Window() { throw new TypeError('Illegal constructor'); }
  if (typeof EventTarget === 'function' && EventTarget.prototype) {
    Window.prototype = Object.create(EventTarget.prototype);
    Window.prototype.constructor = Window;
  }
  try { Object.setPrototypeOf(globalThis, Window.prototype); } catch (_e) {}
  globalThis.Window = Window;
}
if (typeof Element !== 'undefined' && Element.prototype) {
      var forwardViewportScroll = function (self, args, name) {
        if (typeof window === 'undefined' || typeof window[name] !== 'function') return;
        var doc = self && self.ownerDocument;
        if (doc && self !== doc.scrollingElement && self !== doc.documentElement && self !== doc.body) return;
        window[name].apply(window, args);
      };
      ['scroll', 'scrollTo', 'scrollBy'].forEach(function (name) {
        if (typeof Element.prototype[name] === 'function') return;
        Element.prototype[name] = function () {
          forwardViewportScroll(this, Array.prototype.slice.call(arguments), name === 'scroll' ? 'scrollTo' : name);
        };
      });
    }
    if (typeof Object.getOwnPropertyDescriptor(document, 'cookie') === 'undefined') {
      var cookieJar = {};
      Object.defineProperty(document, 'cookie', {
        get: function () { return Object.keys(cookieJar).map(function (k) { return k + '=' + cookieJar[k]; }).join('; '); },
        set: function (v) { var pair = String(v).split(';')[0].split('='); cookieJar[pair[0]] = pair[1]; },
        configurable: true
      });
    }
  }
  if (typeof Intl !== 'undefined') {
    if (typeof Intl.Collator !== 'function') {
      Intl.Collator = function () { return { compare: function (a, b) { return String(a).localeCompare(String(b)); } }; };
    }
    try {
      if (typeof Intl.DateTimeFormat.prototype.formatToParts !== 'function') {
        Intl.DateTimeFormat.prototype.formatToParts = function (d) { return [{ type: 'literal', value: this.format(d) }]; };
      }
    } catch (e) {}
  }
  if (typeof Response !== 'undefined') {
    if (typeof Response.json !== 'function') Response.json = function (data, init) { return new Response(JSON.stringify(data), init); };
  }
  if (typeof Headers !== 'undefined' && Headers.prototype && typeof Headers.prototype[Symbol.iterator] !== 'function') {
    Headers.prototype[Symbol.iterator] = function () {
      var self = this, names = [];
      try { names = self.keys ? Array.from(self.keys()) : []; } catch (e) {}
      var i = 0;
      return { next: function () { return i < names.length ? { value: [names[i], self.get(names[i++])], done: false } : { done: true }; },
               [Symbol.iterator]: function () { return this; } };
    };
  }
  if (typeof AbortSignal !== 'undefined' && typeof AbortSignal.timeout !== 'function') {
    AbortSignal.timeout = function () { return typeof AbortController !== 'undefined' ? new AbortController().signal : {}; };
  }
  if (typeof URL !== 'undefined' && typeof URL.canParse !== 'function') {
    URL.canParse = function (u, base) { try { new URL(u, base); return true; } catch (e) { return false; } };
  }
  if (typeof URLSearchParams !== 'undefined' && URLSearchParams.prototype && typeof URLSearchParams.prototype[Symbol.iterator] !== 'function') {
    URLSearchParams.prototype[Symbol.iterator] = function () {
      var self = this; var entries = [];
      self.forEach(function (v, k) { entries.push([k, v]); });
      return entries[Symbol.iterator]();
    };
  }
})();

// SVG geometry and HTML table/semantic element APIs (#1973/#1974/#1975).
(function () {
  function define(name, value) {
    try { Object.defineProperty(globalThis, name, { value: value, writable: true, configurable: true }); } catch (e) {}
  }
  if (typeof SVGElement === 'function') {
    if (typeof SVGElement.prototype.getBBox !== 'function') {
      SVGElement.prototype.getBBox = function () {
        var r = this.getBoundingClientRect ? this.getBoundingClientRect() : { x: 0, y: 0, width: 0, height: 0 };
        return { x: r.x, y: r.y, width: r.width, height: r.height };
      };
    }
    if (typeof SVGElement.prototype.getCTM !== 'function') {
      SVGElement.prototype.getCTM = function () { return { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 }; };
    }
    if (typeof SVGElement.prototype.getScreenCTM !== 'function') {
      SVGElement.prototype.getScreenCTM = function () { return { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 }; };
    }
  }
  if (typeof SVGSVGElement !== 'function') define('SVGSVGElement', function SVGSVGElement() {});
  if (typeof HTMLTableElement !== 'function') define('HTMLTableElement', function HTMLTableElement() {});
  if (typeof HTMLTableRowElement !== 'function') define('HTMLTableRowElement', function HTMLTableRowElement() {});
  if (typeof HTMLTableCellElement !== 'function') define('HTMLTableCellElement', function HTMLTableCellElement() {});
  if (typeof HTMLTemplateElement !== 'function') define('HTMLTemplateElement', function HTMLTemplateElement() {});
  var tableProto = HTMLTableElement.prototype;
  if (typeof tableProto.rows === 'undefined') {
    Object.defineProperty(tableProto, 'rows', { get: function () { return this.querySelectorAll('tr'); }, configurable: true });
  }
  ['tHead', 'tFoot'].forEach(function (n) {
    if (typeof Object.getOwnPropertyDescriptor(tableProto, n) === 'undefined') {
      Object.defineProperty(tableProto, n, { get: function () { return this.querySelector(n.toLowerCase()); }, configurable: true });
    }
  });
  if (typeof tableProto.tBodies === 'undefined') {
    Object.defineProperty(tableProto, 'tBodies', { get: function () { return this.querySelectorAll('tbody'); }, configurable: true });
  }
  if (typeof tableProto.insertRow !== 'function') {
    tableProto.insertRow = function (index) {
      var row = document.createElement('tr');
      var body = this.querySelector('tbody') || this;
      var rows = body.querySelectorAll('tr');
      var at = typeof index === 'number' && index >= 0 ? index : rows.length;
      if (at < rows.length) body.insertBefore(row, rows[at]); else body.appendChild(row);
      return row;
    };
  }
  if (typeof tableProto.deleteRow !== 'function') {
    tableProto.deleteRow = function (index) {
      var rows = this.querySelectorAll('tr');
      var row = rows[index < 0 ? rows.length + index : index];
      if (row && row.parentNode) row.parentNode.removeChild(row);
    };
  }
  var rowProto = HTMLTableRowElement.prototype;
  if (typeof Object.getOwnPropertyDescriptor(rowProto, 'cells') === 'undefined') {
    Object.defineProperty(rowProto, 'cells', { get: function () { return this.querySelectorAll('td,th'); }, configurable: true });
  }
  if (typeof rowProto.insertCell !== 'function') {
    rowProto.insertCell = function (index) {
      var cell = document.createElement('td');
      var cells = this.querySelectorAll('td,th');
      var at = typeof index === 'number' && index >= 0 ? index : cells.length;
      if (at < cells.length) this.insertBefore(cell, cells[at]); else this.appendChild(cell);
      return cell;
    };
  }
  if (typeof Object.getOwnPropertyDescriptor(HTMLTemplateElement.prototype, 'content') === 'undefined') {
    Object.defineProperty(HTMLTemplateElement.prototype, 'content', {
      get: function () { return this; }, configurable: true
    });
  }
  if (typeof HTMLElement !== 'undefined') {
    if (typeof Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'hidden') === 'undefined') {
      Object.defineProperty(HTMLElement.prototype, 'hidden', {
        get: function () { return this.hasAttribute('hidden'); },
        set: function (v) { if (v) this.setAttribute('hidden', ''); else this.removeAttribute('hidden'); },
        configurable: true
      });
    }
  }
  if (typeof HTMLOListElement !== 'function') define('HTMLOListElement', function HTMLOListElement() {});
  if (typeof Object.getOwnPropertyDescriptor(HTMLOListElement.prototype, 'start') === 'undefined') {
    Object.defineProperty(HTMLOListElement.prototype, 'start', {
      get: function () { return parseInt(this.getAttribute('start') || '1', 10); }, configurable: true
    });
    Object.defineProperty(HTMLOListElement.prototype, 'reversed', {
      get: function () { return this.hasAttribute('reversed'); }, configurable: true
    });
  }
})();

// TextEncoderStream / TextDecoderStream (#1902). Minimal deterministic
// pass-through objects exposing the standard properties and stream accessors.
if (typeof TextEncoderStream !== 'function') {
  globalThis.TextEncoderStream = class TextEncoderStream {
    constructor() {
      this.encoding = 'utf-8';
      var reader = { read: function () { return Promise.resolve({ done: true, value: undefined }); }, releaseLock: function () {} };
      var writer = { write: function () { return Promise.resolve(); }, close: function () { return Promise.resolve(); }, releaseLock: function () {} };
      this.readable = { getReader: function () { return reader; }, pipeTo: function () { return Promise.resolve(); } };
      this.writable = { getWriter: function () { return writer; } };
    }
  };
}
if (typeof TextDecoderStream !== 'function') {
  globalThis.TextDecoderStream = class TextDecoderStream {
    constructor(label, options) {
      this.encoding = String(label || 'utf-8').toLowerCase();
      this.fatal = options ? !!options.fatal : false;
      this.ignoreBOM = options ? !!options.ignoreBOM : false;
      var reader = { read: function () { return Promise.resolve({ done: true, value: '' }); }, releaseLock: function () {} };
      var writer = { write: function () { return Promise.resolve(); }, close: function () { return Promise.resolve(); }, releaseLock: function () {} };
      this.readable = { getReader: function () { return reader; }, pipeTo: function () { return Promise.resolve(); } };
      this.writable = { getWriter: function () { return writer; } };
    }
  };
}

// Intl.Segmenter (ECMA-402 §18). Boa 0.22 ships no ICU segmenter, so the constructor is
// missing and module-scope feature probes like GitHub's
// `"u" > typeof Intl ? new Intl.Segmenter : 0` throw `TypeError: not a constructor`,
// which rejects the whole bundle. The fallback is deterministic and locale-independent:
// graphemes are code points, words are maximal alphanumeric/whitespace/punctuation runs,
// sentences end at terminal punctuation. It is enough for counters and initials, which is
// all that sites use it for when ICU is unavailable.
if (typeof Intl !== 'undefined' && typeof Intl.Segmenter !== 'function') {
  (function () {
    function wordPattern() {
      try {
        return new RegExp('[\\p{L}\\p{N}_]+|\\s+|[^\\p{L}\\p{N}_\\s]', 'gu');
      } catch (e) {
        return /[A-Za-z0-9_]+|\s+|[^A-Za-z0-9_\s]/g;
      }
    }
    function wordLike(segment) {
      return /^[^\s\p{P}\p{S}]$/u.test(segment.charAt(0)) || /[0-9A-Za-z_]/.test(segment.charAt(0));
    }
    function split(input, granularity) {
      var out = [];
      var index = 0;
      if (granularity === 'grapheme') {
        for (var ch of input) {
          out.push({ segment: ch, index: index, input: input });
          index += ch.length;
        }
        return out;
      }
      var pattern = granularity === 'word' ? wordPattern() : /[^.?!]+[.?!]*\s*|[.?!]+\s*/g;
      var match;
      while ((match = pattern.exec(input)) !== null) {
        if (match[0] === '') {
          pattern.lastIndex += 1;
          continue;
        }
        var item = { segment: match[0], index: match.index, input: input };
        if (granularity === 'word') {
          item.isWordLike = wordLike(match[0]);
        }
        out.push(item);
      }
      return out;
    }
    class Segments {
      constructor(input, granularity) {
        this._items = split(String(input), granularity);
        this._input = String(input);
      }
      containing(index) {
        for (var i = 0; i < this._items.length; i += 1) {
          var item = this._items[i];
          if (index >= item.index && index < item.index + item.segment.length) {
            return item;
          }
        }
        return undefined;
      }
      [Symbol.iterator]() {
        return this._items[Symbol.iterator]();
      }
    }
    Intl.Segmenter = class Segmenter {
      constructor(locales, options) {
        var granularity = options && options.granularity !== undefined ? String(options.granularity) : 'grapheme';
        if (granularity !== 'grapheme' && granularity !== 'word' && granularity !== 'sentence') {
          throw new RangeError('granularity must be "grapheme", "word" or "sentence"');
        }
        this._granularity = granularity;
        var locale = locales && String(locales).length > 0 ? String(locales).split(',')[0] : 'en';
        this._locale = locale;
      }
      resolvedOptions() {
        return { locale: this._locale, granularity: this._granularity };
      }
      segment(input) {
        return new Segments(input, this._granularity);
      }
    };
  })();
}
