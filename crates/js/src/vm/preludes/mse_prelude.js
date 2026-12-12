var __megiMseInstalled = false;
function __megiInstallMse() {
  if (__megiMseInstalled) { return; }
  __megiMseInstalled = true;
  var names = ["MediaSource", "SourceBuffer", "SourceBufferList"];
  for (var i = 0; i < names.length; i++) { delete window[names[i]]; }
  __megiMseBody(window);
}
function __megiMseAccessor(name) {
  return {
    get: function () { __megiInstallMse(); return window[name]; },
    set: function (v) { __megiInstallMse(); window[name] = v; }
  };
}
(function () {
  var names = ["MediaSource", "SourceBuffer", "SourceBufferList"];
  for (var i = 0; i < names.length; i++) {
    var d = __megiMseAccessor(names[i]);
    Object.defineProperty(window, names[i], { get: d.get, set: d.set, configurable: true, enumerable: true });
  }
  if (typeof URL === "function") {
    ["createObjectURL", "revokeObjectURL"].forEach(function (p) {
      Object.defineProperty(URL, p, {
        get: function () { __megiInstallMse(); return URL[p]; },
        set: function (v) { __megiInstallMse(); URL[p] = v; },
        configurable: true, enumerable: true
      });
    });
  }
})();
// YT-2: W3C Media Source Extensions (MediaSource, SourceBuffer, SourceBufferList, ObjectURL link).
function __megiMseBody(global) {
  'use strict';

  var mseUrlRegistry = typeof Map === 'function' ? new Map() : null;
  var mseUrlSeq = 0;

  function makeSimpleEvent(type) {
    if (typeof Event === 'function') {
      return new Event(type);
    }
    return { type: type, target: null, currentTarget: null };
  }

  function mixinEventTarget(target) {
    target._listeners = Object.create(null);
  }

  function addEv(target, type, fn) {
    if (typeof fn !== 'function') return;
    var list = target._listeners[type] || (target._listeners[type] = []);
    if (list.indexOf(fn) < 0) list.push(fn);
  }

  function remEv(target, type, fn) {
    var list = target._listeners[type];
    if (!list) return;
    target._listeners[type] = list.filter(function (f) { return f !== fn; });
  }

  function fireEv(target, type) {
    var ev = makeSimpleEvent(type);
    try { ev.target = target; ev.currentTarget = target; } catch (_e) {}
    var prop = target['on' + type];
    if (typeof prop === 'function') {
      try { prop.call(target, ev); } catch (_e2) {}
    }
    var list = (target._listeners && target._listeners[type]) ? target._listeners[type].slice() : [];
    for (var i = 0; i < list.length; i++) {
      try { list[i].call(target, ev); } catch (_e3) {}
    }
    return true;
  }

  function dispatchElementEvent(el, type) {
    if (!el || typeof el !== 'object') return;
    var ev = makeSimpleEvent(type);
    if (typeof el.dispatchEvent === 'function') {
      try { el.dispatchEvent(ev); } catch (_e) {}
    } else {
      fireEv(el, type);
    }
  }

  function computeMseReadyState(ms) {
    if (!ms) return 0;
    var ranges = collectRanges(ms.sourceBuffers._items);
    if (ranges.length > 0) return 4;
    if (!Number.isNaN(ms._duration)) return 1;
    return 0;
  }

  function notifyMediaReady(ms) {
    if (!ms || !ms._mediaElement) return;
    var video = ms._mediaElement;
    var prev = video._megiLastReadyState || 0;
    var next = computeMseReadyState(ms);
    var prevDur = video._megiLastDuration;
    var dur = ms.duration;
    if (typeof dur === 'number' && !Number.isNaN(dur) && dur !== prevDur) {
      video._megiLastDuration = dur;
      dispatchElementEvent(video, 'durationchange');
    }
    if (prev < 1 && next >= 1) dispatchElementEvent(video, 'loadedmetadata');
    if (prev < 2 && next >= 2) dispatchElementEvent(video, 'loadeddata');
    if (prev < 3 && next >= 3) dispatchElementEvent(video, 'canplay');
    if (prev < 4 && next >= 4) dispatchElementEvent(video, 'canplaythrough');
    video._megiLastReadyState = next;
    if (next >= 2 && video._megiPlayRequested && !video._megiPlayingDispatched) {
      video._megiPlayingDispatched = true;
      if (typeof global.__megi_media_play === 'function') {
        try { global.__megi_media_play.call(video); } catch (_e) {}
      }
      dispatchElementEvent(video, 'playing');
    }
  }

  function mergeRange(ranges, start, end) {
    if (!(end > start)) return ranges.slice();
    var out = [];
    var inserted = false;
    var cs = start;
    var ce = end;
    for (var i = 0; i < ranges.length; i++) {
      var rs = ranges[i][0];
      var re = ranges[i][1];
      if (re < cs - 1e-6) {
        out.push([rs, re]);
      } else if (rs > ce + 1e-6) {
        if (!inserted) {
          out.push([cs, ce]);
          inserted = true;
        }
        out.push([rs, re]);
      } else {
        if (rs < cs) cs = rs;
        if (re > ce) ce = re;
      }
    }
    if (!inserted) out.push([cs, ce]);
    return out;
  }

  function removeRange(ranges, start, end) {
    if (!(end > start)) return ranges.slice();
    var out = [];
    for (var i = 0; i < ranges.length; i++) {
      var rs = ranges[i][0];
      var re = ranges[i][1];
      if (re <= start || rs >= end) {
        out.push([rs, re]);
      } else {
        if (rs < start) out.push([rs, start]);
        if (re > end) out.push([end, re]);
      }
    }
    return out;
  }

  function collectRanges(sourceBuffers) {
    var all = [];
    for (var i = 0; i < sourceBuffers.length; i++) {
      var rs = sourceBuffers[i]._ranges || [];
      for (var j = 0; j < rs.length; j++) {
        all = mergeRange(all, rs[j][0], rs[j][1]);
      }
    }
    return all;
  }

  function SourceBufferList() {
    mixinEventTarget(this);
    this._items = [];
    this.onaddsourcebuffer = null;
    this.onremovesourcebuffer = null;
  }
  Object.defineProperty(SourceBufferList.prototype, 'length', {
    get: function () { return this._items.length; },
    enumerable: true,
    configurable: true,
  });
  SourceBufferList.prototype.addEventListener = function (t, fn) { addEv(this, t, fn); };
  SourceBufferList.prototype.removeEventListener = function (t, fn) { remEv(this, t, fn); };
  SourceBufferList.prototype.dispatchEvent = function (ev) { return fireEv(this, ev && ev.type); };
  if (typeof Symbol !== 'undefined' && Symbol.iterator) {
    SourceBufferList.prototype[Symbol.iterator] = function () {
      var idx = 0;
      var items = this._items;
      return {
        next: function () {
          return idx < items.length ? { value: items[idx++], done: false } : { value: undefined, done: true };
        }
      };
    };
  }
  SourceBufferList.prototype._push = function (sb) {
    var idx = this._items.length;
    this._items.push(sb);
    this[idx] = sb;
    fireEv(this, 'addsourcebuffer');
  };
  SourceBufferList.prototype._remove = function (sb) {
    var pos = this._items.indexOf(sb);
    if (pos < 0) return;
    for (var i = 0; i < this._items.length; i++) delete this[i];
    this._items.splice(pos, 1);
    for (var j = 0; j < this._items.length; j++) this[j] = this._items[j];
    fireEv(this, 'removesourcebuffer');
  };

  function toUint8View(data) {
    if (data instanceof Uint8Array) return data;
    if (data && typeof ArrayBuffer !== 'undefined' && ArrayBuffer.isView && ArrayBuffer.isView(data)) {
      return new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
    }
    if (typeof ArrayBuffer !== 'undefined' && data instanceof ArrayBuffer) {
      return new Uint8Array(data);
    }
    return new Uint8Array(0);
  }

  function concatUint8(prev, next) {
    var total = prev.byteLength + next.byteLength;
    var merged = new Uint8Array(total);
    merged.set(prev, 0);
    merged.set(next, prev.byteLength);
    return merged;
  }

  // ISO-BMFF init segments (`ftyp`+`moov`) are small; keep only those bytes so a
  // media segment can be decoded without re-sending the whole append history.
  // W3C MSE §3.5.5 appendBuffer: a SourceBuffer does not retain prior media data.
  var MAX_INIT_SEGMENT_BYTES = 1 << 20;

  function isInitOnlyInfo(info) {
    return Boolean(info && (info.initOnly ||
      (typeof info.initDuration === 'number' && typeof info.segmentStart !== 'number')));
  }

  function SourceBuffer(mediaSource, mime) {
    mixinEventTarget(this);
    this._mediaSource = mediaSource;
    this._mime = String(mime || '');
    this._ranges = [];
    this._appended = new Uint8Array(0);
    this._initBytes = new Uint8Array(0);
    this._rollbackLen = 0;
    this._decoded = null;
    this._opSeq = 0;
    this._timescale = 1000;
    this.mode = 'segments';
    this.updating = false;
    this.timestampOffset = 0;
    this.appendWindowStart = 0;
    this.appendWindowEnd = Infinity;
    this.onupdatestart = null;
    this.onupdate = null;
    this.onupdateend = null;
    this.onerror = null;
    this.onabort = null;
  }
  Object.defineProperty(SourceBuffer.prototype, 'buffered', {
    get: function () {
      var TimeRangesCtor = global.TimeRanges;
      return TimeRangesCtor ? new TimeRangesCtor(this._ranges.slice()) : { length: this._ranges.length };
    },
    enumerable: true,
    configurable: true,
  });
  SourceBuffer.prototype.addEventListener = function (t, fn) { addEv(this, t, fn); };
  SourceBuffer.prototype.removeEventListener = function (t, fn) { remEv(this, t, fn); };
  SourceBuffer.prototype.dispatchEvent = function (ev) { return fireEv(this, ev && ev.type); };

  SourceBuffer.prototype.appendBuffer = function (data) {
    if (!this._mediaSource || this._mediaSource.readyState === 'closed') {
      throw new DOMException('SourceBuffer has been removed from MediaSource', 'InvalidStateError');
    }
    if (this.updating) {
      throw new DOMException('SourceBuffer is already updating', 'InvalidStateError');
    }
    var ms = this._mediaSource;
    if (ms.readyState === 'ended') {
      ms._readyState = 'open';
      queueMicrotask(function () {
        if (ms.readyState === 'open') fireEv(ms, 'sourceopen');
      });
    }
    var info = global.__megi_mse_inspect_segment(data, this._timescale);
    if (info && info.timescale > 0) this._timescale = info.timescale;
    var isInitAppend = isInitOnlyInfo(info);
    var view = toUint8View(data);
    if (isInitAppend && view.byteLength <= MAX_INIT_SEGMENT_BYTES) {
      this._initBytes = view.slice();
    }
    // W3C MSE §3.5.5: only the init segment plus the current media segment are
    // handed to the decoder. Never re-send the accumulated append history.
    this._appended = isInitAppend ? new Uint8Array(0) : concatUint8(this._initBytes, view);
    this.updating = true;
    var sb = this;
    var seq = ++this._opSeq;
    queueMicrotask(function () {
      if (sb._opSeq !== seq || !sb.updating) return;
      fireEv(sb, 'updatestart');
      if (info && info.encrypted) {
        sb._appended = new Uint8Array(0);
        sb.updating = false;
        if (ms && ms._mediaElement) {
          ms._mediaElement._megiErrorCode = 4;
          ms._mediaElement._megiErrorMsg = 'EME/DRM encrypted streams are not supported without a CDM';
          if (typeof Event === 'function' && typeof ms._mediaElement.dispatchEvent === 'function') {
            try { ms._mediaElement.dispatchEvent(new Event('error')); } catch (_e) {}
          }
        }
        fireEv(sb, 'error');
        fireEv(sb, 'updateend');
        return;
      }
      if (info && typeof info.initDuration === 'number' && !Number.isNaN(info.initDuration)) {
        if (Number.isNaN(ms._duration) || info.initDuration > ms._duration) {
          ms._duration = info.initDuration;
        }
      }
      // ISO-BMFF `tfdt`/`trun` carry the real media timeline. The Rust decoder
      // emits segment-relative PTS, so shift by the container's decode time
      // (W3C MSE §3.5.5, ISO/IEC 14496-12 §8.8.7). Without this, a YouTube
      // segment at t=120 s renders as if it were at t=0 and A/V drifts apart.
      var spanStart = (info && Number.isFinite(info.segmentStart))
        ? Math.max(0, info.segmentStart)
        : 0;
      var decodeOffset = sb.timestampOffset + spanStart;
      var decoded = (!isInitAppend && typeof global.__megi_mse_decode === 'function')
        ? global.__megi_mse_decode(sb._appended, sb._mime, ms._mediaElement, decodeOffset)
        : null;
      if (decoded && decoded.hasProvider) {
        if (!decoded.ok) {
          sb.updating = false;
          fireEv(sb, 'error');
          fireEv(sb, 'updateend');
          return;
        }
        sb._decoded = decoded;
        var spanEnd = (info && typeof info.segmentEnd === 'number')
          ? info.segmentEnd
          : (typeof decoded.durationSecs === 'number' ? decoded.durationSecs : 0);
        var ds = Math.max(sb.appendWindowStart, spanStart + sb.timestampOffset);
        var de = Math.min(sb.appendWindowEnd, spanEnd + sb.timestampOffset);
        if (de > ds) {
          sb._ranges = mergeRange(sb._ranges, ds, de);
          if (Number.isNaN(ms._duration) || de > ms._duration) {
            ms._duration = de;
          }
        }
      } else if (info && typeof info.segmentStart === 'number' && typeof info.segmentEnd === 'number') {
        var s = Math.max(sb.appendWindowStart, info.segmentStart + sb.timestampOffset);
        var e = Math.min(sb.appendWindowEnd, info.segmentEnd + sb.timestampOffset);
        if (e > s) {
          sb._ranges = mergeRange(sb._ranges, s, e);
          if (Number.isNaN(ms._duration) || e > ms._duration) {
            ms._duration = e;
          }
        }
      }
      sb.updating = false;
      notifyMediaReady(ms);
      fireEv(sb, 'update');
      fireEv(sb, 'updateend');
    });
  };

  SourceBuffer.prototype.remove = function (start, end) {
    if (!this._mediaSource || this._mediaSource.readyState === 'closed') {
      throw new DOMException('SourceBuffer has been removed from MediaSource', 'InvalidStateError');
    }
    var s = Number(start);
    var e = Number(end);
    if (!Number.isFinite(s) || s < 0 || e < s) {
      throw new TypeError('Invalid remove range');
    }
    if (this.updating) {
      throw new DOMException('SourceBuffer is already updating', 'InvalidStateError');
    }
    if (this._mediaSource.readyState === 'ended') {
      this._mediaSource._readyState = 'open';
    }
    this.updating = true;
    var sb = this;
    var ms = this._mediaSource;
    var seq = ++this._opSeq;
    queueMicrotask(function () {
      if (sb._opSeq !== seq || !sb.updating) return;
      fireEv(sb, 'updatestart');
      sb._ranges = removeRange(sb._ranges, s, e);
      if (ms && ms._mediaElement && typeof global.__megi_mse_remove === 'function') {
        global.__megi_mse_remove(ms._mediaElement, s, e);
      }
      sb.updating = false;
      notifyMediaReady(ms);
      fireEv(sb, 'update');
      fireEv(sb, 'updateend');
    });
  };

  SourceBuffer.prototype.abort = function () {
    if (!this._mediaSource || this._mediaSource.readyState === 'closed') {
      throw new DOMException('SourceBuffer has been removed from MediaSource', 'InvalidStateError');
    }
    this._opSeq++;
    if (this.updating) {
      this._appended = new Uint8Array(0);
      this.updating = false;
      fireEv(this, 'abort');
      fireEv(this, 'updateend');
    }
  };

  SourceBuffer.prototype.changeType = function (mime) {
    if (!this._mediaSource || this._mediaSource.readyState === 'closed') {
      throw new DOMException('SourceBuffer has been removed from MediaSource', 'InvalidStateError');
    }
    if (this.updating) {
      throw new DOMException('SourceBuffer is already updating', 'InvalidStateError');
    }
    if (!MediaSource.isTypeSupported(mime)) {
      throw new DOMException('Unsupported MSE MIME type: ' + mime, 'NotSupportedError');
    }
    if (this._mediaSource.readyState === 'ended') {
      this._mediaSource._readyState = 'open';
    }
    this._mime = String(mime);
    this._appended = new Uint8Array(0);
    this._initBytes = new Uint8Array(0);
    this._rollbackLen = 0;
  };

  function MediaSource() {
    mixinEventTarget(this);
    this._readyState = 'closed';
    this._duration = NaN;
    this._mediaElement = null;
    this._liveSeekable = null;
    this.sourceBuffers = new SourceBufferList();
    this.activeSourceBuffers = new SourceBufferList();
    this.onsourceopen = null;
    this.onsourceended = null;
    this.onsourceclose = null;
  }
  Object.defineProperty(MediaSource.prototype, 'readyState', {
    get: function () { return this._readyState; },
    enumerable: true,
    configurable: true,
  });
  Object.defineProperty(MediaSource.prototype, 'duration', {
    get: function () { return this._readyState === 'closed' ? NaN : this._duration; },
    set: function (v) {
      var n = Number(v);
      if (Number.isNaN(n) || n < 0) throw new TypeError('Invalid MediaSource duration');
      this._duration = n;
    },
    enumerable: true,
    configurable: true,
  });
  MediaSource.prototype.addEventListener = function (t, fn) { addEv(this, t, fn); };
  MediaSource.prototype.removeEventListener = function (t, fn) { remEv(this, t, fn); };
  MediaSource.prototype.dispatchEvent = function (ev) { return fireEv(this, ev && ev.type); };

  MediaSource.isTypeSupported = function (mime) {
    return Boolean(global.__megi_mse_is_type_supported(mime === undefined ? '' : String(mime)));
  };

  MediaSource.prototype.addSourceBuffer = function (mime) {
    if (this._readyState !== 'open') {
      throw new DOMException('MediaSource is not open', 'InvalidStateError');
    }
    if (!MediaSource.isTypeSupported(mime)) {
      throw new DOMException('Unsupported MSE MIME type: ' + mime, 'NotSupportedError');
    }
    var sb = new SourceBuffer(this, mime);
    this.sourceBuffers._push(sb);
    this.activeSourceBuffers._push(sb);
    return sb;
  };

  MediaSource.prototype.removeSourceBuffer = function (sb) {
    this.sourceBuffers._remove(sb);
    this.activeSourceBuffers._remove(sb);
  };

  MediaSource.prototype.endOfStream = function () {
    if (this._readyState !== 'open') return;
    this._readyState = 'ended';
    var ranges = collectRanges(this.sourceBuffers._items);
    if (ranges.length > 0) {
      var maxEnd = ranges[ranges.length - 1][1];
      if (Number.isNaN(this._duration) || maxEnd > this._duration) {
        this._duration = maxEnd;
      }
    }
    var ms = this;
    queueMicrotask(function () {
      fireEv(ms, 'sourceended');
    });
  };

  MediaSource.prototype.setLiveSeekableRange = function (start, end) {
    this._liveSeekable = [Number(start), Number(end)];
  };
  MediaSource.prototype.clearLiveSeekableRange = function () {
    this._liveSeekable = null;
  };

  MediaSource.prototype._attachTo = function (video, srcUrl) {
    this._mediaElement = video;
    if (video && typeof global.__megi_mse_attach === 'function') {
      global.__megi_mse_attach(video, srcUrl || 'blob:megi/mse-object');
    }
    if (this._readyState === 'closed') {
      this._readyState = 'open';
      var ms = this;
      queueMicrotask(function () {
        fireEv(ms, 'sourceopen');
      });
    }
  };

  MediaSource.prototype._detach = function () {
    var prev = this._mediaElement;
    this._mediaElement = null;
    if (prev && typeof global.__megi_mse_detach === 'function') {
      global.__megi_mse_detach(prev);
    }
    if (this._readyState !== 'closed') {
      this._readyState = 'closed';
      fireEv(this, 'sourceclose');
    }
  };

  if (typeof global.URL === 'function' || (global.URL && typeof global.URL === 'object')) {
    var prevCreate = global.URL.createObjectURL;
    var prevRevoke = global.URL.revokeObjectURL;
    global.URL.createObjectURL = function (obj) {
      if (obj instanceof MediaSource && mseUrlRegistry) {
        var url = 'blob:megi/mse-' + (++mseUrlSeq);
        mseUrlRegistry.set(url, obj);
        return url;
      }
      return typeof prevCreate === 'function'
        ? prevCreate.call(this, obj)
        : 'blob:megi/' + (++mseUrlSeq);
    };
    global.URL.revokeObjectURL = function (url) {
      if (mseUrlRegistry) mseUrlRegistry.delete(String(url));
      if (typeof prevRevoke === 'function') prevRevoke.call(this, url);
    };
  }

  var proto = global.HTMLMediaElement && global.HTMLMediaElement.prototype;
  if (proto) {
    var origSrcDesc = Object.getOwnPropertyDescriptor(proto, 'src');
    var origDurDesc = Object.getOwnPropertyDescriptor(proto, 'duration');
    var origReadyDesc = Object.getOwnPropertyDescriptor(proto, 'readyState');
    var origBufDesc = Object.getOwnPropertyDescriptor(proto, 'buffered');
    var origSeekDesc = Object.getOwnPropertyDescriptor(proto, 'seekable');
    var origPlay = proto.play;

    Object.defineProperty(proto, 'srcObject', {
      get: function () { return this._megiSrcObject || null; },
      set: function (obj) {
        if (this._megiMediaSource) this._megiMediaSource._detach();
        this._megiSrcObject = obj || null;
        this._megiMediaSource = (obj instanceof MediaSource) ? obj : null;
        if (this._megiMediaSource) this._megiMediaSource._attachTo(this);
      },
      enumerable: true,
      configurable: true,
    });

  global.__megi_mse_on_set_src = function (v) {
    if (!this || typeof this !== 'object') return;
    var tag = typeof this.tagName === 'string' ? this.tagName.toUpperCase() : '';
    if (tag !== 'VIDEO' && tag !== 'AUDIO') return;
    var s = String(v);
    if (this._megiMediaSource) {
      this._megiMediaSource._detach();
      this._megiMediaSource = null;
    }
    if (typeof global.__megi_media_reset === 'function') {
      try { global.__megi_media_reset.call(this); } catch (_e) {}
    }
    var ms = mseUrlRegistry ? mseUrlRegistry.get(s) : null;
    if (ms) {
      this._megiMediaSource = ms;
      ms._attachTo(this, s);
    }
  };

  if (typeof origSrcDesc === 'object' || true) {
    if (origSrcDesc && origSrcDesc.set) {
      Object.defineProperty(proto, 'src', {
        get: origSrcDesc.get,
        set: function (v) {
          var s = String(v);
          origSrcDesc.set.call(this, s);
          global.__megi_mse_on_set_src.call(this, s);
        },
        enumerable: true,
        configurable: true,
      });
    }
  }

    if (origDurDesc && origDurDesc.get) {
      Object.defineProperty(proto, 'duration', {
        get: function () {
          if (this._megiMediaSource) return this._megiMediaSource.duration;
          return origDurDesc.get.call(this);
        },
        enumerable: true,
        configurable: true,
      });
    }

    if (origReadyDesc && origReadyDesc.get) {
      Object.defineProperty(proto, 'readyState', {
        get: function () {
          if (this._megiMediaSource) {
            var ranges = collectRanges(this._megiMediaSource.sourceBuffers._items);
            if (ranges.length > 0) return 4;
            if (!Number.isNaN(this._megiMediaSource._duration)) return 1;
          }
          return origReadyDesc.get.call(this);
        },
        enumerable: true,
        configurable: true,
      });
    }

    if (origBufDesc && origBufDesc.get) {
      Object.defineProperty(proto, 'buffered', {
        get: function () {
          if (this._megiMediaSource) {
            var ranges = collectRanges(this._megiMediaSource.sourceBuffers._items);
            return new global.TimeRanges(ranges);
          }
          return origBufDesc.get.call(this);
        },
        enumerable: true,
        configurable: true,
      });
    }

    if (origSeekDesc && origSeekDesc.get) {
      Object.defineProperty(proto, 'seekable', {
        get: function () {
          if (this._megiMediaSource && !Number.isNaN(this._megiMediaSource.duration) && this._megiMediaSource.duration > 0) {
            return new global.TimeRanges([[0, this._megiMediaSource.duration]]);
          }
          return origSeekDesc.get.call(this);
        },
        enumerable: true,
        configurable: true,
      });
    }

    if (typeof origPlay === 'function') {
      proto.play = function () {
        if (this._megiMediaSource) {
          this._megiPlayRequested = true;
          if (typeof global.__megi_media_play === 'function') {
            try { global.__megi_media_play.call(this); } catch (_e) {}
          }
          if (!this._megiPlayDispatched) {
            this._megiPlayDispatched = true;
            dispatchElementEvent(this, 'play');
          }
          var ready = computeMseReadyState(this._megiMediaSource);
          if (ready >= 2 && !this._megiPlayingDispatched) {
            this._megiPlayingDispatched = true;
            dispatchElementEvent(this, 'playing');
          }
          return Promise.resolve(undefined);
        }
        return origPlay.call(this);
      };
    }
    var origPause = proto.pause;
    if (typeof origPause === 'function') {
      proto.pause = function () {
        if (this._megiMediaSource) {
          this._megiPlayRequested = false;
          this._megiPlayDispatched = false;
          this._megiPlayingDispatched = false;
          if (typeof global.__megi_media_pause === 'function') {
            try { global.__megi_media_pause.call(this); } catch (_e) {}
          }
          dispatchElementEvent(this, 'pause');
          return;
        }
        origPause.call(this);
      };
    }
  }

  global.MediaSource = MediaSource;
  global.SourceBuffer = SourceBuffer;
  global.SourceBufferList = SourceBufferList;
}
