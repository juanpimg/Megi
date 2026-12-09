// String.prototype helpers for the native realm (ECMA-262 §22.1.3). Installed
// on the prototype object so `'text'.padStart(...)` resolves through the chain.
var __megi_whitespace = ' \t\n\r\f\v\u00a0';
String.prototype.trimStart = function () {
    var text = String(this);
    var start = 0;
    while (start < text.length && __megi_whitespace.indexOf(text.charAt(start)) >= 0) {
        start++;
    }
    return text.substring(start);
};
String.prototype.trimEnd = function () {
    var text = String(this);
    var end = text.length;
    while (end > 0 && __megi_whitespace.indexOf(text.charAt(end - 1)) >= 0) {
        end--;
    }
    return text.substring(0, end);
};
String.prototype.padStart = function (length, fill) {
    var text = String(this);
    var filler = fill === undefined ? ' ' : String(fill);
    if (text.length >= length || filler.length === 0) {
        return text;
    }
    var padding = '';
    while (padding.length < length - text.length) {
        padding += filler;
    }
    return padding.substring(0, length - text.length) + text;
};
String.prototype.padEnd = function (length, fill) {
    var text = String(this);
    var filler = fill === undefined ? ' ' : String(fill);
    if (text.length >= length || filler.length === 0) {
        return text;
    }
    var padding = '';
    while (padding.length < length - text.length) {
        padding += filler;
    }
    return text + padding.substring(0, length - text.length);
};
String.prototype.at = function (index) {
    var text = String(this);
    var position = index < 0 ? text.length + index : index;
    if (position < 0 || position >= text.length) {
        return undefined;
    }
    return text.charAt(position);
};
String.prototype.lastIndexOf = function (needle, from) {
    var text = String(this);
    var search = String(needle);
    var end = from === undefined ? text.length : from;
    for (var start = end - search.length; start >= 0; start--) {
        if (text.substring(start, start + search.length) === search) {
            return start;
        }
    }
    return -1;
};
String.prototype.concat = function (a, b, c) {
    var text = String(this);
    if (a !== undefined) {
        text += String(a);
    }
    if (b !== undefined) {
        text += String(b);
    }
    if (c !== undefined) {
        text += String(c);
    }
    return text;
};
String.prototype.replaceAll = function (search, replacement) {
    return String(this).split(String(search)).join(String(replacement));
};
// ECMA-262 §22.1.3: common String methods built from the native primitives.
String.prototype.includes = function (search, position) {
    return String(this).indexOf(String(search), position || 0) !== -1;
};
String.prototype.startsWith = function (search, position) {
    var start = position || 0;
    return String(this).substr(start, String(search).length) === String(search);
};
String.prototype.endsWith = function (search, length) {
    var text = String(this);
    var end = length === undefined ? text.length : length;
    return text.substr(end - String(search).length, String(search).length) === String(search);
};
String.prototype.repeat = function (count) {
    var text = '';
    for (var index = 0; index < count; index += 1) {
        text += String(this);
    }
    return text;
};
// ECMA-262 §22.1.3.13: code-unit comparison (no locale collation yet).
String.prototype.localeCompare = function (other) {
    var left = String(this);
    var right = String(other);
    return left < right ? -1 : left > right ? 1 : 0;
};
// Annex B.2.2.14/B.2.2.13: legacy aliases for trimStart/trimEnd.
String.prototype.trimLeft = String.prototype.trimStart;
String.prototype.trimRight = String.prototype.trimEnd;
