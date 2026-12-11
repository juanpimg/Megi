//! Global URI codec functions (ECMA-262 \u00a719.2.5) for the native VM:
//! encodeURI/encodeURIComponent/decodeURI/decodeURIComponent
//! (split from `exec_string` for the per-file size cap).

use super::Vm;
use super::exec_string::arg_units;
use super::value::Value;

/// Global URI codec functions (ECMA-262 §19.2.5, ids 1084..1087):
/// percent-encoding/decoding over UTF-8 bytes; malformed escapes or
/// invalid UTF-8 and lone surrogates (when encoding) throw URIError.
pub(super) fn uri_builtin(id: u16, args: &[Value], vm: &mut Vm) -> Value {
    let throw_uri = |vm: &mut Vm| -> Value {
        super::dom_interfaces::throw_named(vm, "URIError", "URI malformed")
    };
    match id {
        1084 | 1085 => {
            let units = args
                .first()
                .map_or_else(Vec::new, |v| arg_units(&vm.heap, v));
            match uri_encode_units(&units, id == 1085) {
                Ok(text) => Value::Str(vm.heap.intern(&text)),
                Err(()) => throw_uri(vm),
            }
        }
        1086 | 1087 => {
            let text = args
                .first()
                .map_or_else(String::new, |v| v.format(&vm.heap));
            match uri_decode(&text, id == 1087) {
                Ok(decoded) => Value::Str(vm.heap.intern(&decoded)),
                Err(()) => throw_uri(vm),
            }
        }
        _ => Value::Undefined,
    }
}

fn uri_encode_units(units: &[u16], component: bool) -> Result<String, ()> {
    let mut out = String::with_capacity(units.len());
    let mut i = 0;
    while i < units.len() {
        let unit = units[i];
        let (scalar, advance) = if (0xD800..0xDC00).contains(&unit)
            && matches!(units.get(i + 1), Some(&low) if (0xDC00..0xE000).contains(&low))
        {
            (
                0x10000 + ((u32::from(unit) - 0xD800) << 10) + (u32::from(units[i + 1]) - 0xDC00),
                2,
            )
        } else if (0xD800..0xE000).contains(&unit) {
            return Err(());
        } else {
            (u32::from(unit), 1)
        };
        let ch = char::from_u32(scalar).ok_or(())?;
        let allowed = ch.is_ascii_alphanumeric()
            || matches!(ch, '-' | '_' | '.' | '!' | '~' | '*' | '\'' | '(' | ')')
            || (!component
                && matches!(
                    ch,
                    ';' | '/' | '?' | ':' | '@' | '&' | '=' | '+' | '$' | ',' | '#'
                ));
        if allowed {
            out.push(ch);
        } else {
            let mut buf = [0_u8; 4];
            for byte in ch.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{byte:02X}"));
            }
        }
        i += advance;
    }
    Ok(out)
}

fn uri_decode(text: &str, component: bool) -> Result<String, ()> {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = |b: u8| -> Result<u8, ()> {
                match b {
                    b'0'..=b'9' => Ok(b - b'0'),
                    b'A'..=b'F' => Ok(b - b'A' + 10),
                    b'a'..=b'f' => Ok(b - b'a' + 10),
                    _ => Err(()),
                }
            };
            let hi = *bytes.get(i + 1).ok_or(())?;
            let lo = *bytes.get(i + 2).ok_or(())?;
            let byte = (hex(hi)? << 4) | hex(lo)?;
            let reserved = matches!(
                byte,
                b';' | b'/' | b'?' | b':' | b'@' | b'&' | b'=' | b'+' | b'$' | b'#'
            );
            if !component && reserved {
                out.extend_from_slice(&bytes[i..i + 3]);
            } else {
                out.push(byte);
            }
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| ())
}
