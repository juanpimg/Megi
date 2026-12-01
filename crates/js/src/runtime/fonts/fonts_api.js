// document.fonts — CSS Font Loading Module Level 3 (https://drafts.csswg.org/css-font-loading/)
//
// The IDL surface lives here, in the realm, because `FontFaceSet` is Set-like, iterable and
// an `EventTarget` (§3), and because the Rust host deliberately owns no `JsObject`. The
// natives `__megi_fonts_parse`, `__megi_fonts_available` and `__megi_fonts_declared`
// (crates/js/src/runtime/fonts/install.rs) supply the CSS `font` syntax and the narrow view
// of the font pipeline; everything below is state and event plumbing.
//
// Honest states: Megi decodes web fonts in the render `webfonts` stage, after the script
// stage, so a script never observes a pending load. The set is therefore "loaded" from
// construction and its `ready` is already fulfilled (§3 "switch the FontFaceSet to
// loaded"), while a face the engine cannot resolve reports `error` instead of pretending.
(function () {
  'use strict';

  if (globalThis.__megi_font_set) {
    return;
  }
  if (typeof document === 'undefined' || typeof Promise !== 'function') {
    return;
  }

  // §3 `FontFaceSet` has no constructor: only the document's font source creates one, so
  // the token keeps the set unreachable from script while still being a real object.
  var INTERNAL = {};
  var EVENT_AT_TARGET = 2;
  var DEFAULT_UNICODE_RANGE = 'U+0-10FFFF';

  function syntaxError(message) {
    return new DOMException(message, 'SyntaxError');
  }

  // -------------------------------------------------------------------------
  // §2 FontFace
  // -------------------------------------------------------------------------

  function FontFace(family, source, descriptors) {
    if (!(this instanceof FontFace)) {
      throw new TypeError("FontFace must be constructed with 'new'");
    }
    var descriptor = descriptors || {};
    this.__megi_family = String(family === undefined ? '' : family);
    // §2: `source` is a CSSOMString or a BufferSource. The binary form is not decoded here,
    // so it is only kept for introspection.
    this.__megi_source =
      typeof source === 'string' ? source : '[binary data]';
    // §2 FontFaceDescriptors defaults.
    this.__megi_weight =
      descriptor.weight === undefined ? 'normal' : String(descriptor.weight);
    this.__megi_style =
      descriptor.style === undefined ? 'normal' : String(descriptor.style);
    this.__megi_unicode_range =
      descriptor.unicodeRange === undefined
        ? DEFAULT_UNICODE_RANGE
        : String(descriptor.unicodeRange);
    this.__megi_display =
      descriptor.display === undefined ? 'auto' : String(descriptor.display);
    // Parsed `unicode-range` of a CSS-connected face; null means "every codepoint" (§2
    // FontFaceDescriptors.unicodeRange default U+0-10FFFF).
    this.__megi_ranges = null;
    this.__megi_status = 'unloaded';
    this.__megi_css_connected = false;
    var face = this;
    // §2 [[FontStatusPromise]]: settled once, by `load()`.
    this.__megi_promise = new Promise(function (resolve, reject) {
      face.__megi_resolve = resolve;
      face.__megi_reject = reject;
    });
  }

  function defineReadonly(prototype, name, getter) {
    Object.defineProperty(prototype, name, {
      configurable: true,
      enumerable: true,
      get: getter,
    });
  }

  defineReadonly(FontFace.prototype, 'family', function () {
    return this.__megi_family;
  });
  defineReadonly(FontFace.prototype, 'weight', function () {
    return this.__megi_weight;
  });
  defineReadonly(FontFace.prototype, 'style', function () {
    return this.__megi_style;
  });
  defineReadonly(FontFace.prototype, 'unicodeRange', function () {
    return this.__megi_unicode_range;
  });
  defineReadonly(FontFace.prototype, 'display', function () {
    return this.__megi_display;
  });
  defineReadonly(FontFace.prototype, 'status', function () {
    return this.__megi_status;
  });
  defineReadonly(FontFace.prototype, 'loaded', function () {
    return this.__megi_promise;
  });
  // Non-spec extension (documented in the module README for `fonts.rs`): the CSS `src`
  // value is observable so a page can tell what the face was built from.
  defineReadonly(FontFace.prototype, 'source', function () {
    return this.__megi_source;
  });

  // §2.2 `load()`: the face loads once. Megi answers synchronously — the font pipeline
  // either already has the family (system font, `local()`) or cannot fetch it from the
  // script stage at all — so the promise is settled here, which the spec allows ("return
  // [[FontStatusPromise]]" after setting status).
  FontFace.prototype.load = function load() {
    if (this.__megi_status !== 'unloaded') {
      return this.__megi_promise;
    }
    var resolvable =
      /local\(/i.test(this.__megi_source) &&
      engineHasFamily(this.__megi_family);
    if (resolvable) {
      this.__megi_status = 'loaded';
      this.__megi_resolve(this);
    } else {
      // §2.2 step 5.1: reject with a `NetworkError` DOMException and set status `error`.
      this.__megi_status = 'error';
      this.__megi_reject(
        new DOMException(
          'the font face "' + this.__megi_family + '" cannot be loaded',
          'NetworkError'
        )
      );
    }
    return this.__megi_promise;
  };

  // -------------------------------------------------------------------------
  // §3 matching helpers
  // -------------------------------------------------------------------------

  // §3 step 1: "parse font with the CSS font property syntax"; an invalid value and a
  // CSS-wide keyword are both syntax errors. The native hook returns null for those.
  function parseFont(font) {
    var families = globalThis.__megi_fonts_parse(String(font));
    if (!families) {
      throw syntaxError('"' + String(font) + '" is not a valid font shorthand');
    }
    return Array.prototype.slice.call(families);
  }

  // §3.3: a family the engine can already resolve needs no load, so it counts as matching.
  function engineHasFamily(family) {
    return globalThis.__megi_fonts_available(String(family)) === true;
  }

  // §3 step 8: a face whose `unicode-range` excludes every codepoint of `text` is dropped
  // ("if text is the empty string, every font will be removed").
  function faceCoversText(face, text) {
    var ranges = face.__megi_ranges;
    if (!ranges) {
      return true;
    }
    for (var index = 0; index < text.length; ) {
      var code = text.codePointAt(index);
      index += code > 0xffff ? 2 : 1;
      for (var range = 0; range < ranges.length; range++) {
        if (code >= ranges[range][0] && code <= ranges[range][1]) {
          return true;
        }
      }
    }
    return false;
  }

  // §3 "find the matching font faces": family-based. Style/weight/width matching (CSS Fonts
  // 4 §5) and system-font synthesis are not modelled; the family list is what the engine
  // can answer for today.
  function matchingFaces(set, families, text) {
    if (text.length === 0) {
      return [];
    }
    var faces = [];
    for (var index = 0; index < families.length; index++) {
      var wanted = families[index].toLowerCase();
      for (var entry = 0; entry < set.__megi_entries.length; entry++) {
        var face = set.__megi_entries[entry];
        if (String(face.__megi_family).toLowerCase() !== wanted) {
          continue;
        }
        if (!faceCoversText(face, text) || faces.indexOf(face) !== -1) {
          continue;
        }
        faces.push(face);
      }
    }
    return faces;
  }

  // -------------------------------------------------------------------------
  // §3 events (target phase only: a FontFaceSet has no parent in the event path)
  // -------------------------------------------------------------------------

  function deliver(event, record) {
    try {
      var callback = record.callback;
      if (typeof callback === 'function') {
        callback.call(event.currentTarget, event);
      } else if (callback && typeof callback.handleEvent === 'function') {
        callback.handleEvent(event);
      }
    } catch (error) {
      if (typeof reportError === 'function') {
        reportError(error);
      }
    }
  }

  function fireLoadEvent(type, faces, target) {
    var event = new FontFaceSetLoadEvent(type, { fontfaces: faces });
    // The native accessors read these slots (crates/js/src/events/event.rs build_event).
    event.__megi_ev_target = target;
    event.__megi_ev_currentTarget = target;
    event.__megi_ev_eventPhase = EVENT_AT_TARGET;
    var stopped = false;
    // `stopImmediatePropagation` only records state while a native dispatch is running
    // (events/event.rs event_stop_immediate), so the JS dispatch shadows it.
    event.stopImmediatePropagation = function () {
      stopped = true;
    };
    var listeners = (target.__megi_listeners[type] || []).slice();
    for (var index = 0; index < listeners.length && !stopped; index++) {
      var record = listeners[index];
      if (record.once) {
        target.removeEventListener(type, record.callback);
      }
      deliver(event, record);
    }
    var handler = target['__megi_on' + type];
    if (!stopped && typeof handler === 'function') {
      deliver(event, { callback: handler, once: false });
    }
  }

  function FontFaceSetLoadEvent(type, init) {
    var event = new Event(String(type));
    var faces = init && init.fontfaces ? init.fontfaces : [];
    Object.defineProperty(event, 'fontfaces', {
      configurable: true,
      enumerable: true,
      value: Array.prototype.slice.call(faces),
    });
    return event;
  }
  FontFaceSetLoadEvent.prototype = Event.prototype;

  // -------------------------------------------------------------------------
  // §3 FontFaceSet
  // -------------------------------------------------------------------------

  function FontFaceSet(token) {
    if (token !== INTERNAL) {
      throw new TypeError('Illegal constructor');
    }
    this.__megi_entries = [];
    this.__megi_loaded = [];
    this.__megi_failed = [];
    this.__megi_listeners = {};
    this.__megi_onloading = null;
    this.__megi_onloadingdone = null;
    this.__megi_onloadingerror = null;
    this.__megi_cycle = 0;
    this.__megi_signature = null;
    // §3: `status` starts "loaded" and `[[ReadyPromise]]` starts fulfilled.
    this.__megi_status = 'loaded';
    this.__megi_resolve_ready = null;
    var set = this;
    this.__megi_ready = new Promise(function (resolve) {
      resolve(set);
    });
  }

  if (typeof EventTarget === 'function') {
    FontFaceSet.prototype = Object.create(EventTarget.prototype);
  }
  Object.defineProperty(FontFaceSet.prototype, 'constructor', {
    configurable: true,
    writable: true,
    value: FontFaceSet,
  });

  defineReadonly(FontFaceSet.prototype, 'size', function () {
    syncDeclaredFaces(this);
    return this.__megi_entries.length;
  });
  defineReadonly(FontFaceSet.prototype, 'status', function () {
    return this.__megi_status;
  });
  // §3.4: this promise is fulfilled with the set and is only ever fulfilled, never
  // rejected; a face that fails to load shows up in `loadingerror`, not here.
  defineReadonly(FontFaceSet.prototype, 'ready', function () {
    return this.__megi_ready;
  });

  ['loading', 'loadingdone', 'loadingerror'].forEach(function (type) {
    Object.defineProperty(FontFaceSet.prototype, 'on' + type, {
      configurable: true,
      enumerable: true,
      get: function () {
        return this['__megi_on' + type];
      },
      set: function (value) {
        this['__megi_on' + type] = typeof value === 'function' ? value : null;
      },
    });
  });

  // §3 `add()`: idempotent, refuses CSS-connected faces, returns the set.
  FontFaceSet.prototype.add = function add(font) {
    syncDeclaredFaces(this);
    if (!(font instanceof FontFace)) {
      throw new TypeError('add() expects a FontFace');
    }
    if (font.__megi_css_connected) {
      throw new DOMException(
        'a CSS-connected FontFace cannot be added to its set',
        'InvalidModificationError'
      );
    }
    if (this.__megi_entries.indexOf(font) === -1) {
      this.__megi_entries.push(font);
    }
    return this;
  };

  // §3 `delete()`: CSS-connected faces stay in the set.
  FontFaceSet.prototype.delete = function (font) {
    syncDeclaredFaces(this);
    if (font && font.__megi_css_connected) {
      return false;
    }
    return removeEntry(this, font);
  };

  function removeEntry(set, font) {
    var index = set.__megi_entries.indexOf(font);
    if (index === -1) {
      return false;
    }
    set.__megi_entries.splice(index, 1);
    [set.__megi_loaded, set.__megi_failed].forEach(function (bucket) {
      var position = bucket.indexOf(font);
      if (position !== -1) {
        bucket.splice(position, 1);
      }
    });
    return true;
  }

  // §3 `clear()`: drops the script-managed entries, keeps the CSS-connected ones.
  FontFaceSet.prototype.clear = function clear() {
    syncDeclaredFaces(this);
    var kept = this.__megi_entries.filter(function (font) {
      return font.__megi_css_connected;
    });
    this.__megi_entries = kept;
    this.__megi_loaded = [];
    this.__megi_failed = [];
  };

  FontFaceSet.prototype.has = function has(font) {
    syncDeclaredFaces(this);
    return this.__megi_entries.indexOf(font) !== -1;
  };

  FontFaceSet.prototype.forEach = function forEach(callback, thisArg) {
    syncDeclaredFaces(this);
    if (typeof callback !== 'function') {
      throw new TypeError('forEach() expects a function');
    }
    this.__megi_entries.slice().forEach(function (font, index) {
      callback.call(thisArg, font, font, this);
    }, this);
  };

  FontFaceSet.prototype.values = function values() {
    syncDeclaredFaces(this);
    return this.__megi_entries.slice()[Symbol.iterator]();
  };
  // Set-like keys() yields values, per the `setlike<FontFace>` declaration (§3).
  FontFaceSet.prototype.keys = FontFaceSet.prototype.values;

  FontFaceSet.prototype.entries = function entries() {
    syncDeclaredFaces(this);
    var pairs = this.__megi_entries.map(function (font) {
      return [font, font];
    });
    return pairs[Symbol.iterator]();
  };

  FontFaceSet.prototype[Symbol.iterator] = FontFaceSet.prototype.values;

  // §3.3 `check()`: synchronous, and `true` when no swap will happen — either nothing
  // matched, or everything matched is already usable.
  FontFaceSet.prototype.check = function check(font, text) {
    syncDeclaredFaces(this);
    var families = parseFont(font);
    var faces = matchingFaces(this, families, text === undefined ? ' ' : String(text));
    for (var index = 0; index < faces.length; index++) {
      var face = faces[index];
      if (face.__megi_status !== 'loaded' && !engineHasFamily(face.__megi_family)) {
        return false;
      }
    }
    return true;
  };

  // §3.2 `load()`. Deviation, deliberate and documented: the spec rejects the promise when
  // a face fails to load; Megi resolves with the faces that actually loaded (an empty list
  // when none could) so that `document.fonts.load(...)` is usable as a readiness barrier —
  // the honest answer here is "nothing loaded", not a rejection a page cannot act on.
  FontFaceSet.prototype.load = function load(font, text) {
    syncDeclaredFaces(this);
    var families;
    try {
      families = parseFont(font);
    } catch (error) {
      return Promise.reject(error);
    }
    var set = this;
    var faces = matchingFaces(set, families, text === undefined ? ' ' : String(text));
    var cycle = switchToLoading(set);
    var pending = faces.map(function (face) {
      try {
        return Promise.resolve(face.load()).then(
          function (loaded) {
            return loaded;
          },
          function () {
            return null;
          }
        );
      } catch (error) {
        return Promise.resolve(null);
      }
    });
    return Promise.all(pending).then(function (results) {
      var loaded = [];
      var failed = [];
      for (var index = 0; index < results.length; index++) {
        if (results[index]) {
          loaded.push(results[index]);
        } else {
          failed.push(faces[index]);
        }
      }
      settle(set, cycle, loaded, failed);
      return loaded;
    });
  };

  // §3 "switch the FontFaceSet to loading": a fulfilled `ready` is replaced by a fresh
  // pending promise for the duration of the cycle.
  function switchToLoading(set) {
    set.__megi_cycle += 1;
    set.__megi_status = 'loading';
    set.__megi_ready = new Promise(function (resolve) {
      set.__megi_resolve_ready = resolve;
    });
    fireLoadEvent('loading', [], set);
    return set.__megi_cycle;
  }

  // §3 "switch the FontFaceSet to loaded": status, then `ready`, then the events.
  function settle(set, cycle, loaded, failed) {
    if (set.__megi_cycle !== cycle) {
      return;
    }
    var resolveReady = set.__megi_resolve_ready;
    set.__megi_resolve_ready = null;
    set.__megi_status = 'loaded';
    set.__megi_loaded = loaded;
    set.__megi_failed = failed;
    if (typeof resolveReady === 'function') {
      resolveReady(set);
    }
    fireLoadEvent('loadingdone', loaded, set);
    if (failed.length > 0) {
      fireLoadEvent('loadingerror', failed, set);
    }
    set.__megi_loaded = [];
    set.__megi_failed = [];
  }

  // §3 event attributes: implemented here because the native listener registry only
  // accepts window/document/node receivers (events/event.rs target_key), and a FontFaceSet
  // is a target with no propagation path, so the DOM §2.9 dispatch reduces to this.
  FontFaceSet.prototype.addEventListener = function addEventListener(type, callback, options) {
    if (callback === null || callback === undefined) {
      return;
    }
    if (typeof callback !== 'function' && typeof callback.handleEvent !== 'function') {
      throw new TypeError('listener must be a function or an object with handleEvent');
    }
    var key = String(type);
    var listeners = this.__megi_listeners[key] || (this.__megi_listeners[key] = []);
    for (var index = 0; index < listeners.length; index++) {
      if (listeners[index].callback === callback) {
        return;
      }
    }
    listeners.push({ callback: callback, once: !!(options && options.once) });
  };

  FontFaceSet.prototype.removeEventListener = function removeEventListener(type, callback) {
    var listeners = this.__megi_listeners[String(type)];
    if (!listeners) {
      return;
    }
    for (var index = 0; index < listeners.length; index++) {
      if (listeners[index].callback === callback) {
        listeners.splice(index, 1);
        return;
      }
    }
  };

  FontFaceSet.prototype.dispatchEvent = function dispatchEvent(event) {
    if (!event || typeof event !== 'object') {
      throw new TypeError('dispatchEvent() expects an Event');
    }
    event.__megi_ev_target = this;
    event.__megi_ev_currentTarget = this;
    event.__megi_ev_eventPhase = EVENT_AT_TARGET;
    fireLoadEventOnTarget(this, String(event.type), event);
    return !(event.defaultPrevented === true);
  };

  function fireLoadEventOnTarget(target, type, event) {
    var stopped = false;
    event.stopImmediatePropagation = function () {
      stopped = true;
    };
    var listeners = (target.__megi_listeners[type] || []).slice();
    for (var index = 0; index < listeners.length && !stopped; index++) {
      deliver(event, listeners[index]);
    }
  }

  // -------------------------------------------------------------------------
  // §4 the document's font source
  // -------------------------------------------------------------------------

  // §4.2: the document set starts with one CSS-connected FontFace per `@font-face` rule, in
  // document order, ahead of anything a script adds. The style collection that knows the
  // rules may complete after this realm was built, so the prefix is re-derived whenever the
  // declared set actually changes — `[SameObject]` keeps the set identity stable (§4).
  function declaredFaces() {
    var declared = globalThis.__megi_fonts_declared();
    var faces = [];
    var signature = [];
    for (var index = 0; index < declared.length; index++) {
      var record = declared[index];
      signature.push(record.family + '\u0000' + record.source);
      var face = new FontFace(record.family, String(record.source));
      face.__megi_weight = String(record.weight);
      face.__megi_style = String(record.style);
      if (record.unicodeRange && record.unicodeRange.length > 0) {
        face.__megi_ranges = record.unicodeRange.map(function (range) {
          return [Number(range[0]), Number(range[1])];
        });
      }
      face.__megi_css_connected = true;
      faces.push(face);
    }
    return { faces: faces, signature: signature.join('\u0001') };
  }

  function syncDeclaredFaces(set) {
    var seeded = declaredFaces();
    if (seeded.signature === set.__megi_signature) {
      return;
    }
    set.__megi_signature = seeded.signature;
    var manual = set.__megi_entries.filter(function (face) {
      return !face.__megi_css_connected;
    });
    set.__megi_entries = seeded.faces.concat(manual);
  }

  globalThis.FontFace = FontFace;
  globalThis.FontFaceSet = FontFaceSet;
  globalThis.FontFaceSetLoadEvent = FontFaceSetLoadEvent;

  var fontSet = new FontFaceSet(INTERNAL);
  syncDeclaredFaces(fontSet);
  globalThis.__megi_font_set = fontSet;

  if (!Object.getOwnPropertyDescriptor(document, 'fonts')) {
    // §4 `Document includes FontFaceSource`: `fonts` is `[SameObject]`, so every read must
    // yield the one set created above.
    Object.defineProperty(document, 'fonts', {
      configurable: true,
      enumerable: true,
      get: function () {
        return globalThis.__megi_font_set;
      },
    });
  }
})();
