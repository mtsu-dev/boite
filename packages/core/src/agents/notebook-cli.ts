/**
 * `boite mochi memory`, `remember --domain` and `recall` from a mochi's own
 * thread (`agents/cli.ts`): MEMORY.md with the list of its notebooks, one
 * notebook, a fact noted in one, and the search of what it once knew.
 */
import type { AgentRecallHit } from '@boite/contracts';
import type { CoreClient } from '../client.ts';

/** `--name <value>` among `words`, each at most once: the values, and the words left. */
function flags(action: string, words: readonly string[], names: Record<string, string>): { values: Record<string, string>; rest: string[] } {
  const values: Record<string, string> = {};
  const rest: string[] = [];
  for (let index = 0; index < words.length; index += 1) {
    const word = words[index]!;
    const name = word.startsWith('--') ? word.slice(2) : '';
    if (!Object.hasOwn(names, name)) { rest.push(word); continue; }
    const value = words[index + 1];
    if (value === undefined || value.startsWith('--') || !value.trim()) throw new Error(`mochi ${action} ${word} needs a value: ${names[name]}`);
    values[name] = value;
    index += 1;
  }
  return { values, rest };
}

const day = (at: number | null): string => at === null ? 'undated' : new Date(at).toISOString().slice(0, 10);

/** One hit as one line: its date, where it comes from, then the excerpt. */
export function recallLine(hit: AgentRecallHit): string {
  const where = hit.source === 'notebook' ? `notebook ${hit.where}`
    : hit.source === 'archive' ? 'older notes'
      : hit.source === 'conversation' ? `earlier conversation (${hit.role === 'user' ? 'asked' : 'you answered'})`
        : `desk thread ${hit.where}${hit.title ? ` ${JSON.stringify(hit.title.slice(0, 60))}` : ''}`;
  return `${day(hit.at)} ${where}: ${hit.snippet}`;
}

/** What `boite mochi <action>` answers when it is one of these; undefined for the other actions. */
export async function notebookCommand(client: CoreClient, threadId: string, agentId: string, action: string | undefined, words: string[]): Promise<unknown> {
  if (action === 'memory') {
    const { values, rest } = flags('memory', words, { domain: 'the name of a notebook' });
    if (rest.length) throw new Error(`mochi memory takes only --domain <name>, not ${JSON.stringify(rest.join(' '))}`);
    if (values.domain !== undefined) {
      const notebook = await client.call('agents.notebook.get', { threadId, name: values.domain });
      return { notebook: notebook.path, characters: notebook.characters, text: notebook.text };
    }
    const [brain, shelf] = await Promise.all([client.call('agents.brain.get', { threadId, agentId }), client.call('agents.notebooks.list', { threadId })]);
    return {
      memory: `${brain.path}/MEMORY.md`, text: brain.memory,
      ...(shelf.notebooks.length ? { notebooks: shelf.notebooks.map(n => `${n.name}, ${n.characters} characters${n.about ? `: ${n.about}` : ''}`) } : {}),
    };
  }
  if (action === 'remember' && words.includes('--domain')) {
    const { values, rest } = flags('remember', words, { domain: 'the name of a notebook', about: 'what a new notebook covers', replace: 'the start of the line to replace', section: 'the title of a heading' });
    const text = rest.join(' ').trim();
    if (!text) throw new Error('mochi remember needs the fact to note');
    const { domain, ...placed } = values;
    const noted = await client.call('agents.notebook.note', { threadId, name: domain!, text, ...placed });
    return { noted: text, notebook: noted.path, ...(noted.created ? { created: true } : {}), ...(placed.replace === undefined ? {} : { replaced: placed.replace }), ...(placed.section === undefined ? {} : { section: placed.section }), characters: noted.characters };
  }
  if (action === 'recall') {
    const { values, rest } = flags('recall', words, { limit: 'how many excerpts' });
    const query = rest.join(' ').trim();
    if (!query) throw new Error('mochi recall needs words to look for');
    const limit = values.limit === undefined ? undefined : Number(values.limit);
    if (limit !== undefined && (!Number.isInteger(limit) || limit < 1)) throw new Error('mochi recall --limit needs a whole number');
    const found = await client.call('agents.memory.recall', { threadId, query, ...(limit === undefined ? {} : { limit }) });
    return {
      query: found.query,
      hits: found.hits.map(recallLine),
      ...(found.more ? { more: `${found.more} more: --limit or more words` } : {}),
      ...(found.hits.length ? {} : { none: 'nothing found, which proves nothing: try another word' }),
    };
  }
  return undefined;
}
