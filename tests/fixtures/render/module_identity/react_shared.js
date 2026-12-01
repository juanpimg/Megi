// Module-level singleton, the shape React 19 uses for `ReactSharedInternals`
// (`react/cjs/react.production.js`: `var R = { H: null, A: null, T: null, S: null }`).
// ECMA-262 §16.2.1.6: a realm has one Module Record per resolved URL, so every importer
// must observe this same object and the assignments below must be visible to all of them.
export const internals = { H: null };

export const loads = (globalThis.__reactLoads = (globalThis.__reactLoads || 0) + 1);
