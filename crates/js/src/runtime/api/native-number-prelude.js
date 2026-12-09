// Number statics for the native realm (ECMA-262 §21.1.2).
Number.isNaN = function (x) {
    return x !== x;
};
Number.isFinite = function (x) {
    return typeof x === 'number' && x === x && x !== Infinity && x !== -Infinity;
};
Number.isInteger = function (x) {
    return Number.isFinite(x) && Math.floor(x) === x;
};
// ECMA-262 §21.1.2.12/§21.1.2.13: parseInt/parseFloat over the native text.
Number.parseInt = function (value, radix) {
    var digits = '0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ';
    var text = String(value).trimStart();
    var sign = 1;
    if (text[0] === '-') {
        sign = -1;
        text = text.substr(1);
    } else if (text[0] === '+') {
        text = text.substr(1);
    }
    var base = radix || 10;
    if ((base === 16 || !radix) && (text[0] === '0') && (text[1] === 'x' || text[1] === 'X')) {
        text = text.substr(2);
        base = 16;
    }
    var result = 0;
    var any = false;
    for (var index = 0; index < text.length; index += 1) {
        var digit = digits.indexOf(text[index].toUpperCase());
        if (digit < 0 || digit >= base) {
            break;
        }
        result = result * base + digit;
        any = true;
    }
    return any ? sign * result : NaN;
};
Number.parseFloat = function (value) {
    var text = String(value).trimStart();
    var index = 0;
    if (text[index] === '+' || text[index] === '-') {
        index += 1;
    }
    var digits = 0;
    while (index < text.length && text[index] >= '0' && text[index] <= '9') {
        index += 1;
        digits += 1;
    }
    if (text[index] === '.') {
        index += 1;
        while (index < text.length && text[index] >= '0' && text[index] <= '9') {
            index += 1;
            digits += 1;
        }
    }
    if (digits === 0) {
        return NaN;
    }
    var end = index;
    if (text[index] === 'e' || text[index] === 'E') {
        var probe = index + 1;
        if (text[probe] === '+' || text[probe] === '-') {
            probe += 1;
        }
        var exponentDigits = 0;
        while (probe < text.length && text[probe] >= '0' && text[probe] <= '9') {
            probe += 1;
            exponentDigits += 1;
        }
        if (exponentDigits > 0) {
            end = probe;
        }
    }
    return Number(text.substr(0, end));
};
