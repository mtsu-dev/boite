/**
 * True when `live` would serialize to the JSON `stored` was parsed from: an
 * undefined field or a function is absent, an undefined array entry is null.
 * The order of keys does not matter. It stops at the first difference and
 * builds no string, where comparing two `JSON.stringify` results serialized
 * every provider and account on each accounts list.
 */
export function sameJson(live: unknown, stored: unknown): boolean {
  if (live === stored) return true;
  if (live === undefined) return stored === null;
  if (typeof live !== 'object' || live === null || typeof stored !== 'object' || stored === null) return false;
  if (Array.isArray(live)) {
    if (!Array.isArray(stored) || live.length !== stored.length) return false;
    for (let index = 0; index < live.length; index++) if (!sameJson(live[index] ?? null, stored[index])) return false;
    return true;
  }
  if (Array.isArray(stored)) return false;
  const values = stored as Record<string, unknown>;
  let count = 0;
  for (const [key, value] of Object.entries(live)) {
    if (value === undefined || typeof value === 'function') continue;
    count++;
    if (!Object.hasOwn(values, key) || !sameJson(value, values[key])) return false;
  }
  return count === Object.keys(values).length;
}
