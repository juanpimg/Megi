// atob/btoa for the native realm (WHATWG HTML §8.3 forgiving-base64 decode,
// §8.4 forgiving-base64 encode). Evaluated once when the realm is built.
var __megi_b64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
var btoa = function (input) {
    var text = String(input);
    var output = '';
    for (var i = 0; i < text.length; i += 3) {
        var a = text.charCodeAt(i);
        var b = i + 1 < text.length ? text.charCodeAt(i + 1) : -1;
        var c = i + 2 < text.length ? text.charCodeAt(i + 2) : -1;
        if (a > 255 || b > 255 || c > 255) {
            throw new Error('InvalidCharacterError');
        }
        output += __megi_b64[(a >> 2) & 63];
        output += __megi_b64[((a & 3) << 4) | (b >= 0 ? (b >> 4) : 0)];
        output += b >= 0 ? __megi_b64[((b & 15) << 2) | (c >= 0 ? (c >> 6) : 0)] : '=';
        output += c >= 0 ? __megi_b64[c & 63] : '=';
    }
    return output;
};
var atob = function (input) {
    var source = String(input);
    var text = '';
    for (var index = 0; index < source.length; index++) {
        var character = source.charAt(index);
        if (' \t\n\f\r'.indexOf(character) < 0) {
            text += character;
        }
    }
    if (text.length % 4 === 0) {
        if (text.charAt(text.length - 1) === '=') {
            text = text.substring(0, text.length - 1);
        }
        if (text.charAt(text.length - 1) === '=') {
            text = text.substring(0, text.length - 1);
        }
    }
    if (text.length % 4 === 1 || /[^A-Za-z0-9+/]/.test(text)) {
        throw new Error('InvalidCharacterError');
    }
    var output = '';
    var buffer = 0;
    var bits = 0;
    for (var i = 0; i < text.length; i++) {
        buffer = (buffer << 6) | __megi_b64.indexOf(text[i]);
        bits += 6;
        if (bits >= 8) {
            bits -= 8;
            output += String.fromCharCode((buffer >> bits) & 255);
        }
    }
    return output;
};
