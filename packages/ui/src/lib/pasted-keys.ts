/** Look only at the text being pasted, before the browser edits the draft or its undo history. */
const token = /\b(?:sk-[A-Za-z0-9_-]{20,}|(?:sk|rk)_(?:live|test)_[A-Za-z0-9_]{16,}|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{30,}|(?:AKIA|ASIA)[A-Z0-9]{16}|AIza[\w-]{35}|xox[baprs]-[\w-]{16,}|[MN][\w-]{22,27}\.[\w-]{6}\.[\w-]{25,})/g;
const assignment = /\b(?:[a-z][\w-]{0,62}[_-])?(?:api[_-]?key|access[_-]?key(?:[_-]?id)?|token|secret(?:[_-]?key)?|password)["']?[ \t]*[:=][ \t]*(?:"([^"\r\n]+)"|'([^'\r\n]+)'|([^\s"'`,;#]+))/gi;

export function pastedKeys(text: string) {
  const spans: { start: number; end: number; value: string }[] = [];
  for (const match of text.matchAll(assignment)) {
    const value = match[1] ?? match[2] ?? match[3]!;
    if (value.length < 8 || /^(?:secret:sec_|\$|<|\*+|\.+|your[_-]|example|changeme)/i.test(value)) continue;
    if (match[3] && /^(?:[a-z_$][\w$]*(?:\.[\w$]+)+|undefined|null|true|false|none|string)$|^[a-z_$][\w$.]*[([]/i.test(value)) continue;
    const start = match.index + match[0].lastIndexOf(value);
    spans.push({ start, end: start + value.length, value });
  }
  for (const match of text.matchAll(token)) {
    spans.push({ start: match.index, end: match.index + match[0].length, value: match[0] });
  }
  if (!spans.length) return null;
  const values = new Map<string, number>();
  const pieces: (string | number)[] = [];
  let at = 0;
  for (const { start, end, value } of spans.sort((a, b) => a.start - b.start || b.end - a.end)) {
    if (start < at) continue;
    if (!values.has(value)) values.set(value, values.size);
    pieces.push(text.slice(at, start), values.get(value)!);
    at = end;
  }
  pieces.push(text.slice(at));
  return {
    values: [...values.keys()],
    replace: (refs: string[]) => pieces.map(piece => typeof piece === 'string' ? piece : refs[piece]).join('')
  };
}
