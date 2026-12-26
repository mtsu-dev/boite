/** A value as the script of a page has it, whatever its text holds: `<`, `>`, `/` and line separators never stay raw. */
export const js = (value: unknown): string =>
  (JSON.stringify(value) ?? 'undefined').replace(/[<>/\u2028\u2029]/g, c => `\\u${c.charCodeAt(0).toString(16).padStart(4, '0')}`);
