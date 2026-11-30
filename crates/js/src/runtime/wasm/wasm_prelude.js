(function () {
  function CompileError(msg) {
    var e = new Error(msg);
    e.name = "CompileError";
    Object.setPrototypeOf(e, CompileError.prototype);
    return e;
  }
  CompileError.prototype = Object.create(Error.prototype);
  CompileError.prototype.constructor = CompileError;
  CompileError.prototype.name = "CompileError";

  function LinkError(msg) {
    var e = new Error(msg);
    e.name = "LinkError";
    Object.setPrototypeOf(e, LinkError.prototype);
    return e;
  }
  LinkError.prototype = Object.create(Error.prototype);
  LinkError.prototype.constructor = LinkError;
  LinkError.prototype.name = "LinkError";

  function RuntimeError(msg) {
    var e = new Error(msg);
    e.name = "RuntimeError";
    Object.setPrototypeOf(e, RuntimeError.prototype);
    return e;
  }
  RuntimeError.prototype = Object.create(Error.prototype);
  RuntimeError.prototype.constructor = RuntimeError;
  RuntimeError.prototype.name = "RuntimeError";

  function rethrowWasmError(err) {
    var msg = err && err.message ? String(err.message) : String(err);
    if (msg.indexOf("CompileError:") === 0) {
      throw new CompileError(msg.slice(13).trim());
    }
    if (msg.indexOf("LinkError:") === 0) {
      throw new LinkError(msg.slice(10).trim());
    }
    if (msg.indexOf("RuntimeError:") === 0) {
      throw new RuntimeError(msg.slice(13).trim());
    }
    throw err;
  }

  function callNative(fn, args) {
    try {
      return fn.apply(undefined, args);
    } catch (e) {
      rethrowWasmError(e);
    }
  }

  function Module(bytes) {
    if (!(this instanceof Module)) {
      throw new TypeError("WebAssembly.Module must be called with new");
    }
    this._id = callNative(__megi_wasm_compile, [bytes]);
  }
  Module.exports = function (mod) {
    if (!(mod instanceof Module)) {
      throw new TypeError("WebAssembly.Module.exports requires a WebAssembly.Module");
    }
    return callNative(__megi_wasm_module_exports, [mod._id]);
  };
  Module.imports = function (mod) {
    if (!(mod instanceof Module)) {
      throw new TypeError("WebAssembly.Module.imports requires a WebAssembly.Module");
    }
    return callNative(__megi_wasm_module_imports, [mod._id]);
  };

  function Memory(desc) {
    if (!(this instanceof Memory)) {
      throw new TypeError("WebAssembly.Memory must be called with new");
    }
    desc = desc || {};
    var initial = desc.initial === undefined ? 0 : (desc.initial | 0);
    var maximum = desc.maximum === undefined || desc.maximum === null ? null : (desc.maximum | 0);
    this._id = callNative(__megi_wasm_memory_new, [initial, maximum]);
    this._buf = null;
    this._syncPull();
  }
  Memory.prototype._syncPush = function () {
    if (this._buf) {
      callNative(__megi_wasm_memory_write, [this._id, this._buf]);
    }
  };
  Memory.prototype._syncPull = function () {
    var next = __megi_wasm_memory_read(this._id, this._buf || null);
    if (next) {
      this._buf = next;
    }
  };
  Object.defineProperty(Memory.prototype, "buffer", {
    enumerable: true,
    configurable: true,
    get: function () {
      if (!this._buf) {
        this._syncPull();
      }
      return this._buf;
    }
  });
  Memory.prototype.grow = function (delta) {
    this._syncPush();
    var prev = callNative(__megi_wasm_memory_grow, [this._id, delta | 0]);
    if (prev >= 0) {
      this._syncPull();
    }
    return prev;
  };

  function wrapMemoryId(id, importedMemories) {
    for (var i = 0; i < importedMemories.length; i++) {
      if (importedMemories[i]._id === id) {
        importedMemories[i]._syncPull();
        return importedMemories[i];
      }
    }
    var mem = Object.create(Memory.prototype);
    mem._id = id;
    mem._buf = null;
    mem._syncPull();
    return mem;
  }

  function Instance(mod, importObject) {
    if (!(this instanceof Instance)) {
      throw new TypeError("WebAssembly.Instance must be called with new");
    }
    if (!(mod instanceof Module)) {
      throw new TypeError("WebAssembly.Instance requires a WebAssembly.Module");
    }
    var importedMemories = [];
    if (importObject && typeof importObject === "object") {
      var modKeys = Object.keys(importObject);
      for (var mi = 0; mi < modKeys.length; mi++) {
        var ns = importObject[modKeys[mi]];
        if (ns && typeof ns === "object") {
          var fieldKeys = Object.keys(ns);
          for (var fi = 0; fi < fieldKeys.length; fi++) {
            var item = ns[fieldKeys[fi]];
            if (item instanceof Memory) {
              item._syncPush();
              importedMemories.push(item);
            }
          }
        }
      }
    }
    var info = callNative(__megi_wasm_instantiate, [mod._id, importObject || {}]);
    this._id = info.id;
    var trackedMemories = importedMemories.slice();
    var exportsObj = {};
    var instId = this._id;
    for (var i = 0; i < info.exports.length; i++) {
      (function (entry) {
        if (entry.kind === "function") {
          exportsObj[entry.name] = function () {
            for (var j = 0; j < trackedMemories.length; j++) {
              trackedMemories[j]._syncPush();
            }
            var args = Array.prototype.slice.call(arguments);
            try {
              return callNative(__megi_wasm_call, [instId, entry.name, args, importObject || {}]);
            } finally {
              for (var k = 0; k < trackedMemories.length; k++) {
                trackedMemories[k]._syncPull();
              }
            }
          };
        } else if (entry.kind === "memory") {
          var mem = wrapMemoryId(entry.memoryId, importedMemories);
          if (trackedMemories.indexOf(mem) < 0) {
            trackedMemories.push(mem);
          }
          exportsObj[entry.name] = mem;
        } else if (entry.kind === "global") {
          exportsObj[entry.name] = entry.globalValue;
        }
      })(info.exports[i]);
    }
    Object.freeze(exportsObj);
    this.exports = exportsObj;
  }

  globalThis.WebAssembly = {
    CompileError: CompileError,
    LinkError: LinkError,
    RuntimeError: RuntimeError,
    Module: Module,
    Instance: Instance,
    Memory: Memory,
    validate: function (bytes) {
      return Boolean(__megi_wasm_validate(bytes));
    },
    compile: function (bytes) {
      return new Promise(function (resolve, reject) {
        try {
          resolve(new Module(bytes));
        } catch (e) {
          reject(e);
        }
      });
    },
    instantiate: function (source, importObject) {
      return new Promise(function (resolve, reject) {
        try {
          if (source instanceof Module) {
            resolve(new Instance(source, importObject));
          } else {
            var mod = new Module(source);
            var instance = new Instance(mod, importObject);
            resolve({ module: mod, instance: instance });
          }
        } catch (e) {
          reject(e);
        }
      });
    }
  };
})();
