/**
 * An opaque name of the subscription proxy in the settings (`Settings.subscriptionProxy`): the core answers model lists
 * through it and drops them all when it changes, while no provider or account row shows it. The caches keep this name
 * beside their lists, not the gateway's addresses. No proxy is null, as a cache written before the name says.
 */
export function proxyRevision(settings: { subscriptionProxy?: unknown } | null | undefined): string | null {
  const proxy = settings?.subscriptionProxy ?? null;
  if (proxy === null) return null;
  const text = JSON.stringify(proxy);
  // Two FNV-1a passes with different seeds: 64 bits, so two configurations a user moves between never share a name.
  let low = 0x811c9dc5, high = 0x01000193 ^ 0x9e3779b9;
  for (let index = 0; index < text.length; index++) {
    const code = text.charCodeAt(index);
    low = Math.imul(low ^ code, 0x01000193) >>> 0;
    high = Math.imul(high ^ code, 0x01000193) >>> 0;
  }
  return low.toString(16).padStart(8, '0') + high.toString(16).padStart(8, '0');
}
