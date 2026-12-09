// Array.prototype helpers for the native realm (ECMA-262 §23.1.3). Installed
// on the prototype object; array objects already resolve through the chain.
Array.prototype.at = function (index) {
    var position = index < 0 ? this.length + index : index;
    return position < 0 || position >= this.length ? undefined : this[position];
};
Array.prototype.lastIndexOf = function (needle, from) {
    var start = from === undefined ? this.length - 1 : from;
    if (start < 0) {
        start += this.length;
    }
    for (var index = Math.min(start, this.length - 1); index >= 0; index--) {
        if (this[index] === needle) {
            return index;
        }
    }
    return -1;
};
Array.prototype.fill = function (value, start, end) {
    var from = start === undefined ? 0 : start < 0 ? this.length + start : start;
    var to = end === undefined ? this.length : end < 0 ? this.length + end : end;
    for (var index = from; index < to && index < this.length; index++) {
        this[index] = value;
    }
    return this;
};
Array.prototype.flat = function (depth) {
    var levels = depth === undefined ? 1 : depth;
    var output = [];
    for (var index = 0; index < this.length; index++) {
        var value = this[index];
        if (levels > 0 && Array.isArray(value)) {
            var inner = value.flat(levels - 1);
            for (var offset = 0; offset < inner.length; offset++) {
                output.push(inner[offset]);
            }
        } else {
            output.push(value);
        }
    }
    return output;
};
Array.prototype.flatMap = function (callback) {
    return this.map(callback).flat();
};
Array.prototype.findLast = function (callback) {
    for (var index = this.length - 1; index >= 0; index--) {
        if (callback(this[index], index, this)) {
            return this[index];
        }
    }
    return undefined;
};
Array.prototype.findLastIndex = function (callback) {
    for (var index = this.length - 1; index >= 0; index--) {
        if (callback(this[index], index, this)) {
            return index;
        }
    }
    return -1;
};
// ECMA-262 §23.1.2.1: array-like and iterable sources.
Array.from = function (source, map) {
    var output = [];
    if (source === undefined || source === null) {
        return output;
    }
    var length = source.length;
    if (length === undefined) {
        return output;
    }
    for (var index = 0; index < length; index++) {
        var value = source[index];
        output.push(map === undefined ? value : map(value, index));
    }
    return output;
};
// ECMA-262 §23.1.2.3: `Array.of` builds an array from its arguments.
Array.of = function () {
    var values = [];
    for (var index = 0; index < arguments.length; index += 1) {
        values.push(arguments[index]);
    }
    return values;
};
// ECMA-262 §23.1.3.22: right-to-left fold.
Array.prototype.reduceRight = function (callback, initial) {
    var result = initial;
    var started = arguments.length > 1;
    for (var index = this.length - 1; index >= 0; index -= 1) {
        if (!started) {
            result = this[index];
            started = true;
        } else {
            result = callback(result, this[index], index, this);
        }
    }
    return result;
};
// ECMA-262 §23.1.3.4: in-place overlap-safe copy.
Array.prototype.copyWithin = function (target, start, end) {
    var length = this.length;
    var to = target < 0 ? Math.max(length + target, 0) : Math.min(target, length);
    var from = start === undefined ? 0 : start < 0 ? Math.max(length + start, 0) : Math.min(start, length);
    var last = end === undefined ? length : end < 0 ? Math.max(length + end, 0) : Math.min(end, length);
    while (from < last && to < length) {
        this[to] = this[from];
        to += 1;
        from += 1;
    }
    return this;
};
