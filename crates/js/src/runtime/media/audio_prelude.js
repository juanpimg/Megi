// Web Audio API for the YouTube player: AudioContext, graph nodes, buffers and decodeAudioData.
// Native hooks (`__megi_audio_*`) provide the clock, buffer allocation, WAV decoding and
// MediaElementSource binding; the graph/parameter behaviour lives here in strict JS.
(function (global) {
  'use strict';

  function native(name) {
    return typeof global[name] === 'function' ? global[name] : null;
  }

  // ---- AudioParam ---------------------------------------------------------
  // A minimal AudioParam: a settable value plus a linear ramp usable by players that
  // fade volume. `value` is backed by a native slot so native code can read it.
  function AudioParam(defaultValue, min, max, slot) {
    this._slot = slot;
    this._value = defaultValue;
    this.defaultValue = defaultValue;
    this.minValue = min;
    this.maxValue = max;
    this.automation = [];
  }
  Object.defineProperty(AudioParam.prototype, 'value', {
    get: function () { return this._value; },
    set: function (v) {
      var n = Number(v);
      if (!isFinite(n)) return;
      this._value = Math.max(this.minValue, Math.min(this.maxValue, n));
      var hook = native('__megi_audio_set_param');
      if (hook) hook(this._slot, this._value);
    },
    enumerable: true,
    configurable: true,
  });
  AudioParam.prototype.setValueAtTime = function (v, t) {
    this.value = v;
    this.automation.push({ type: 'set', value: this._value, time: Number(t) || 0 });
    return this;
  };
  AudioParam.prototype.linearRampToValueAtTime = function (v, t) {
    this.automation.push({ type: 'linear', value: Number(v) || 0, time: Number(t) || 0 });
    this._value = Number(v) || 0;
    return this;
  };
  AudioParam.prototype.setTargetAtTime = function (v, t, c) {
    this.automation.push({ type: 'target', value: Number(v) || 0, time: Number(t) || 0, constant: Number(c) || 0 });
    return this;
  };
  AudioParam.prototype.cancelScheduledValues = function () { this.automation = []; return this; };

  // ---- AudioNode ----------------------------------------------------------
  function AudioNode(context, numberOfInputs, numberOfOutputs) {
    this.context = context;
    this.numberOfInputs = numberOfInputs;
    this.numberOfOutputs = numberOfOutputs;
    this.channelCount = 2;
    this.channelCountMode = 'max';
    this.channelInterpretation = 'speakers';
    this._inputs = [];
    this._outputs = [];
  }
  AudioNode.prototype.connect = function (destination) {
    if (!destination || typeof destination._connectInput !== 'function') {
      throw new TypeError('AudioNode.connect: invalid destination');
    }
    destination._connectInput(this);
    if (this._outputs.indexOf(destination) < 0) this._outputs.push(destination);
    return destination;
  };
  AudioNode.prototype.disconnect = function (destination) {
    if (destination) {
      this._outputs = this._outputs.filter(function (n) { return n !== destination; });
      if (typeof destination._disconnectInput === 'function') destination._disconnectInput(this);
    } else {
      this._outputs = [];
      this._inputs = [];
    }
  };
  AudioNode.prototype._connectInput = function (node) {
    if (this._inputs.indexOf(node) < 0) this._inputs.push(node);
  };
  AudioNode.prototype._disconnectInput = function (node) {
    this._inputs = this._inputs.filter(function (n) { return n !== node; });
  };

  // ---- AudioBuffer --------------------------------------------------------
  function AudioBuffer(numberOfChannels, length, sampleRate) {
    this.numberOfChannels = numberOfChannels;
    this.length = length;
    this.sampleRate = sampleRate;
    this.duration = length / sampleRate;
    this._channels = [];
    for (var i = 0; i < numberOfChannels; i++) this._channels.push(new Float32Array(length));
  }
  AudioBuffer.prototype.getChannelData = function (channel) {
    if (channel < 0 || channel >= this._channels.length) {
      throw new Error('IndexSizeError: channel out of range');
    }
    return this._channels[channel];
  };
  AudioBuffer.prototype.copyFromChannel = function (destination, channel, startInChannel) {
    var src = this.getChannelData(channel);
    var off = Math.max(0, startInChannel | 0);
    for (var i = 0; i < destination.length && off + i < src.length; i++) destination[i] = src[off + i];
  };
  AudioBuffer.prototype.copyToChannel = function (source, channel, startInChannel) {
    var dst = this.getChannelData(channel);
    var off = Math.max(0, startInChannel | 0);
    for (var i = 0; i < source.length && off + i < dst.length; i++) dst[off + i] = source[i];
  };

  function makeAudioBuffer(channels, length, sampleRate) {
    var hook = native('__megi_audio_alloc_buffer');
    var buffer = new AudioBuffer(channels, length, sampleRate);
    // JS channels remain authoritative so scripts observe real, mutable sample data;
    // the native id only keys analyser/session bookkeeping.
    if (hook) buffer.__megi_node = hook(channels, length, sampleRate);
    return buffer;
  }

  // ---- Concrete nodes -----------------------------------------------------
  function AudioDestinationNode(context) { AudioNode.call(this, context, 1, 0); }
  AudioDestinationNode.prototype = Object.create(AudioNode.prototype);
  AudioDestinationNode.prototype.constructor = AudioDestinationNode;
  Object.defineProperty(AudioDestinationNode.prototype, 'maxChannelCount', {
    get: function () { return 2; }, configurable: true,
  });

  function GainNode(context) {
    AudioNode.call(this, context, 1, 1);
    this.gain = new AudioParam(1, -Infinity, Infinity, native('__megi_audio_param_gain'));
  }
  GainNode.prototype = Object.create(AudioNode.prototype);
  GainNode.prototype.constructor = GainNode;

  function AnalyserNode(context) {
    AudioNode.call(this, context, 1, 1);
    this._fftSize = 2048;
    this._smoothingTimeConstant = 0.8;
    this._minDecibels = -100;
    this._maxDecibels = -30;
    this._spectrum = new Float32Array(this._fftSize / 2);
  }
  AnalyserNode.prototype = Object.create(AudioNode.prototype);
  AnalyserNode.prototype.constructor = AnalyserNode;
  Object.defineProperty(AnalyserNode.prototype, 'fftSize', {
    get: function () { return this._fftSize; },
    set: function (v) {
      var n = Number(v) | 0;
      if (n < 32 || n > 32768 || (n & (n - 1)) !== 0) {
        throw new Error('IndexSizeError: fftSize must be a power of two in [32, 32768]');
      }
      this._fftSize = n;
      this._spectrum = new Float32Array(n / 2);
    },
    enumerable: true, configurable: true,
  });
  Object.defineProperty(AnalyserNode.prototype, 'frequencyBinCount', {
    get: function () { return this._fftSize / 2; }, configurable: true,
  });
  ['smoothingTimeConstant', 'minDecibels', 'maxDecibels'].forEach(function (prop) {
    Object.defineProperty(AnalyserNode.prototype, prop, {
      get: function () { return this['_' + prop]; },
      set: function (v) { this['_' + prop] = Number(v); },
      enumerable: true, configurable: true,
    });
  });
  function fillSpectrum(node, array, byteMode) {
    var hook = native('__megi_audio_analyser_data');
    var bins = node.frequencyBinCount;
    if (hook && hook(node, array, byteMode)) return;
    // Deterministic floor (-Infinity dB for float, 0 for byte) matching Web Audio's
    // "no signal" behaviour. When an input node produced samples the native hook fills it.
    for (var i = 0; i < Math.min(array.length, bins); i++) array[i] = byteMode ? 0 : -Infinity;
  }
  AnalyserNode.prototype.getFloatFrequencyData = function (array) { fillSpectrum(this, array, false); };
  AnalyserNode.prototype.getByteFrequencyData = function (array) { fillSpectrum(this, array, true); };
  AnalyserNode.prototype.getFloatTimeDomainData = function (array) {
    for (var i = 0; i < array.length; i++) array[i] = 0;
  };
  AnalyserNode.prototype.getByteTimeDomainData = function (array) {
    for (var i = 0; i < array.length; i++) array[i] = 128;
  };

  function AudioBufferSourceNode(context) {
    AudioNode.call(this, context, 0, 1);
    this.buffer = null;
    this.loop = false;
    this.playbackRate = new AudioParam(1, -Infinity, Infinity, null);
    this.detune = new AudioParam(0, -1200, 1200, null);
    this._started = false;
    this._stopped = false;
  }
  AudioBufferSourceNode.prototype = Object.create(AudioNode.prototype);
  AudioBufferSourceNode.prototype.constructor = AudioBufferSourceNode;
  AudioBufferSourceNode.prototype.start = function (when, offset) {
    if (this._started) throw new Error('InvalidStateError: already started');
    this._started = true;
    var hook = native('__megi_audio_source_start');
    if (hook) hook(this, Number(when) || 0, Number(offset) || 0);
  };
  AudioBufferSourceNode.prototype.stop = function (when) {
    this._stopped = true;
    var hook = native('__megi_audio_source_stop');
    if (hook) hook(this, Number(when) || 0);
  };

  function OscillatorNode(context) {
    AudioNode.call(this, context, 0, 1);
    this.type = 'sine';
    this.frequency = new AudioParam(440, -Infinity, Infinity, null);
    this.detune = new AudioParam(0, -1200, 1200, null);
    this._started = false;
  }
  OscillatorNode.prototype = Object.create(AudioNode.prototype);
  OscillatorNode.prototype.constructor = OscillatorNode;
  OscillatorNode.prototype.start = function (when) {
    if (this._started) throw new Error('InvalidStateError: already started');
    this._started = true;
    var hook = native('__megi_audio_source_start');
    if (hook) hook(this, Number(when) || 0, 0);
  };
  OscillatorNode.prototype.stop = function (when) {
    var hook = native('__megi_audio_source_stop');
    if (hook) hook(this, Number(when) || 0);
  };
  Object.defineProperty(OscillatorNode.prototype, 'onended', {
    get: function () { return this._onended || null; },
    set: function (v) { this._onended = v; }, configurable: true,
  });

  function MediaElementAudioSourceNode(context, element) {
    AudioNode.call(this, context, 0, 1);
    this.mediaElement = element;
  }
  MediaElementAudioSourceNode.prototype = Object.create(AudioNode.prototype);
  MediaElementAudioSourceNode.prototype.constructor = MediaElementAudioSourceNode;

  // ---- BaseAudioContext / AudioContext ------------------------------------
  function BaseAudioContext() {
    throw new TypeError('Illegal constructor');
  }
  BaseAudioContext.prototype = Object.create(EventTarget.prototype || Object.prototype);

  function makeContext(sampleRate) {
    var ctx = Object.create(AudioContext.prototype);
    ctx._listeners = {};
    ctx._sampleRate = sampleRate;
    ctx._state = 'running';
    ctx._destination = new AudioDestinationNode(ctx);
    ctx._listener = {
      positionX: new AudioParam(0, -Infinity, Infinity, null),
      positionY: new AudioParam(0, -Infinity, Infinity, null),
      positionZ: new AudioParam(0, -Infinity, Infinity, null),
      forwardX: new AudioParam(0, -Infinity, Infinity, null),
      forwardY: new AudioParam(0, -Infinity, Infinity, null),
      forwardZ: new AudioParam(-1, -Infinity, Infinity, null),
      upX: new AudioParam(0, -Infinity, Infinity, null),
      upY: new AudioParam(1, -Infinity, Infinity, null),
      upZ: new AudioParam(0, -Infinity, Infinity, null),
      setPosition: function () {}, setOrientation: function () {},
    };
    ctx._nodes = [];
    return ctx;
  }

  function AudioContext(options) {
    var rate = (options && Number(options.sampleRate)) || 48000;
    return makeContext(rate);
  }
  AudioContext.prototype = Object.create(BaseAudioContext.prototype);
  AudioContext.prototype.constructor = AudioContext;
  AudioContext.prototype.createGain = function () {
    var n = new GainNode(this); this._nodes.push(n); return n;
  };
  AudioContext.prototype.createAnalyser = function () {
    var n = new AnalyserNode(this); this._nodes.push(n); return n;
  };
  AudioContext.prototype.createBufferSource = function () {
    var n = new AudioBufferSourceNode(this); this._nodes.push(n); return n;
  };
  AudioContext.prototype.createOscillator = function () {
    var n = new OscillatorNode(this); this._nodes.push(n); return n;
  };
  AudioContext.prototype.createBuffer = function (channels, length, rate) {
    var c = Number(channels) | 0, l = Number(length) | 0, r = Number(rate) | 0;
    if (c < 1 || c > 32 || l < 1 || r < 8000 || r > 384000) {
      throw new Error('NotSupportedError: invalid AudioBuffer configuration');
    }
    return makeAudioBuffer(c, l, r);
  };
  AudioContext.prototype.createMediaElementSource = function (element) {
    if (!element || typeof element !== 'object') throw new TypeError('createMediaElementSource needs an element');
    var n = new MediaElementAudioSourceNode(this, element);
    var hook = native('__megi_audio_bind_element');
    if (hook) hook(n, element);
    this._nodes.push(n);
    return n;
  };
  AudioContext.prototype.createMediaStreamSource = AudioContext.prototype.createMediaElementSource;
  AudioContext.prototype.createBiquadFilter = function () {
    var n = new GainNode(this);
    n.type = 'lowpass';
    n.frequency = new AudioParam(350, 0, Infinity, null);
    n.Q = new AudioParam(1, 0, Infinity, null);
    return n;
  };
  AudioContext.prototype.decodeAudioData = function (data, success, failure) {
    var hook = native('__megi_audio_decode_wav');
    var bytes = null;
    if (data instanceof ArrayBuffer) bytes = new Uint8Array(data);
    else if (data && data.buffer instanceof ArrayBuffer) bytes = new Uint8Array(data.buffer, data.byteOffset || 0, data.byteLength);
    var promise = new Promise(function (resolve, reject) {
      if (!hook || !bytes) {
        reject(Object.assign(new Error('EncodingError: unsupported audio data'), { name: 'EncodingError' }));
        return;
      }
      var result = hook(bytes);
      if (!result || result.error) {
        reject(Object.assign(new Error('EncodingError: cannot decode audio data'), { name: 'EncodingError' }));
        return;
      }
      var buffer = new AudioBuffer(result.channels, result.length, result.sampleRate);
      for (var c = 0; c < result.channels; c++) {
        var dst = buffer.getChannelData(c);
        for (var i = 0; i < dst.length; i++) {
          var idx = i * result.channels + c;
          if (idx < result.samples.length) dst[i] = result.samples[idx];
        }
      }
      resolve(buffer);
    });
    if (typeof success === 'function') promise.then(success, failure);
    return promise;
  };
  AudioContext.prototype.resume = function () { this._state = 'running'; return Promise.resolve(); };
  AudioContext.prototype.suspend = function () { this._state = 'suspended'; return Promise.resolve(); };
  AudioContext.prototype.close = function () { this._state = 'closed'; return Promise.resolve(); };
  Object.defineProperty(AudioContext.prototype, 'destination', {
    get: function () { return this._destination; }, configurable: true,
  });
  Object.defineProperty(AudioContext.prototype, 'listener', {
    get: function () { return this._listener; }, configurable: true,
  });
  Object.defineProperty(AudioContext.prototype, 'sampleRate', {
    get: function () { return this._sampleRate; }, configurable: true,
  });
  Object.defineProperty(AudioContext.prototype, 'state', {
    get: function () { return this._state; }, configurable: true,
  });
  Object.defineProperty(AudioContext.prototype, 'currentTime', {
    get: function () {
      var hook = native('__megi_audio_current_time');
      return hook ? Number(hook()) : 0;
    }, configurable: true,
  });
  Object.defineProperty(AudioContext.prototype, 'baseLatency', {
    get: function () { return 0; }, configurable: true,
  });

  function OfflineAudioContext(channels, length, rate) {
    return makeContext(Number(rate) || 44100);
  }
  OfflineAudioContext.prototype = Object.create(AudioContext.prototype);
  OfflineAudioContext.prototype.constructor = OfflineAudioContext;
  OfflineAudioContext.prototype.startRendering = function () {
    return this.decodeAudioData(new ArrayBuffer(0));
  };

  global.AudioParam = AudioParam;
  global.AudioNode = AudioNode;
  global.AudioBuffer = AudioBuffer;
  global.AudioDestinationNode = AudioDestinationNode;
  global.GainNode = GainNode;
  global.AnalyserNode = AnalyserNode;
  global.AudioBufferSourceNode = AudioBufferSourceNode;
  global.OscillatorNode = OscillatorNode;
  global.MediaElementAudioSourceNode = MediaElementAudioSourceNode;
  global.BaseAudioContext = BaseAudioContext;
  global.AudioContext = AudioContext;
  global.webkitAudioContext = AudioContext;
  global.OfflineAudioContext = OfflineAudioContext;

  // ---- Media Session API ---------------------------------------------------
  // navigator.mediaSession: metadata, playbackState, positionState and action handlers.
  // The native `__megi_media_session_invoke` hook dispatches a registered handler so
  // embedders/tests can drive the player's "play"/"pause"/"seekto" callbacks.
  function MediaMetadata(info) {
    var data = info || {};
    this.title = data.title == null ? '' : String(data.title);
    this.artist = data.artist == null ? '' : String(data.artist);
    this.album = data.album == null ? '' : String(data.album);
    this.artwork = Array.isArray(data.artwork) ? data.artwork.map(function (a) {
      return {
        src: a && a.src ? String(a.src) : '',
        sizes: a && a.sizes ? String(a.sizes) : '',
        type: a && a.type ? String(a.type) : '',
      };
    }) : [];
  }

  var VALID_ACTIONS = [
    'play', 'pause', 'stop', 'previoustrack', 'nexttrack',
    'seekbackward', 'seekforward', 'seekto', 'skipad',
    'togglecamera', 'togglemicrophone', 'hangup',
  ];

  function MediaSession() {
    this.metadata = null;
    this.playbackState = 'none';
    this.positionState = null;
    this._handlers = {};
  }
  MediaSession.prototype.setActionHandler = function (action, handler) {
    if (VALID_ACTIONS.indexOf(action) < 0) {
      return Promise.reject(Object.assign(new Error('NotSupportedError: unknown action'), { name: 'NotSupportedError' }));
    }
    if (handler === null || typeof handler !== 'function') {
      delete this._handlers[action];
      global['__megi_ms_' + action] = null;
    } else {
      this._handlers[action] = handler;
      // Native hook resolves this global by name when the embedder invokes the action.
      global['__megi_ms_' + action] = function (details) { return handler.call(null, details || {}); };
    }
    return Promise.resolve();
  };
  MediaSession.prototype.setPositionState = function (state) {
    var s = state || {};
    var duration = Number(s.duration) || 0;
    var position = Number(s.position) || 0;
    var rate = s.playbackRate == null ? 1 : Number(s.playbackRate);
    if (duration < 0 || position < 0 || position > duration) {
      throw Object.assign(new Error('TypeError: invalid position state'), { name: 'TypeError' });
    }
    this.positionState = { duration: duration, position: position, playbackRate: rate };
  };
  Object.defineProperty(MediaSession.prototype, 'actionHandlers', {
    get: function () { return this._handlers; }, configurable: true,
  });

  global.MediaMetadata = MediaMetadata;
  global.MediaSession = MediaSession;
  if (global.navigator) global.navigator.mediaSession = new MediaSession();
})(globalThis);
