/**
 * The notebooks' part in a memory pass (`memory.ts`). A pass reads MEMORY.md
 * and only the notebooks the exchange concerns: the ones the mochi read or
 * wrote from its thread since the last pass, then the ones whose name the
 * exchange says, `SHOWN_MAX` at most and `SHOWN_CHARS` in all. Every other
 * notebook is listed by name, subject and size. Sending all of them would put
 * up to 30 × 32,000 characters more into every pass, for notebooks the
 * exchange did not touch.
 *
 * A notebook shown whole comes back whole; one only listed, or a new one,
 * gets lines added at its end, so a pass never rewrites what it did not read.
 * Every block is checked before anything is written, and a refused block
 * refuses the pass: nothing of it is written.
 */
import { AGENT_NOTEBOOK_MAX, AGENT_NOTEBOOKS_MAX, foldSearch, notebookName } from '@boite/contracts';
import type { AgentNotebook } from '@boite/contracts';
import { notebookHash, NOTEBOOKS, type AgentNotebooks } from './notebooks.ts';

/** The notebooks a pass reads whole, and their characters in all. */
const SHOWN_MAX = 3;
const SHOWN_CHARS = 24_000;
/** A rewrite that keeps less than this share of a file past `SHRINK_FLOOR` characters is refused as a loss, not a summary. */
const SHRINK_KEEP = 0.3;
const SHRINK_FLOOR = 1_500;
/** The instructions' own placeholder, which an answer that repeats them carries. */
const PLACEHOLDER = '<name>';

export interface PassShelf {
  /** Read whole by the pass, with the hash of what it read. */
  shown: { name: string; text: string; hash: string }[];
  /** Named only. */
  listed: AgentNotebook[];
}
export interface NotebookBlock { name: string; text: string }
/** `before`: the notebook's text when the pass checked it, null for a new one. */
export interface NotebookWrite { name: string; text: string; created: boolean; added: number; before: string | null }

/** Whether `after` characters of a file that held `before` lose most of it. */
export function lostMost(before: number, after: number): boolean {
  return before > SHRINK_FLOOR && after < before * SHRINK_KEEP;
}

/** Whether the exchange says the notebook's name as a word: `release-train` also as `release train`. */
function mentioned(name: string, exchange: string): boolean {
  return [...new Set([name, name.replace(/[-_]/g, ' ')])].some(variant => {
    const escaped = foldSearch(variant).replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    return new RegExp(`(^|[^\\p{L}\\p{N}])${escaped}($|[^\\p{L}\\p{N}])`, 'u').test(exchange);
  });
}

/** What a pass of the brain at `brainPath` reads of its notebooks for this exchange; the nightly tidy gives `touched` itself and leaves the next pass its own. */
export function passShelf(notebooks: AgentNotebooks, agentId: string, brainPath: string, exchange: string, touched: ReadonlySet<string> = notebooks.takeTouched(agentId)): PassShelf {
  const all = notebooks.list(brainPath);
  const folded = foldSearch(exchange);
  const concerned = [...all.filter(n => touched.has(n.name)), ...all.filter(n => !touched.has(n.name) && mentioned(n.name, folded))];
  const shown: PassShelf['shown'] = [];
  let size = 0;
  for (const notebook of concerned) {
    if (shown.length >= SHOWN_MAX) break;
    if (size + notebook.characters > SHOWN_CHARS) continue;
    const text = notebooks.read(brainPath, notebook.name);
    if (text === null) continue;
    shown.push({ name: notebook.name, text, hash: notebookHash(text) });
    size += text.length;
  }
  return { shown, listed: all.filter(n => !shown.some(s => s.name === n.name)) };
}

/**
 * The rules and data of a pass's prompt about notebooks, or null when it
 * needs none: no notebook yet and a map under half its target.
 */
export function notebookPrompt(agentName: string, memoryLength: number, target: number, shelf: PassShelf): { rules: string; data: string[] } | null {
  if (!shelf.shown.length && !shelf.listed.length && memoryLength <= target / 2) return null;
  const over = memoryLength > target;
  return {
    rules: `Notebooks: the detail of one domain (a project, a person, a field) goes in ${NOTEBOOKS}/<name>.md of ${agentName}'s brain, read only when that subject comes up; MEMORY.md keeps one line pointing to each.
- When MEMORY.md holds several lines on one domain, move them into its notebook and leave one pointer line: "<domain>: ${NOTEBOOKS}/<name>.md, <what it holds>".${over ? ' MEMORY.md is past its target: do it now for its largest domains.' : ''}
- Reconcile rather than pile up: update a notebook's section in place, merge repeats, keep dated reports as written, drop what is finished.
- A name is lowercase letters, digits, - or _; at most ${AGENT_NOTEBOOKS_MAX} notebooks of ${AGENT_NOTEBOOK_MAX} characters.
- A notebook shown whole below comes back whole. For any other, listed or new, give only the lines to add at its end; a new one starts with "# <name>: <what it covers>".`,
    data: [
      shelf.listed.length
        ? `The other notebooks, as JSON data: ${JSON.stringify(shelf.listed.map(({ name, about, characters }) => ({ name, about, characters })))}`
        : shelf.shown.length ? '' : 'There is no notebook yet.',
      ...shelf.shown.map(n => `Notebook ${JSON.stringify(n.name)}, shown whole, as JSON data: ${JSON.stringify(n.text)}`),
    ].filter(Boolean),
  };
}

/** The answer's notebook blocks, and the answer without them for `parseMemoryAnswer`. */
export function notebookBlocks(answer: string): { rest: string; blocks: NotebookBlock[] } {
  const blocks: NotebookBlock[] = [];
  const rest = answer.replace(/<notebook name="([^"\n]{1,200})">\n?([\s\S]*?)<\/notebook>/g, (_, name: string, text: string) => {
    if (name.trim() !== PLACEHOLDER) blocks.push({ name: name.trim(), text });
    return '';
  });
  return { rest, blocks };
}

/** The blocks of a pass's first answer and of its retry, one per notebook: a later whole text replaces, added lines add up. */
export function mergeBlocks(earlier: readonly NotebookBlock[], later: readonly NotebookBlock[], shown: Readonly<Record<string, string>> = {}): NotebookBlock[] {
  const merged = new Map<string, NotebookBlock>();
  for (const block of [...earlier, ...later]) {
    const checked = notebookName(block.name);
    const key = 'refused' in checked ? block.name : checked.name;
    const previous = merged.get(key);
    merged.set(key, previous && !Object.hasOwn(shown, key) ? { name: previous.name, text: `${previous.text.trimEnd()}\n${block.text}` } : block);
  }
  return [...merged.values()];
}

/**
 * What the blocks write, checked before anything is: valid names, the
 * notebooks shown unchanged since the pass read them, no rewrite that loses
 * most of one, the count and size caps. Throws the reason otherwise.
 */
export function planNotebooks(notebooks: AgentNotebooks, brainPath: string, blocks: readonly NotebookBlock[], shown: Readonly<Record<string, string>>): NotebookWrite[] {
  if (!blocks.length) return [];
  let count = notebooks.list(brainPath).length;
  const writes: NotebookWrite[] = [];
  for (const block of blocks) {
    const checked = notebookName(block.name);
    if ('refused' in checked) throw new Error(`The pass named a notebook ${JSON.stringify(block.name.slice(0, 80))}: ${checked.refused}`);
    const { name } = checked;
    const file = `${NOTEBOOKS}/${name}.md`;
    const existing = notebooks.read(brainPath, name);
    const lines = block.text.replace(/\r\n/g, '\n').split('\n').map(line => line.trimEnd());
    let next: string;
    // Own keys only: a notebook named `constructor` was never shown.
    if (Object.hasOwn(shown, name)) {
      if (notebookHash(existing ?? '') !== shown[name]) throw new Error(`${file} changed during the pass`);
      next = `${lines.join('\n').trim()}\n`;
      if (existing !== null && lostMost(existing.length, next.length)) throw new Error(`The rewrite of ${file} dropped most of it`);
    } else if (existing !== null) {
      // A line the notebook holds already, or that the blocks of a retried pass repeat, is added once.
      const known = new Set(existing.split('\n').map(line => line.trim()).filter(Boolean));
      const added = lines.filter(line => line.trim() && !known.has(line.trim()) && known.add(line.trim()));
      if (!added.length) continue;
      next = `${existing}${existing.endsWith('\n') ? '' : '\n'}${added.join('\n')}\n`;
    } else {
      const seen = new Set<string>();
      const body = lines.filter(line => !line.trim() || (!seen.has(line.trim()) && seen.add(line.trim()))).join('\n').trim();
      if (!body) continue;
      if (++count > AGENT_NOTEBOOKS_MAX) throw new Error(`A new notebook ${name} would pass the ${AGENT_NOTEBOOKS_MAX} a mochi keeps`);
      next = /^#{1,6}\s/.test(body) ? `${body}\n` : `# ${name}\n\n${body}\n`;
    }
    if (next.length > AGENT_NOTEBOOK_MAX) throw new Error(`${file} would hold ${next.length} of ${AGENT_NOTEBOOK_MAX} characters`);
    if (next === existing) continue;
    writes.push({ name, text: next, created: existing === null, added: next.length - (existing?.length ?? 0), before: existing });
  }
  return writes;
}
