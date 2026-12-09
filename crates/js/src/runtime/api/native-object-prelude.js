// Object statics for the native realm (ECMA-262 §20.1.2).
Object.entries = function (object) {
    var keys = Object.keys(object);
    var entries = [];
    for (var index = 0; index < keys.length; index++) {
        entries.push([keys[index], object[keys[index]]]);
    }
    return entries;
};
Object.values = function (object) {
    var keys = Object.keys(object);
    var values = [];
    for (var index = 0; index < keys.length; index++) {
        values.push(object[keys[index]]);
    }
    return values;
};
Object.fromEntries = function (entries) {
    var object = {};
    for (var index = 0; index < entries.length; index++) {
        object[entries[index][0]] = entries[index][1];
    }
    return object;
};
// ECMA-262 §20.1.2.10: SameValue, so NaN equals NaN and 0 differs from -0.
Object.is = function (a, b) {
    if (a === b) {
        return a !== 0 || 1 / a === 1 / b;
    }
    return a !== a && b !== b;
};
// Math helpers (ECMA-262 §21.3) on top of the native pow/floor/ceil.
Math.abs = function (x) {
    return x < 0 ? -x : x;
};
Math.sqrt = function (x) {
    return Math.pow(x, 0.5);
};
Math.cbrt = function (x) {
    return Math.pow(x, 1 / 3);
};
Math.hypot = function (a, b) {
    return Math.sqrt(a * a + b * b);
};
Math.sign = function (x) {
    return x > 0 ? 1 : x < 0 ? -1 : x;
};
Math.trunc = function (x) {
    return x < 0 ? Math.ceil(x) : Math.floor(x);
};
// ECMA-262 §20.5.3.4: `String(error)` reads `name` and `message`.
Error.prototype.toString = function () {
    var name = this.name === undefined ? 'Error' : String(this.name);
    var message = this.message === undefined ? '' : String(this.message);
    return message ? name + ': ' + message : name;
};
