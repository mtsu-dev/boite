/** The address `text` spells, or null when it is not one: `URL.canParse` needs Safari 17 (`browser-floor.ts`). */
export function parseUrl(text: string): URL | null {
  try { return new URL(text); } catch { return null; }
}
