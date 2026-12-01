//! Iteration methods for the engine's array-like platform objects.
//!
//! WebIDL §3.7.9 «Iterable declarations», *define the iteration methods*:
//!
//! 1. "If *definition* has an indexed property getter, then: Perform
//!    DefineMethodProperty(*target*, %Symbol.iterator%, %Array.prototype.values%, false)."
//! 2. "If *definition* has a value iterator, then: CreateDataPropertyOrThrow(*target*,
//!    «entries», %Array.prototype.entries%)" and the same for `keys`, `values`
//!    (`%Array.prototype.values%`) and `forEach` (`%Array.prototype.forEach%`).
//!
//! The members are installed **by reference** to the `%Array.prototype%` intrinsics and
//! never wrapped: all four are generic over array-likes (they read `this.length` and the
//! numeric properties through `Get`), so one shared implementation walks whatever indexed
//! snapshot the object exposes — including a `Proxy` whose `get` trap resolves indices
//! lazily. The object stays a platform object: `Array.isArray` keeps returning `false`.
//!
//! Callers install the indexed properties themselves (they own the snapshot); this module
//! only owns the WebIDL shape of the iteration protocol, which is why every interface goes
//! through it instead of open-coding `%Symbol.iterator%` again.

use boa_engine::property::PropertyKey;
use boa_engine::{JsString, JsSymbol};

use super::*;

/// Which iteration flavour WebIDL §3.7.9 prescribes for one interface.
///
/// The distinction is not cosmetic and it is observable: only an explicit `iterable<T>`
/// in the IDL creates `entries`/`keys`/`values`/`forEach` (step 2). An interface that
/// merely declares `getter T item(unsigned long index)` must stay without them, or feature
/// detection that probes those members reports capabilities the interface does not have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IterationKind {
    /// Idl: indexed property getter only (e.g. `CSSStyleDeclaration`, `DOMRectList`).
    Indexed,
    /// Idl: `iterable<T>`, which subsumes the indexed getter (e.g. `DOMTokenList`).
    Valued,
}

/// Installs the iteration methods of `kind` on `object` (WebIDL §3.7.9).
///
/// # Errors
///
/// Propagates a `TypeError` when a member cannot be defined, or when the
/// `%Array.prototype%` intrinsics cannot be read.
pub(crate) fn define_iteration_methods(
    object: &JsObject,
    kind: IterationKind,
    context: &mut Context,
) -> JsResult<()> {
    let array_prototype = context
        .intrinsics()
        .constructors()
        .array()
        .prototype()
        .clone();
    define_member(
        object,
        PropertyKey::from(JsSymbol::iterator()),
        "values",
        &array_prototype,
        context,
    )?;
    if kind == IterationKind::Valued {
        for member in ["entries", "keys", "values", "forEach"] {
            define_member(
                object,
                PropertyKey::from(JsString::from(member)),
                member,
                &array_prototype,
                context,
            )?;
        }
    }
    Ok(())
}

/// `DefineMethodProperty(object, key, %Array.prototype%[member], false)`:
/// writable, non-enumerable, configurable, and the very same intrinsic function object.
fn define_member(
    object: &JsObject,
    key: PropertyKey,
    member: &str,
    array_prototype: &JsObject,
    context: &mut Context,
) -> JsResult<()> {
    let value = array_prototype
        .get(JsString::from(member), context)
        .map_err(|error| js_error(error.to_string()))?;
    let descriptor = PropertyDescriptor::builder()
        .value(value)
        .writable(true)
        .enumerable(false)
        .configurable(true)
        .build();
    object
        .define_property_or_throw(key, descriptor, context)
        .map_err(|error| js_error(error.to_string()))?;
    Ok(())
}
