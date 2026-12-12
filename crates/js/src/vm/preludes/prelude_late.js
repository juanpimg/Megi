  function Headers(init) {
    this._h = [];
    if (init) {
      if (init instanceof Headers) { this._h = init._h.map(function (p) { return [p[0], p[1]]; }); }
      else if (Array.isArray(init)) { for (var i = 0; i < init.length; i++) { this.append(init[i][0], init[i][1]); } }
      else if (typeof init.forEach === "function") { var self = this; init.forEach(function (v, k) { self.append(k, v); }); }
      else { for (var key in init) { if (Object.prototype.hasOwnProperty.call(init, key)) { this.append(key, init[key]); } } }
    }
  }
  // Header names/values are serialized as `name:value\n` lines for the native side, so a CR,
  // LF or NUL inside either field would forge extra headers (or a colon inside the name would
  // re-split it). Validate at the boundary, like the fetch spec's header-name/header-value
  // grammar (#664).
  function headerName(value) {
    var name = String(value);
    // RFC 9110 token characters only (checked by code unit, not regex:
    // the VM's class-range parsing mishandles escape endpoints).
    var tokenExtra = "!#$%&'*+-.^_`|~";
    if (name === "") { throw new TypeError("invalid header name"); }
    for (var i = 0; i < name.length; i++) {
      var c = name.charAt(i);
      var ok = (c >= "0" && c <= "9") || (c >= "A" && c <= "Z") || (c >= "a" && c <= "z") || tokenExtra.indexOf(c) >= 0;
      if (!ok) { throw new TypeError("invalid header name"); }
    }
    return name;
  }
  function headerValue(value) {
    // Fetch forbidden header value bytes (NUL/CR/LF, other C0 controls
    // except HTAB, and DEL); leading/trailing HTTP whitespace is trimmed.
    var text = String(value).replace(/^[ \t]+|[ \t]+$/g, "");
    for (var i = 0; i < text.length; i++) {
      var code = text.charCodeAt(i);
      if ((code < 0x20 && code !== 0x09) || code === 0x7f) { throw new TypeError("invalid header value"); }
    }
    return text;
  }
  Headers.prototype._find = function (name) { var lower = String(name).toLowerCase(); for (var i = 0; i < this._h.length; i++) { if (this._h[i][0].toLowerCase() === lower) { return i; } } return -1; };
  Headers.prototype.get = function (name) { var lower = String(name).toLowerCase(); var values = []; for (var i = 0; i < this._h.length; i++) { if (this._h[i][0].toLowerCase() === lower) { values.push(this._h[i][1]); } } return values.length === 0 ? null : values.join(", "); };
  Headers.prototype.has = function (name) { return this._find(name) >= 0; };
  Headers.prototype.append = function (name, value) { this._h.push([headerName(name), headerValue(value)]); };
  Headers.prototype.set = function (name, value) { var lower = headerName(name).toLowerCase(); var out = []; var found = false; for (var i = 0; i < this._h.length; i++) { if (this._h[i][0].toLowerCase() === lower) { if (!found) { out.push([this._h[i][0], headerValue(value)]); found = true; } } else { out.push(this._h[i]); } } if (!found) { out.push([headerName(name), headerValue(value)]); } this._h = out; };
  Headers.prototype["delete"] = function (name) { var lower = String(name).toLowerCase(); this._h = this._h.filter(function (pair) { return pair[0].toLowerCase() !== lower; }); };
  Headers.prototype.forEach = function (callback, thisArg) { for (var i = 0; i < this._h.length; i++) { callback.call(thisArg, this._h[i][1], this._h[i][0], this); } };
  Headers.prototype.entries = function () { return this._h.slice(); };
  define("Headers", Headers);
  var abortSignalSeq = 0;
  function AbortSignal() {
    this.aborted = false;
    this.reason = undefined;
    this._listeners = [];
    this.onabort = null;
    // Native addEventListener(..., { signal }) tags listeners with this id so abort can
    // remove them through the engine hook (F6).
    this.__megi_signal_id = ++abortSignalSeq;
  }
  AbortSignal.prototype.addEventListener = function (type, callback) {
    if (type !== "abort" || typeof callback !== "function") { return; }
    if (this.aborted) {
      // DOM: a listener registered after abort is still notified, with a real Event.
      var event = new Event("abort");
      event.target = this;
      callback(event);
      return;
    }
    this._listeners.push(callback);
  };
  AbortSignal.prototype.removeEventListener = function (type, callback) {
    if (type === "abort") { this._listeners = this._listeners.filter(function (item) { return item !== callback; }); }
  };
  AbortSignal.prototype.throwIfAborted = function () { if (this.aborted) { throw abortError(this.reason); } };
  AbortSignal.prototype._abort = function (reason) {
    if (this.aborted) { return; }
    this.aborted = true;
    this.reason = reason === undefined ? "AbortError" : reason;
    if (typeof __megiRemoveSignalListeners === "function") {
      __megiRemoveSignalListeners(this.__megi_signal_id);
    }
    var event = new Event("abort");
    event.target = this;
    if (typeof this.onabort === "function") { this.onabort(event); }
    for (var i = 0; i < this._listeners.length; i++) { this._listeners[i](event); }
  };
  AbortSignal.abort = function (reason) {
    var sig = new AbortSignal();
    sig.aborted = true;
    sig.reason = reason === undefined ? abortError("AbortError") : reason;
    return sig;
  };
  AbortSignal.timeout = function (ms) {
    var sig = new AbortSignal();
    if (typeof setTimeout === "function") {
      setTimeout(function () { sig._abort(abortError("TimeoutError")); }, Number(ms) || 0);
    }
    return sig;
  };
  AbortSignal.any = function (signals) {
    var out = new AbortSignal();
    if (!signals || typeof signals[Symbol.iterator] !== "function") { return out; }
    var list = Array.from(signals);
    function bindSrc(src) {
      if (!src) { return; }
      if (src.aborted) {
        out.aborted = true;
        out.reason = src.reason;
        return;
      }
      src.addEventListener("abort", function () {
        out._abort(src.reason);
      });
    }
    for (var i = 0; i < list.length; i++) {
      bindSrc(list[i]);
      if (out.aborted) { return out; }
    }
    return out;
  };
  define("AbortSignal", AbortSignal);
  function AbortController() { this.signal = new AbortSignal(); }
  AbortController.prototype.abort = function (reason) { this.signal._abort(reason); };
  define("AbortController", AbortController);
  function abortError(reason) {
    var error = new Error("The operation was aborted");
    error.name = typeof reason === "string" && reason.indexOf("Timeout") >= 0 ? "TimeoutError" : "AbortError";
    if (reason !== undefined) { error.reason = reason; }
    return error;
  }
  function ReadableStream(underlyingSourceOrChunks) {
    this._chunks = [];
    this._index = 0;
    this._pendingReads = [];
    this._closed = false;
    this._errored = false;
    this._error = undefined;
    this._cancelled = false;
    this.locked = false;
    this._onRead = null;
    this._underlying = null;
    var stream = this;
    var controller = {
      get desiredSize() { return stream._closed || stream._errored ? 0 : Math.max(0, 4 - (stream._chunks.length - stream._index)); },
      enqueue: function (chunk) {
        if (stream._closed || stream._errored || stream._cancelled) { return; }
        if (stream._pendingReads.length > 0) {
          var pending = stream._pendingReads.shift();
          pending.resolve({ value: chunk, done: false });
        } else {
          stream._chunks.push(chunk);
        }
      },
      close: function () {
        stream._closed = true;
        while (stream._pendingReads.length > 0) {
          var pending = stream._pendingReads.shift();
          pending.resolve({ value: undefined, done: true });
        }
      },
      error: function (e) {
        stream._errored = true;
        stream._error = e;
        while (stream._pendingReads.length > 0) {
          var pending = stream._pendingReads.shift();
          pending.reject(e);
        }
      }
    };
    this._controller = controller;
    if (Array.isArray(underlyingSourceOrChunks)) {
      this._chunks = underlyingSourceOrChunks;
      this._closed = true;
    } else if (underlyingSourceOrChunks && typeof underlyingSourceOrChunks === "object") {
      this._underlying = underlyingSourceOrChunks;
      if (typeof underlyingSourceOrChunks.start === "function") {
        underlyingSourceOrChunks.start(controller);
      }
    } else {
      this._closed = true;
    }
  }
  ReadableStream.prototype.getReader = function () {
    var stream = this;
    this.locked = true;
    return {
      read: function () {
        if (stream._onRead) { stream._onRead(); }
        if (stream._errored) { return Promise.reject(stream._error); }
        if (stream._index < stream._chunks.length) {
          var chunk = stream._chunks[stream._index++];
          return Promise.resolve({ value: chunk, done: false });
        }
        if (stream._underlying && typeof stream._underlying.pull === "function" && !stream._closed && !stream._cancelled) {
          try {
            stream._underlying.pull(stream._controller);
          } catch (e) {
            stream._controller.error(e);
            return Promise.reject(e);
          }
          if (stream._index < stream._chunks.length) {
            return Promise.resolve({ value: stream._chunks[stream._index++], done: false });
          }
        }
        if (stream._cancelled || stream._closed || !stream._underlying) {
          return Promise.resolve({ value: undefined, done: true });
        }
        return new Promise(function (resolve, reject) {
          stream._pendingReads.push({ resolve: resolve, reject: reject });
        });
      },
      cancel: function (reason) { stream.cancel(reason); return Promise.resolve(); },
      releaseLock: function () { stream.locked = false; },
      closed: Promise.resolve()
    };
  };
  ReadableStream.prototype.cancel = function (reason) {
    this._cancelled = true;
    this._chunks = [];
    this._index = 0;
    if (this._underlying && typeof this._underlying.cancel === "function") {
      try { return Promise.resolve(this._underlying.cancel(reason)); } catch (e) { return Promise.reject(e); }
    }
    return Promise.resolve(reason);
  };
  ReadableStream.prototype.tee = function () {
    var source = this;
    var reader = source.getReader();
    var c1 = null;
    var c2 = null;
    var pumping = false;
    function pumpAll() {
      if (pumping) { return; }
      pumping = true;
      function step() {
        return reader.read().then(function (res) {
          if (!res || res.done) {
            if (c1) { c1.close(); }
            if (c2) { c2.close(); }
            return;
          }
          if (c1) { c1.enqueue(res.value); }
          if (c2) { c2.enqueue(res.value); }
          return step();
        });
      }
      step();
    }
    var s1 = new ReadableStream({ start: function (c) { c1 = c; }, pull: pumpAll });
    var s2 = new ReadableStream({ start: function (c) { c2 = c; }, pull: pumpAll });
    pumpAll();
    return [s1, s2];
  };
  define("ReadableStream", ReadableStream);
  function byteChunks(bytes) {
    var chunks = [];
    if (!bytes || bytes.length === 0) { return chunks; }
    var parts = Math.min(3, bytes.length);
    var size = Math.ceil(bytes.length / parts);
    for (var start = 0; start < bytes.length; start += size) {
      chunks.push(new Uint8Array(bytes.slice(start, start + size)));
    }
    return chunks;
  }
  function Response(data) {
    this.status = data.status;
    this.statusText = data.statusText || "";
    this.ok = data.status >= 200 && data.status < 300;
    this.url = data.url || "";
    this.redirected = Boolean(data.redirected);
    this.headers = new Headers(data.headers || []);
    this._body = data.bodyText || "";
    this._bytes = data.bodyBytes || [];
    this._bodyUsed = false;
    var self = this;
    this.body = new ReadableStream(byteChunks(this._bytes));
    this.body._onRead = function () { self._bodyUsed = true; };
  }
  Response.prototype._consume = function () { if (this._bodyUsed) { return null; } this._bodyUsed = true; return this._body; };
  Response.prototype.text = function () { var body = this._consume(); return body === null ? Promise.reject(new TypeError("body already used")) : Promise.resolve(body); };
  Response.prototype.json = function () { var body = this._consume(); if (body === null) { return Promise.reject(new TypeError("body already used")); } try { return Promise.resolve(JSON.parse(body)); } catch (e) { return Promise.reject(e); } };
  Response.prototype.arrayBuffer = function () {
    var body = this._consume();
    if (body === null) { return Promise.reject(new TypeError("body already used")); }
    return Promise.resolve(new Uint8Array(this._bytes.slice()).buffer);
  };
  Response.prototype.blob = function () {
    var body = this._consume();
    if (body === null) { return Promise.reject(new TypeError("body already used")); }
    var mime = this.headers.get("content-type") || "";
    var bytes = new Uint8Array(this._bytes.slice());
    if (typeof Blob === "function") {
      return Promise.resolve(new Blob([bytes], { type: mime }));
    }
    return Promise.resolve({ size: bytes.length, type: mime, _bytes: bytes });
  };
  Response.prototype.clone = function () {
    return new Response({ status: this.status, statusText: this.statusText, url: this.url, redirected: this.redirected, headers: this.headers.entries(), bodyText: this._body, bodyBytes: this._bytes.slice() });
  };
  Object.defineProperty(Response.prototype, "bodyUsed", { get: function () { return !!this._bodyUsed; }, configurable: true, enumerable: true });
  define("Response", Response);
  function normalizeCredentials(value) {
    if (value === undefined) { return "same-origin"; }
    var v = String(value);
    if (v === "omit" || v === "same-origin" || v === "include") { return v; }
    throw new TypeError("Invalid credentials mode: " + v);
  }
  function normalizeRedirect(value) {
    if (value === undefined) { return "follow"; }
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
