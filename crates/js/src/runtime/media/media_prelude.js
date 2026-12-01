// M6#6: HTMLMediaElement, HTMLVideoElement, HTMLAudioElement, HTMLSourceElement, MediaError, TimeRanges.
(function (global) {
  'use strict';

  var HTMLElemCtor = typeof HTMLElement === 'function' ? HTMLElement : Element;

  function MediaError(code, message) {
    this.code = Number(code) || 0;
    this.message = message ? String(message) : '';
  }
  MediaError.MEDIA_ERR_ABORTED = 1;
  MediaError.MEDIA_ERR_NETWORK = 2;
  MediaError.MEDIA_ERR_DECODE = 3;
  MediaError.MEDIA_ERR_SRC_NOT_SUPPORTED = 4;
  MediaError.prototype.MEDIA_ERR_ABORTED = 1;
  MediaError.prototype.MEDIA_ERR_NETWORK = 2;
  MediaError.prototype.MEDIA_ERR_DECODE = 3;
  MediaError.prototype.MEDIA_ERR_SRC_NOT_SUPPORTED = 4;

  function TimeRanges(ranges) {
    this._ranges = Array.isArray(ranges) ? ranges : [];
  }
  Object.defineProperty(TimeRanges.prototype, 'length', {
    get: function () { return this._ranges.length; },
    enumerable: true,
    configurable: true,
  });
  TimeRanges.prototype.start = function (index) {
    var i = Number(index) | 0;
    if (i < 0 || i >= this._ranges.length) {
      throw new RangeError('TimeRanges index out of range');
    }
    return this._ranges[i][0];
  };
  TimeRanges.prototype.end = function (index) {
    var i = Number(index) | 0;
    if (i < 0 || i >= this._ranges.length) {
      throw new RangeError('TimeRanges index out of range');
    }
    return this._ranges[i][1];
  };

  function HTMLMediaElement() {
    throw new TypeError('Illegal constructor');
  }
  HTMLMediaElement.prototype = Object.create(HTMLElemCtor.prototype);
  HTMLMediaElement.prototype.constructor = HTMLMediaElement;

  var constants = {
    NETWORK_EMPTY: 0,
    NETWORK_IDLE: 1,
    NETWORK_LOADING: 2,
    NETWORK_NO_SOURCE: 3,
    HAVE_NOTHING: 0,
    HAVE_METADATA: 1,
    HAVE_CURRENT_DATA: 2,
    HAVE_FUTURE_DATA: 3,
    HAVE_ENOUGH_DATA: 4,
  };
  Object.keys(constants).forEach(function (k) {
    HTMLMediaElement[k] = constants[k];
    HTMLMediaElement.prototype[k] = constants[k];
  });

  function snap(el) {
    return global.__megi_media_snapshot.call(el);
  }

  function fireSimple(el, type) {
    if (typeof Event === 'function' && typeof el.dispatchEvent === 'function') {
      try {
        el.dispatchEvent(new Event(type));
      } catch (_e) {}
    }
  }

  Object.defineProperty(HTMLMediaElement.prototype, 'src', {
    get: function () { return this.getAttribute('src') || ''; },
    set: function (v) {
      this.setAttribute('src', String(v));
      global.__megi_media_reset.call(this);
    },
    enumerable: true,
    configurable: true,
  });

  Object.defineProperty(HTMLMediaElement.prototype, 'currentSrc', {
    get: function () {
      var s = snap(this);
      if (s && s.currentSrc) return s.currentSrc;
      var attr = this.getAttribute('src');
      if (attr) return attr;
      return global.__megi_media_first_source.call(this) || '';
    },
    enumerable: true,
    configurable: true,
  });

  Object.defineProperty(HTMLMediaElement.prototype, 'currentTime', {
    get: function () { return snap(this).currentTime; },
    set: function (v) {
      var n = Number(v);
      if (!Number.isFinite(n)) throw new TypeError('Failed to set currentTime: non-finite value');
      global.__megi_media_seek.call(this, n);
      // WHATWG HTML §4.8.11.7: `seeking` becomes true with the request, and the seek completes
      // in a later task, so `timeupdate` and `seeked` are queued instead of being fired inside
      // the same tick as the assignment (a synchronous `seeked` cannot be observed as a seek).
      fireSimple(this, 'seeking');
      var el = this;
      queueMicrotask(function () {
        global.__megi_media_seeked.call(el);
        fireSimple(el, 'timeupdate');
        fireSimple(el, 'seeked');
      });
    },
    enumerable: true,
    configurable: true,
  });

  Object.defineProperty(HTMLMediaElement.prototype, 'duration', {
    get: function () {
      var s = snap(this);
      return s.readyState >= 1 ? s.duration : NaN;
    },
    enumerable: true,
    configurable: true,
  });

  Object.defineProperty(HTMLMediaElement.prototype, 'paused', {
    get: function () { return snap(this).paused; },
    enumerable: true,
    configurable: true,
  });

  Object.defineProperty(HTMLMediaElement.prototype, 'ended', {
    get: function () { return snap(this).ended; },
    enumerable: true,
    configurable: true,
  });

  Object.defineProperty(HTMLMediaElement.prototype, 'seeking', {
    get: function () { return snap(this).seeking; },
    enumerable: true,
    configurable: true,
  });

  Object.defineProperty(HTMLMediaElement.prototype, 'readyState', {
    get: function () { return snap(this).readyState; },
    enumerable: true,
    configurable: true,
  });

  Object.defineProperty(HTMLMediaElement.prototype, 'networkState', {
    get: function () { return snap(this).networkState; },
    enumerable: true,
    configurable: true,
  });

  Object.defineProperty(HTMLMediaElement.prototype, 'volume', {
    get: function () { return snap(this).volume; },
    set: function (v) { global.__megi_media_set_num.call(this, 'volume', Number(v)); },
    enumerable: true,
    configurable: true,
  });

  Object.defineProperty(HTMLMediaElement.prototype, 'muted', {
    get: function () { return snap(this).muted; },
    set: function (v) { global.__megi_media_set_bool.call(this, 'muted', Boolean(v)); },
    enumerable: true,
    configurable: true,
  });

  Object.defineProperty(HTMLMediaElement.prototype, 'playbackRate', {
    get: function () { return snap(this).playbackRate; },
    set: function (v) { global.__megi_media_set_num.call(this, 'playbackRate', Number(v)); },
    enumerable: true,
    configurable: true,
  });

  Object.defineProperty(HTMLMediaElement.prototype, 'loop', {
    get: function () { return snap(this).loop; },
    set: function (v) {
      var b = Boolean(v);
      if (b) this.setAttribute('loop', ''); else this.removeAttribute('loop');
      global.__megi_media_set_bool.call(this, 'loop', b);
    },
    enumerable: true,
    configurable: true,
  });

  ['autoplay', 'controls'].forEach(function (attr) {
    Object.defineProperty(HTMLMediaElement.prototype, attr, {
      get: function () { return this.hasAttribute(attr); },
      set: function (v) {
        if (v) this.setAttribute(attr, ''); else this.removeAttribute(attr);
      },
      enumerable: true,
      configurable: true,
    });
  });

  Object.defineProperty(HTMLMediaElement.prototype, 'preload', {
    get: function () { return this.getAttribute('preload') || 'metadata'; },
    set: function (v) { this.setAttribute('preload', String(v)); },
    enumerable: true,
    configurable: true,
  });

  Object.defineProperty(HTMLMediaElement.prototype, 'error', {
    get: function () {
      var code = snap(this).errorCode;
      return code > 0 ? new MediaError(code, 'media error') : null;
    },
    enumerable: true,
    configurable: true,
  });

  Object.defineProperty(HTMLMediaElement.prototype, 'buffered', {
    get: function () {
      var s = snap(this);
      // WHATWG HTML §4.8.11.6: `buffered` reports the ranges that have actually been received
      // and decoded. HAVE_METADATA only means the container header was parsed, so announcing
      // [0, duration] there would claim data the engine never got.
      return new TimeRanges(s.readyState >= 2 && s.duration > 0 ? [[0, s.duration]] : []);
    },
    enumerable: true,
    configurable: true,
  });

  Object.defineProperty(HTMLMediaElement.prototype, 'seekable', {
    get: function () {
      var s = snap(this);
      // Seeking only needs a known duration, not decoded frames (WHATWG HTML §4.8.11.6).
      return new TimeRanges(s.readyState >= 1 && s.duration > 0 ? [[0, s.duration]] : []);
    },
    enumerable: true,
    configurable: true,
  });

  Object.defineProperty(HTMLMediaElement.prototype, 'played', {
    get: function () {
      var s = snap(this);
      return new TimeRanges(s.currentTime > 0 ? [[0, s.currentTime]] : []);
    },
    enumerable: true,
    configurable: true,
  });

  HTMLMediaElement.prototype.canPlayType = function (mime) {
    return global.__megi_media_can_play_type(mime === undefined ? '' : String(mime));
  };

  HTMLMediaElement.prototype.load = function () {
    global.__megi_media_reset.call(this);
  };

  HTMLMediaElement.prototype.play = function () {
    // WHATWG HTML §4.8.11.8: with less than HAVE_CURRENT_DATA there is nothing to render or
    // play. The promise rejects with NotSupportedError instead of resolving as if playback had
    // started, which is what "the engine says it can and then cannot" looked like.
    if (snap(this).readyState < 2) {
      return Promise.reject(new DOMException(
        'The media resource has no decodable data',
        'NotSupportedError'
      ));
    }
    var transitioned = global.__megi_media_play.call(this);
    if (transitioned) {
      fireSimple(this, 'play');
      fireSimple(this, 'playing');
    }
    return Promise.resolve(undefined);
  };

  HTMLMediaElement.prototype.pause = function () {
    var transitioned = global.__megi_media_pause.call(this);
    if (transitioned) {
      fireSimple(this, 'pause');
    }
  };

  function HTMLVideoElement() {
    throw new TypeError('Illegal constructor');
  }
  HTMLVideoElement.prototype = Object.create(HTMLMediaElement.prototype);
  HTMLVideoElement.prototype.constructor = HTMLVideoElement;

  Object.defineProperty(HTMLVideoElement.prototype, 'videoWidth', {
    get: function () { return snap(this).videoWidth; },
    enumerable: true,
    configurable: true,
  });
  Object.defineProperty(HTMLVideoElement.prototype, 'videoHeight', {
    get: function () { return snap(this).videoHeight; },
    enumerable: true,
    configurable: true,
  });
  Object.defineProperty(HTMLVideoElement.prototype, 'poster', {
    get: function () { return this.getAttribute('poster') || ''; },
    set: function (v) { this.setAttribute('poster', String(v)); },
    enumerable: true,
    configurable: true,
  });
  ['width', 'height'].forEach(function (attr) {
    Object.defineProperty(HTMLVideoElement.prototype, attr, {
      get: function () {
        var v = parseInt(this.getAttribute(attr) || '0', 10);
        return v > 0 ? v : 0;
      },
      set: function (v) { this.setAttribute(attr, String(Math.max(0, Number(v) | 0))); },
      enumerable: true,
      configurable: true,
    });
  });

  function HTMLAudioElement() {
    throw new TypeError('Illegal constructor');
  }
  HTMLAudioElement.prototype = Object.create(HTMLMediaElement.prototype);
  HTMLAudioElement.prototype.constructor = HTMLAudioElement;

  function Audio(src) {
    var el = document.createElement('audio');
    el.setAttribute('preload', 'auto');
    if (src !== undefined) {
      el.setAttribute('src', String(src));
    }
    return el;
  }
  Audio.prototype = HTMLAudioElement.prototype;

  function HTMLSourceElement() {
    throw new TypeError('Illegal constructor');
  }
  HTMLSourceElement.prototype = Object.create(HTMLElemCtor.prototype);
  HTMLSourceElement.prototype.constructor = HTMLSourceElement;
  ['src', 'type', 'media'].forEach(function (attr) {
    Object.defineProperty(HTMLSourceElement.prototype, attr, {
      get: function () { return this.getAttribute(attr) || ''; },
      set: function (v) { this.setAttribute(attr, String(v)); },
      enumerable: true,
      configurable: true,
    });
  });

  // WebIDL §3.7.5: interface objects and their prototype objects expose @@toStringTag with the
  // interface identifier, so `Object.prototype.toString.call(video)` is
  // "[object HTMLVideoElement]" instead of "[object Object]".
  function setInterfaceTag(ctor, name) {
    [ctor, ctor.prototype].forEach(function (target) {
      Object.defineProperty(target, Symbol.toStringTag, {
        value: name,
        writable: false,
        enumerable: false,
        configurable: true,
      });
    });
  }
  setInterfaceTag(MediaError, 'MediaError');
  setInterfaceTag(TimeRanges, 'TimeRanges');
  setInterfaceTag(HTMLMediaElement, 'HTMLMediaElement');
  setInterfaceTag(HTMLVideoElement, 'HTMLVideoElement');
  setInterfaceTag(HTMLAudioElement, 'HTMLAudioElement');
  setInterfaceTag(HTMLSourceElement, 'HTMLSourceElement');

  global.MediaError = MediaError;
  global.TimeRanges = TimeRanges;
  global.HTMLMediaElement = HTMLMediaElement;
  global.HTMLVideoElement = HTMLVideoElement;
  global.HTMLAudioElement = HTMLAudioElement;
  global.Audio = Audio;
  global.HTMLSourceElement = HTMLSourceElement;
})(globalThis);
