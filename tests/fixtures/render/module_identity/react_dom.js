// Stands in for `react-dom-client`: it installs the hook dispatcher on the shared
// internals object while rendering, exactly like `renderWithHooks` does.
import { internals } from "./react_shared.js";

export function hydrateRoot(container) {
  internals.H = {
    useEffectEvent: function () {
      return function () {};
    },
  };
  const existing = container.firstChild;
  return { existing: existing, tree: existing ? existing.textContent : null };
}
