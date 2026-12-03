/**
 * One word for "the network may have changed", whoever heard it first: a core whose addresses changed
 * (`network.changed`), or the browser. `GroupLinks.start` listens and retries what was out of reach, without the wait.
 */
const listeners = new Set<() => void>();
/**
 * Apart from it, one machine's own client that came back by itself after failing, at its first hello: the link
 * likely did, not surely the network. Back after it had been ready, `Store.returns` counts it instead.
 */
const recoveries = new Set<() => void>();

export function networkChanged(): void {
  for (const listener of [...listeners]) listener();
}

export function onNetworkChange(listener: () => void): () => void {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

export function linkRecovered(): void {
  for (const listener of [...recoveries]) listener();
}

export function onLinkRecovered(listener: () => void): () => void {
  recoveries.add(listener);
  return () => { recoveries.delete(listener); };
}
