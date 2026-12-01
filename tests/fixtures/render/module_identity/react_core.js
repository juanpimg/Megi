// Stands in for `react-core`'s `CommitEffect`: it calls a hook through the shared
// dispatcher. If the renderer and the components hold different evaluations of
// `react_shared.js`, `internals.H` is still `null` here and the render aborts.
import { internals } from "./react_shared.js";

export function commitEffect(props) {
  const dispatcher = internals;
  const event = dispatcher.H.useEffectEvent(props.onCommit);
  return event;
}
