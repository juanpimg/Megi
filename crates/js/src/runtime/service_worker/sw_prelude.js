// ServiceWorkerGlobalScope subset (WHATWG Service Workers §5) and CacheStorage
// (W3C Cache API §5 / §5.4) over the narrow native bridges in prelude.rs.
(function () {
  if (typeof globalThis.self === "undefined") { globalThis.self = globalThis; }
  // W3C Cache API §5.4: quota failures are typed DOMExceptions. Worker realms
  // do not install the XHR prelude that normally defines this constructor.
  // WHATWG DOM §2.5: DOMException is an Error subclass with a legacy `code` and
  // the named exception constants. Defined here for realms without a native one.
  if (typeof globalThis.DOMException !== "function" || !globalThis.DOMException.ABORT_ERR) {
    var DOM_EXCEPTION_CODES = {
      IndexSizeError: 1, HierarchyRequestError: 3, WrongDocumentError: 4,
      InvalidCharacterError: 5, NoModificationAllowedError: 7, NotFoundError: 8,
      NotSupportedError: 9, InUseAttributeError: 10, InvalidStateError: 11,
      SyntaxError: 12, InvalidModificationError: 13, NamespaceError: 14,
      InvalidAccessError: 15, TypeMismatchError: 17, SecurityError: 18,
      NetworkError: 19, AbortError: 20, URLMismatchError: 21,
      QuotaExceededError: 22, TimeoutError: 23, InvalidNodeTypeError: 24,
      DataCloneError: 25
    };
    var DOM_EXCEPTION_CONSTANTS = [
      ["INDEX_SIZE_ERR", 1], ["DOMSTRING_SIZE_ERR", 2], ["HIERARCHY_REQUEST_ERR", 3],
      ["WRONG_DOCUMENT_ERR", 4], ["INVALID_CHARACTER_ERR", 5], ["NO_DATA_ALLOWED_ERR", 6],
      ["NO_MODIFICATION_ALLOWED_ERR", 7], ["NOT_FOUND_ERR", 8], ["NOT_SUPPORTED_ERR", 9],
      ["INUSE_ATTRIBUTE_ERR", 10], ["INVALID_STATE_ERR", 11], ["SYNTAX_ERR", 12],
      ["INVALID_MODIFICATION_ERR", 13], ["NAMESPACE_ERR", 14], ["INVALID_ACCESS_ERR", 15],
      ["VALIDATION_ERR", 16], ["TYPE_MISMATCH_ERR", 17], ["SECURITY_ERR", 18],
      ["NETWORK_ERR", 19], ["ABORT_ERR", 20], ["URL_MISMATCH_ERR", 21],
      ["QUOTA_EXCEEDED_ERR", 22], ["TIMEOUT_ERR", 23], ["INVALID_NODE_TYPE_ERR", 24],
      ["DATA_CLONE_ERR", 25]
    ];
    function DOMException(message, name) {
      var text = message === undefined ? "" : String(message);
      var errorName = name === undefined ? "Error" : String(name);
      var err = new Error(text);
      if (Object.setPrototypeOf) {
        Object.setPrototypeOf(err, DOMException.prototype);
      } else {
        err.__proto__ = DOMException.prototype; // eslint-disable-line no-proto
      }
      err.name = errorName;
      err.message = text;
      err.code = DOM_EXCEPTION_CODES[errorName] || 0;
      return err;
    }
    DOMException.prototype = Object.create(Error.prototype);
    DOMException.prototype.constructor = DOMException;
    DOMException.prototype.name = "DOMException";
    DOMException.prototype.code = 0;
    for (var i = 0; i < DOM_EXCEPTION_CONSTANTS.length; i++) {
      DOMException[DOM_EXCEPTION_CONSTANTS[i][0]] = DOM_EXCEPTION_CONSTANTS[i][1];
      DOMException.prototype[DOM_EXCEPTION_CONSTANTS[i][0]] = DOM_EXCEPTION_CONSTANTS[i][1];
    }
    globalThis.DOMException = DOMException;
  }
  var swUrl = __megi_sw_script_url();
  var originMatch = /^([a-z]+:\/\/[^/?#]+)/i.exec(swUrl);
  globalThis.location = { href: swUrl, origin: originMatch ? originMatch[1] : "" };

  // Requests are keyed by their serialized URL, matching the fetch event's
  // `event.request.url` (WHATWG SW §5.2 / Cache API §5.4).
  function cacheKey(request) {
    if (request && typeof request === "object" && typeof request.url === "string") {
      return request.url;
    }
    return new URL(String(request), swUrl).href;
  }

  function headerList(response) {
    var flat = [];
    if (response && response.headers && typeof response.headers.forEach === "function") {
      response.headers.forEach(function (value, name) { flat.push(name); flat.push(value); });
    }
    return flat;
  }

  function responseParts(response, fallbackUrl) {
    return [
      response.status | 0,
      response.statusText || "",
      response.url || fallbackUrl,
      headerList(response),
      typeof response._body === "string" ? response._body : ""
    ];
  }

  function Cache(name) { this.name = name; }
  Cache.prototype.put = function (request, response) {
    var self = this;
    var key = cacheKey(request);
    return Promise.resolve().then(function () {
      if (!response || typeof response.status !== "number") {
        throw new TypeError("Cache.put requires a Response");
      }
      var parts = responseParts(response, key);
      var stored = __megi_cache_put(self.name, key, parts[0], parts[1], parts[2], parts[3], parts[4]);
      if (!stored) { throw new DOMException("QuotaExceededError", "QuotaExceededError"); }
    });
  };
  Cache.prototype.match = function (request) {
    var raw = __megi_cache_match(this.name, cacheKey(request));
    return Promise.resolve(raw ? new Response(raw) : undefined);
  };
  Cache.prototype.add = function (request) {
    var self = this;
    return fetch(request).then(function (response) { return self.put(request, response); });
  };
  Cache.prototype.addAll = function (requests) {
    var self = this;
    return Promise.all(requests.map(function (request) { return self.add(request); }));
  };

  function CacheStorage() {}
  CacheStorage.prototype.open = function (name) {
    return Promise.resolve(new Cache(String(name)));
  };
  CacheStorage.prototype.match = function (request) {
    var raw = __megi_cache_match("", cacheKey(request));
    return Promise.resolve(raw ? new Response(raw) : undefined);
  };
  globalThis.caches = new CacheStorage();

  var listeners = { install: [], activate: [], fetch: [] };
  globalThis.addEventListener = function (type, fn) {
    if (listeners[type] && typeof fn === "function" && listeners[type].length < 64) {
      listeners[type].push(fn);
    }
  };
  globalThis.skipWaiting = function () { return Promise.resolve(); };
  globalThis.clients = { claim: function () { return Promise.resolve(); } };

  // Fired from Rust after registration (install/activate) and on each
  // intercepted same-origin GET (fetch).
  globalThis.__megi_sw_fire = function (type, payload) {
    var list = (listeners[type] || []).slice();
    var event;
    if (type === "fetch") {
      var request = new Request(payload.url, {
        method: payload.method,
        headers: payload.headers
      });
      event = {
        type: "fetch",
        request: request,
        respondWith: function (value) {
          Promise.resolve(value).then(function (response) {
            var parts = responseParts(response, payload.url);
            __megi_sw_capture(parts[0], parts[1], parts[2], parts[3], parts[4]);
          });
        }
      };
    } else {
      event = {
        type: type,
        waitUntil: function (promise) {
          if (promise && typeof promise.then === "function") { promise.catch(function () {}); }
        }
      };
    }
    for (var i = 0; i < list.length; i++) {
      try { list[i](event); } catch (error) {
        if (typeof console !== "undefined") { console.error(error); }
      }
    }
    return list.length;
  };
})();
