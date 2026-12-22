/**
 * `boite mochi open` and `boite mochi tidy` from a mochi's own thread
 * (`agents/cli.ts`): its open list, read and changed one item at a time, and
 * the notes of its nightly tidies, the last of which it may undo.
 */
import { openItemLine, type AgentTidyNote } from '@boite/contracts';
import type { CoreClient } from '../client.ts';

/** `--name <value>` and lone `--switch` among `words`: the values, and the words left. */
function flags(action: string, words: readonly string[], names: Record<string, string>, switches: readonly string[] = []): { values: Record<string, string>; on: Set<string>; rest: string[] } {
  const values: Record<string, string> = {};
  const on = new Set<string>();
  const rest: string[] = [];
  for (let index = 0; index < words.length; index += 1) {
    const word = words[index]!;
    const name = word.startsWith('--') ? word.slice(2) : '';
    if (switches.includes(name)) { on.add(name); continue; }
    if (!Object.hasOwn(names, name)) {
      if (name) throw new Error(`mochi ${action} does not know ${word}; it takes ${[...Object.keys(names).map(n => `--${n}`), ...switches.map(n => `--${n}`)].join(', ') || 'no flag'}`);
      rest.push(word);
      continue;
    }
    const value = words[index + 1];
    if (value === undefined || value.startsWith('--') || !value.trim()) throw new Error(`mochi ${action} ${word} needs a value: ${names[name]}`);
    values[name] = value;
    index += 1;
  }
  return { values, on, rest };
}

const WAITS = 'user, other or none (back in progress)';
function waitsOf(value: string | undefined, none: boolean): 'user' | 'other' | null | undefined {
  if (value === undefined) return undefined;
  if (value === 'user' || value === 'other') return value;
  if (none && value === 'none') return null;
  throw new Error(`mochi open --waits takes ${none ? WAITS : 'user or other'}, not ${JSON.stringify(value)}`);
}
/** A field's value, `none` clearing it on an update. */
const field = (value: string | undefined, none: boolean): string | null | undefined => value === undefined ? undefined : none && value === 'none' ? null : value;

/** `--due`: a day as YYYY-MM-DD, `none` clearing it on an update; the core checks it is a calendar day. */
const dueOf = (value: string | undefined, none: boolean): string | null | undefined => value === undefined ? undefined : none && value === 'none' ? null : value;

const local = (at: number): string => {
  const d = new Date(at);
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
};

/** One tidy note as the command shows it. */
function noteView(note: AgentTidyNote): Record<string, unknown> {
  const usage = note.usage;
  return {
    at: local(note.at), id: note.at, status: note.status, note: note.note,
    ...(note.files.length ? { files: note.files } : {}),
    ...(note.undoneAt === undefined ? note.backup ? { undo: `boite mochi tidy undo ${note.at}` } : {} : { undone: local(note.undoneAt) }),
    ...(usage ? { tokens: { input: usage.inputTokens, output: usage.outputTokens, cacheRead: usage.cacheReadTokens, cacheWrite: usage.cacheWriteTokens }, ...(usage.costUsdEquivalent === null ? {} : { costUsdEquivalent: usage.costUsdEquivalent }) } : {}),
  };
}

/** What `boite mochi open|tidy ...` answers; undefined for the other actions. */
export async function openCommand(client: CoreClient, threadId: string, action: string | undefined, words: string[]): Promise<unknown> {
  if (action === 'tidy') {
    const [sub, ...rest] = words;
    if (sub === undefined) {
      const tidy = await client.call('agents.tidy.notes', { threadId });
      return {
        nightlyTidy: tidy.enabled ? 'on' : 'off',
        ...(tidy.running ? { running: true } : {}),
        notes: tidy.notes.map(noteView),
        ...(tidy.notes.length ? {} : { none: 'no tidy yet: the first runs around 3 a.m. after a day the mochi spoke with the user' }),
      };
    }
    if (sub !== 'undo') throw new Error('mochi tidy expects nothing or undo [<id>] [--force]');
    const { on, rest: left } = flags('tidy undo', rest, {}, ['force']);
    if (left.length > 1) throw new Error(`mochi tidy undo takes one id at most, not ${JSON.stringify(left.join(' '))}`);
    const at = left[0] === undefined ? undefined : Number(left[0]);
    if (at !== undefined && !Number.isSafeInteger(at)) throw new Error('mochi tidy undo needs the id boite mochi tidy shows');
    const undone = await client.call('agents.tidy.undo', { threadId, ...(at === undefined ? {} : { at }), ...(on.has('force') ? { force: true } : {}) });
    return { undone: local(undone.at), restored: undone.restored };
  }
  if (action !== 'open') return undefined;
  const [sub, ...rest] = words;
  if (sub === undefined || sub.startsWith('--')) {
    const { on, rest: left } = flags('open', words, {}, ['waiting']);
    if (left.length) throw new Error(`mochi open expects add, update, close or --waiting, not ${JSON.stringify(left.join(' '))}`);
    const list = await client.call('agents.open.list', { threadId, ...(on.has('waiting') ? { waiting: true } : {}) });
    return {
      list: list.path, items: list.items.map(openItemLine),
      ...(list.waiting ? { waitingForUser: list.waiting } : {}),
      ...(list.items.length ? {} : { none: list.exists ? on.has('waiting') ? 'nothing waits for the user' : 'the list is empty' : 'no list yet: boite mochi open add <text> starts it' }),
    };
  }
  if (sub === 'add') {
    const { values, rest: left } = flags('open add', rest, { waits: 'user or other', due: 'a day, YYYY-MM-DD', blocked: 'what blocks it', see: 'a thread, PR, file or URL' });
    const text = left.join(' ').trim();
    if (!text) throw new Error('mochi open add needs the text of the item');
    const waits = waitsOf(values.waits, false);
    const added = await client.call('agents.open.add', { threadId, text, ...(waits ? { waits } : {}), ...(values.due === undefined ? {} : { due: values.due }), ...(values.blocked === undefined ? {} : { blockedBy: values.blocked }), ...(values.see === undefined ? {} : { see: values.see }) });
    return { added: added.item.id, item: openItemLine(added.item), list: added.path, items: added.count };
  }
  if (sub === 'update') {
    const [id, ...more] = rest;
    if (!id || id.startsWith('--')) throw new Error('mochi open update needs an item id (boite mochi open lists them)');
    const { values, rest: left } = flags('open update', more, { waits: WAITS, due: 'a day, YYYY-MM-DD, or none', blocked: 'what blocks it, or none', see: 'a pointer, or none' });
    const text = left.join(' ').trim();
    const waits = waitsOf(values.waits, true);
    const due = dueOf(values.due, true);
    const blockedBy = field(values.blocked, true);
    const see = field(values.see, true);
    const updated = await client.call('agents.open.update', { threadId, id, ...(text ? { text } : {}), ...(waits === undefined ? {} : { waits }), ...(due === undefined ? {} : { due }), ...(blockedBy === undefined ? {} : { blockedBy }), ...(see === undefined ? {} : { see }) });
    return { updated: updated.item.id, item: openItemLine(updated.item) };
  }
  if (sub === 'close') {
    const [id, ...more] = rest;
    if (!id || id.startsWith('--')) throw new Error('mochi open close needs an item id (boite mochi open lists them)');
    const reason = more.join(' ').trim();
    const closed = await client.call('agents.open.close', { threadId, id, ...(reason ? { reason } : {}) });
    return { closed: closed.item.id, archive: closed.archive, items: closed.count, recall: 'boite mochi recall finds it' };
  }
  throw new Error('mochi open expects add, update, close or --waiting; boite mochi help lists them');
}
