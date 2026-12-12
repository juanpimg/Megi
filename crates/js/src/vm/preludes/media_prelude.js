// Lazy media/MSE install: the media and MSE preludes below are function
// bodies (lazy-parsed by the VM) that only run when a page first touches a
// media surface -- a media-element wrapper, one of their globals, or one of
// the host-object properties they patch (document.pictureInPicture*,
// navigator.mediaCapabilities/requestMediaKeySystemAccess,
// URL.createObjectURL/revokeObjectURL). Pages with no media skip their
// parse/compile/execution entirely.
var __megiMediaInstalled = false;
function __megiInstallMedia() {
  if (__megiMediaInstalled) { return; }
  __megiMediaInstalled = true;
  var names = ["VTTCue", "TextTrack", "TextTrackList", "MediaError", "TimeRanges", "HTMLMediaElement", "HTMLVideoElement", "HTMLAudioElement", "Audio", "HTMLSourceElement"];
  for (var i = 0; i < names.length; i++) { delete window[names[i]]; }
  __megiMediaBody(window);
  // Wire the native <video>/<audio> tag prototypes (host-kept map) into the
  // prelude interface chains: wrapper -> tag proto -> HTMLVideoElement
  // .prototype -> HTMLMediaElement.prototype. The eager install did this in
  // Rust right after evaluating the prelude.
  try {
    var __tagProtos = window.__megiTagProtos;
    if (__tagProtos) {
      if (__tagProtos.video && window.HTMLVideoElement && window.HTMLVideoElement.prototype) {
        Object.setPrototypeOf(__tagProtos.video, window.HTMLVideoElement.prototype);
      }
      if (__tagProtos.audio && window.HTMLAudioElement && window.HTMLAudioElement.prototype) {
        Object.setPrototypeOf(__tagProtos.audio, window.HTMLAudioElement.prototype);
      }
    }
  } catch (e) {}
  __megiInstallMse();
}
function __megiMediaAccessor(name) {
  return {
    get: function () { __megiInstallMedia(); return window[name]; },
    set: function (v) { __megiInstallMedia(); window[name] = v; }
  };
}
(function () {
  var names = ["VTTCue", "TextTrack", "TextTrackList", "MediaError", "TimeRanges", "HTMLMediaElement", "HTMLVideoElement", "HTMLAudioElement", "Audio", "HTMLSourceElement"];
  for (var i = 0; i < names.length; i++) {
    var d = __megiMediaAccessor(names[i]);
    Object.defineProperty(window, names[i], { get: d.get, set: d.set, configurable: true, enumerable: true });
  }
  if (typeof document !== "undefined" && document) {
    ["pictureInPictureEnabled", "pictureInPictureElement", "exitPictureInPicture"].forEach(function (p) {
      Object.defineProperty(document, p, {
        get: function () { __megiInstallMedia(); return document[p]; },
        set: function (v) { __megiInstallMedia(); document[p] = v; },
        configurable: true, enumerable: true
      });
    });
  }
  if (typeof navigator === "object" && navigator) {
    ["mediaCapabilities", "requestMediaKeySystemAccess"].forEach(function (p) {
      Object.defineProperty(navigator, p, {
        get: function () { __megiInstallMedia(); return navigator[p]; },
        set: function (v) { __megiInstallMedia(); navigator[p] = v; },
        configurable: true, enumerable: true
      });
    });
  }
})();
// M6#6: HTMLMediaElement, HTMLVideoElement, HTMLAudioElement, HTMLSourceElement, MediaError, TimeRanges.
function __megiMediaBody(global) {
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
      if (this._megiErrorCode > 0) {
        return new MediaError(this._megiErrorCode, this._megiErrorMsg || 'media error');
      }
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

  // TextTrack / VTTCue / requestVideoFrameCallback / PictureInPicture / MediaCapabilities
  function VTTCue(startTime, endTime, text) {
    this.startTime = Number(startTime) || 0;
    this.endTime = Number(endTime) || 0;
    this.text = text === undefined ? '' : String(text);
    this.id = '';
    this.pauseOnExit = false;
  }

  function TextTrack(kind, label, language) {
    this.kind = kind || 'subtitles';
    this.label = label || '';
    this.language = language || '';
    this.mode = 'hidden';
    this.cues = [];
    this.activeCues = [];
    this.oncuechange = null;
  }
  TextTrack.prototype.addCue = function (cue) {
    if (cue) this.cues.push(cue);
  };
  TextTrack.prototype.removeCue = function (cue) {
    var idx = this.cues.indexOf(cue);
    if (idx >= 0) this.cues.splice(idx, 1);
  };

  function TextTrackList() {
    this._tracks = [];
  }
  Object.defineProperty(TextTrackList.prototype, 'length', {
    get: function () { return this._tracks.length; },
    enumerable: true,
    configurable: true,
  });
  TextTrackList.prototype._push = function (track) {
    var i = this._tracks.length;
    this._tracks.push(track);
    this[i] = track;
  };
  TextTrackList.prototype.getTrackById = function (id) {
    for (var i = 0; i < this._tracks.length; i++) {
      if (this._tracks[i].id === id) return this._tracks[i];
    }
    return null;
  };
  if (typeof Symbol !== 'undefined' && Symbol.iterator) {
    TextTrackList.prototype[Symbol.iterator] = function () {
      var idx = 0;
      var items = this._tracks;
      return {
        next: function () {
          return idx < items.length ? { value: items[idx++], done: false } : { value: undefined, done: true };
        }
      };
    };
  }

  Object.defineProperty(HTMLMediaElement.prototype, 'textTracks', {
    get: function () {
      if (!this._megiTextTracks) this._megiTextTracks = new TextTrackList();
      return this._megiTextTracks;
    },
    enumerable: true,
    configurable: true,
  });
  HTMLMediaElement.prototype.addTextTrack = function (kind, label, language) {
    var list = this.textTracks;
    var track = new TextTrack(kind, label, language);
    list._push(track);
    return track;
  };

  var vfcSeq = 0;
  var vfcPending = Object.create(null);
  HTMLVideoElement.prototype.requestVideoFrameCallback = function (cb) {
    if (typeof cb !== 'function') throw new TypeError('requestVideoFrameCallback requires a callback');
    var id = ++vfcSeq;
    var el = this;
    vfcPending[id] = true;
    var schedule = typeof global.requestAnimationFrame === 'function'
      ? global.requestAnimationFrame
      : function (fn) { return setTimeout(function () { fn(Date.now()); }, 16); };
    schedule(function (now) {
      if (!vfcPending[id]) return;
      delete vfcPending[id];
      var t = typeof now === 'number' ? now : Date.now();
      cb(t, {
        presentationTime: t,
        expectedDisplayTime: t + 16.6,
        width: el.videoWidth || el.width || 0,
        height: el.videoHeight || el.height || 0,
        mediaTime: Number(el.currentTime) || 0,
        presentedFrames: id,
      });
    });
    return id;
  };
  HTMLVideoElement.prototype.cancelVideoFrameCallback = function (id) {
    delete vfcPending[id];
  };

  HTMLVideoElement.prototype.requestPictureInPicture = function () {
    var el = this;
    if (typeof global.document !== 'undefined') {
      global.document._megiPipElement = el;
    }
    fireSimple(el, 'enterpictureinpicture');
    return Promise.resolve({
      width: el.videoWidth || el.width || 300,
      height: el.videoHeight || el.height || 150,
      onresize: null,
    });
  };
  if (typeof global.document !== 'undefined') {
    Object.defineProperty(global.document, 'pictureInPictureEnabled', {
      get: function () { return true; },
      configurable: true,
    });
    Object.defineProperty(global.document, 'pictureInPictureElement', {
      get: function () { return global.document._megiPipElement || null; },
      configurable: true,
    });
    global.document.exitPictureInPicture = function () {
      var prev = global.document._megiPipElement;
      global.document._megiPipElement = null;
      if (prev) fireSimple(prev, 'leavepictureinpicture');
      return Promise.resolve();
    };
  }

  if (typeof global.navigator === 'object' && global.navigator) {
    global.navigator.mediaCapabilities = {
      decodingInfo: function (config) {
        if (!config || typeof config !== 'object') {
          return Promise.reject(new TypeError('Invalid MediaDecodingConfiguration'));
        }
        var ok = true;
        var check = function (mime) {
          if (config.type === 'media-source' && global.MediaSource && typeof global.MediaSource.isTypeSupported === 'function') {
            return global.MediaSource.isTypeSupported(mime);
          }
          return Boolean(can_play_type_call(mime));
        };
        function can_play_type_call(mime) {
          return HTMLMediaElement.prototype.canPlayType.call({}, mime);
        }
        if (config.video && config.video.contentType) {
          ok = ok && check(config.video.contentType);
        }
        if (config.audio && config.audio.contentType) {
          ok = ok && check(config.audio.contentType);
        }
        return Promise.resolve({
          supported: ok,
          smooth: ok,
          powerEfficient: false,
          keySystemAccess: null,
        });
      }
    };
    global.navigator.requestMediaKeySystemAccess = function (keySystem, configs) {
      var sys = keySystem === undefined ? '' : String(keySystem);
      if (!sys || !Array.isArray(configs) || configs.length === 0) {
        return Promise.reject(new TypeError('Invalid keySystem or supportedConfigurations'));
      }
      var err = typeof global.DOMException === 'function'
        ? new global.DOMException('Encrypted Media Extensions (EME) CDM is not available for ' + sys, 'NotSupportedError')
        : Object.assign(new Error('No CDM available'), { name: 'NotSupportedError' });
      return Promise.reject(err);
    };
  }

  global.VTTCue = VTTCue;
  global.TextTrack = TextTrack;
  global.TextTrackList = TextTrackList;
  global.MediaError = MediaError;
  global.TimeRanges = TimeRanges;
  global.HTMLMediaElement = HTMLMediaElement;
  global.HTMLVideoElement = HTMLVideoElement;
  global.HTMLAudioElement = HTMLAudioElement;
  global.Audio = Audio;
  global.HTMLSourceElement = HTMLSourceElement;
}
