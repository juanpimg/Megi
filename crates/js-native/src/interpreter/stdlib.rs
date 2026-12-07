//! JS-level standard library installed once per interpreter.
//!
//! The Rust core owns the hot primitives; this bootstrap adds the collection
//! and date objects a prelude expects (`Map`, `Set`, `Date`) plus a few Array
//! methods, all written in the interpreter's own subset so they exercise the
//! same object model the embedder sees. Specs: ECMA-262 §21.4 (Date), §23.1.3
//! (Array.prototype), §24.1 (Map), §24.2 (Set), §27.2 (Promise).

use super::*;

/// Subset notes: `Map.size`/`Set.size` are updated data properties (the subset
/// has no accessor descriptors), `keys()`/`values()`/`entries()` return arrays
/// instead of iterators, and `Date` uses UTC for the local-time getters (no
/// timezone database) and only accepts numeric or missing timestamps.
const SOURCE: &str = r#"
function Map(iterable) {
  this.__entries = [];
  this.size = 0;
  if (iterable !== undefined && iterable !== null) {
    for (var i = 0; i < iterable.length; i++) {
      var entry = iterable[i];
      this.set(entry[0], entry[1]);
    }
  }
}
Map.prototype.set = function (key, value) {
  for (var i = 0; i < this.__entries.length; i++) {
    if (this.__entries[i][0] === key) { this.__entries[i][1] = value; return this; }
  }
  this.__entries.push([key, value]);
  this.size = this.__entries.length;
  return this;
};
Map.prototype.get = function (key) {
  for (var i = 0; i < this.__entries.length; i++) {
    if (this.__entries[i][0] === key) { return this.__entries[i][1]; }
  }
  return undefined;
};
Map.prototype.has = function (key) {
  for (var i = 0; i < this.__entries.length; i++) {
    if (this.__entries[i][0] === key) { return true; }
  }
  return false;
};
Map.prototype.delete = function (key) {
  for (var i = 0; i < this.__entries.length; i++) {
    if (this.__entries[i][0] === key) {
      this.__entries.splice(i, 1);
      this.size = this.__entries.length;
      return true;
    }
  }
  return false;
};
Map.prototype.clear = function () {
  this.__entries = [];
  this.size = 0;
};
Map.prototype.forEach = function (callback, thisArg) {
  for (var i = 0; i < this.__entries.length; i++) {
    callback.call(thisArg, this.__entries[i][1], this.__entries[i][0], this);
  }
};
Map.prototype.keys = function () {
  var out = [];
  for (var i = 0; i < this.__entries.length; i++) { out.push(this.__entries[i][0]); }
  return out;
};
Map.prototype.values = function () {
  var out = [];
  for (var i = 0; i < this.__entries.length; i++) { out.push(this.__entries[i][1]); }
  return out;
};
Map.prototype.entries = function () {
  var out = [];
  for (var i = 0; i < this.__entries.length; i++) { out.push([this.__entries[i][0], this.__entries[i][1]]); }
  return out;
};

function Set(iterable) {
  this.__values = [];
  this.size = 0;
  if (iterable !== undefined && iterable !== null) {
    for (var i = 0; i < iterable.length; i++) { this.add(iterable[i]); }
  }
}
Set.prototype.add = function (value) {
  for (var i = 0; i < this.__values.length; i++) {
    if (this.__values[i] === value) { return this; }
  }
  this.__values.push(value);
  this.size = this.__values.length;
  return this;
};
Set.prototype.has = function (value) {
  for (var i = 0; i < this.__values.length; i++) {
    if (this.__values[i] === value) { return true; }
  }
  return false;
};
Set.prototype.delete = function (value) {
  for (var i = 0; i < this.__values.length; i++) {
    if (this.__values[i] === value) {
      this.__values.splice(i, 1);
      this.size = this.__values.length;
      return true;
    }
  }
  return false;
};
Set.prototype.clear = function () {
  this.__values = [];
  this.size = 0;
};
Set.prototype.forEach = function (callback, thisArg) {
  for (var i = 0; i < this.__values.length; i++) {
    callback.call(thisArg, this.__values[i], this.__values[i], this);
  }
};
Set.prototype.values = function () { return this.__values.slice(0); };
Set.prototype.keys = Set.prototype.values;
Set.prototype.entries = function () {
  var out = [];
  for (var i = 0; i < this.__values.length; i++) { out.push([this.__values[i], this.__values[i]]); }
  return out;
};

function __daysFromCivil(year, month, day) {
  var y = month <= 2 ? year - 1 : year;
  var era = y >= 0 ? Math.floor(y / 400) : Math.ceil((y - 399) / 400);
  var yoe = y - era * 400;
  var doy = Math.floor((153 * (month + (month > 2 ? -3 : 9)) + 2) / 5) + day - 1;
  var doe = yoe * 365 + Math.floor(yoe / 4) - Math.floor(yoe / 100) + doy;
  return era * 146097 + doe - 719468;
}
function __civilFromDays(days) {
  var z = days + 719468;
  var era = z >= 0 ? Math.floor(z / 146097) : Math.ceil((z - 146096) / 146097);
  var doe = z - era * 146097;
  var yoe = Math.floor((doe - Math.floor(doe / 1460) + Math.floor(doe / 36524) - Math.floor(doe / 146096)) / 365);
  var y = yoe + era * 400;
  var doy = doe - (365 * yoe + Math.floor(yoe / 4) - Math.floor(yoe / 100));
  var mp = Math.floor((5 * doy + 2) / 153);
  var d = doy - Math.floor((153 * mp + 2) / 5) + 1;
  var m = mp + (mp < 10 ? 3 : -9);
  return [m <= 2 ? y + 1 : y, m, d];
}
function __civil(time) {
  var days = Math.floor(time / 86400000);
  var date = __civilFromDays(days);
  var rest = time - days * 86400000;
  var hours = Math.floor(rest / 3600000);
  rest = rest - hours * 3600000;
  var minutes = Math.floor(rest / 60000);
  rest = rest - minutes * 60000;
  var seconds = Math.floor(rest / 1000);
  return [date[0], date[1] - 1, date[2], hours, minutes, seconds, rest - seconds * 1000];
}

function Date(value) {
  if (value === undefined) { this.__time = __megi_now(); }
  else if (typeof value === 'number') { this.__time = value; }
  else { this.__time = Date.parse(value); }
}
Date.now = function () { return __megi_now(); };
Date.parse = function (text) {
  var source = String(text);
  if (source.length !== 20 || source.charAt(4) !== '-' || source.charAt(7) !== '-' ||
      source.charAt(10) !== 'T' || source.charAt(13) !== ':' || source.charAt(16) !== ':' ||
      source.charAt(19) !== 'Z') {
    return NaN;
  }
  var year = Number(source.substring(0, 4));
  var month = Number(source.substring(5, 7));
  var day = Number(source.substring(8, 10));
  var hours = Number(source.substring(11, 13));
  var minutes = Number(source.substring(14, 16));
  var seconds = Number(source.substring(17, 19));
  if (isNaN(year + month + day + hours + minutes + seconds)) { return NaN; }
  return __daysFromCivil(year, month, day) * 86400000 +
    hours * 3600000 + minutes * 60000 + seconds * 1000;
};
Date.prototype.getTime = function () { return this.__time; };
Date.prototype.valueOf = function () { return this.__time; };
Date.prototype.getUTCFullYear = function () { return __civil(this.__time)[0]; };
Date.prototype.getUTCMonth = function () { return __civil(this.__time)[1]; };
Date.prototype.getUTCDate = function () { return __civil(this.__time)[2]; };
Date.prototype.getUTCHours = function () { return __civil(this.__time)[3]; };
Date.prototype.getUTCMinutes = function () { return __civil(this.__time)[4]; };
Date.prototype.getUTCSeconds = function () { return __civil(this.__time)[5]; };
Date.prototype.getUTCMilliseconds = function () { return __civil(this.__time)[6]; };
// No timezone database in the subset: local time is UTC.
Date.prototype.getFullYear = Date.prototype.getUTCFullYear;
Date.prototype.getMonth = Date.prototype.getUTCMonth;
Date.prototype.getDate = Date.prototype.getUTCDate;
Date.prototype.getHours = Date.prototype.getUTCHours;
Date.prototype.getMinutes = Date.prototype.getUTCMinutes;
Date.prototype.getSeconds = Date.prototype.getUTCSeconds;
Date.prototype.getMilliseconds = Date.prototype.getUTCMilliseconds;

Array.prototype.sort = function (compare) {
  var comparator = compare;
  if (!comparator) {
    comparator = function (a, b) {
      var x = String(a);
      var y = String(b);
      return x < y ? -1 : (x > y ? 1 : 0);
    };
  }
  var length = this.length;
  for (var i = 1; i < length; i++) {
    var item = this[i];
    var j = i - 1;
    while (j >= 0 && comparator(this[j], item) > 0) {
      this[j + 1] = this[j];
      j--;
    }
    this[j + 1] = item;
  }
  return this;
};
Array.prototype.reverse = function () {
  var j = this.length - 1;
  for (var i = 0; i < j; i++) {
    var item = this[i];
    this[i] = this[j];
    this[j] = item;
    j--;
  }
  return this;
};
Array.prototype.find = function (callback, thisArg) {
  for (var i = 0; i < this.length; i++) {
    if (callback.call(thisArg, this[i], i, this)) { return this[i]; }
  }
  return undefined;
};
Array.prototype.includes = function (value) {
  for (var i = 0; i < this.length; i++) {
    if (this[i] === value) { return true; }
  }
  return false;
};
"#;

impl Interpreter {
    /// Parses and runs [`SOURCE`] in the global environment.
    ///
    /// A failure is a bug in the bootstrap, never in user input: it is recorded
    /// in the console instead of panicking so the embedder still gets a realm.
    pub(super) fn install_stdlib(&mut self) {
        let program = match parse_program(SOURCE) {
            Ok(program) => program,
            Err(error) => {
                self.console.push((
                    "error".into(),
                    format!("stdlib bootstrap: {} @{}", error.message, error.offset),
                ));
                return;
            }
        };
        if let Err(error) = self.execute_program(&program) {
            self.console
                .push(("error".into(), format!("stdlib bootstrap: {error:?}")));
        }
    }
}
