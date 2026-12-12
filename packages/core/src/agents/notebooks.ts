/**
 * A mochi's notebooks: `notebooks/<name>.md` in its brain, one per domain,
 * holding the detail MEMORY.md (its map, read every turn) points to. No turn
 * reads one by itself: the context block lists each in a line (name, size,
 * what it covers) and the mochi reads one with `boite mochi memory --domain`.
 * The list is the folder itself, never lines of MEMORY.md, so a notebook
 * copied in by hand (another mochi's MEMORY.md, say) is listed as it is, and
 * a brain without the folder is as it was.
 *
 * The protections of MEMORY.md hold (`brain-files.ts`): no link anywhere on
 * the way, a rewrite through a temporary file, a name of letters, digits, `-`
 * and `_` only (`notebookName`), `AGENT_NOTEBOOK_MAX` characters a notebook
 * and `AGENT_NOTEBOOKS_MAX` notebooks.
 */
import { createHash } from 'node:crypto';
import { existsSync, lstatSync, mkdirSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { AGENT_NOTE_MAX, AGENT_NOTEBOOK_MAX, AGENT_NOTEBOOKS_MAX, memoryHeading, notebookName, placeMemoryNote } from '@boite/contracts';
import type { AgentNotebook, AgentNotebookText, AgentProfile, MemoryPlacement, RpcParams } from '@boite/contracts';
import type { Core } from '../core.ts';
import { messageOf, refused } from '../errors.ts';
import { appendBrainFile, checkBrainPath, createBrainFile, readBrainFile, rewriteBrainFile } from './brain-files.ts';
import { recall } from './recall.ts';
import type { AgentStore } from './store.ts';
import { object, text } from './validation.ts';

/** The brain's folder of notebooks. */
export const NOTEBOOKS = 'notebooks';
/** A notebook past this many bytes is listed but not read: Boite writes one of `AGENT_NOTEBOOK_MAX` characters at most. */
const READ_MAX = 4 * AGENT_NOTEBOOK_MAX;
/** Files one listing reads at most, past the cap included. */
const LISTED_MAX = 100;
const ABOUT_MAX = 100;
const HEADING = /^#{1,6}\s+(.*?)[\s#]*$/;

export const notebookHash = (text: string): string => createHash('sha256').update(text).digest('hex');
const today = (): string => new Date().toISOString().slice(0, 10);

/** What a notebook covers: its first line when that line is a heading, less the notebook's name. */
function aboutOf(name: string, text: string): string {
  const first = text.split('\n').find(line => line.trim())?.trim() ?? '';
  let about = HEADING.exec(first)?.[1]?.trim() ?? '';
  const lower = about.toLowerCase();
  for (const variant of new Set([name, name.replace(/[-_]/g, ' ')])) {
    if (!lower.startsWith(variant) || /[\p{L}\p{N}]/u.test(lower.charAt(variant.length))) continue;
    about = about.slice(variant.length).replace(/^[\s:,.()\p{Pd}]+/u, '');
    break;
  }
  return about.length > ABOUT_MAX ? `${about.slice(0, ABOUT_MAX - 1)}…` : about;
}

interface Cached { mtime: number; size: number; characters: number; about: string }

export class AgentNotebooks {
  /** What each listed file held, while its time and size stay the same: a listing reads only what changed. */
  readonly #cache = new Map<string, Cached>();
  /** The notebooks each mochi read or wrote from its own thread since its last memory pass. */
  readonly #touched = new Map<string, Set<string>>();
  readonly #store: AgentStore;
  constructor(store: AgentStore) { this.#store = store; }

  #root(): string { return this.#store.resident.brainRoot().path; }

  /** The name `raw` gives, or the refusal of the field `domain`. */
  name(raw: unknown): string {
    const checked = notebookName(text(raw, 'domain', 200));
    if ('refused' in checked) throw refused(checked.refused, { field: 'domain', expected: 'letters, digits, - or _' });
    return checked.name;
  }

  /** The notebooks of the brain at `brainPath`, by name; a file that is no notebook (another name, a link, a folder) is left out. */
  list(brainPath: string): AgentNotebook[] {
    const root = this.#root();
    const folder = join(brainPath, NOTEBOOKS);
    checkBrainPath(root, folder, true);
    let entries: string[];
    try { entries = readdirSync(folder).sort(); } catch { return []; }
    const found: AgentNotebook[] = [];
    for (const entry of entries) {
      if (found.length >= LISTED_MAX) break;
      const name = entry.endsWith('.md') ? entry.slice(0, -3) : '';
      const checked = notebookName(name);
      if ('refused' in checked || checked.name !== name) continue;
      const path = join(folder, entry);
      let stat;
      try { stat = lstatSync(path); } catch { continue; }
      if (!stat.isFile()) continue;
      let info = this.#cache.get(path);
      if (info?.mtime !== stat.mtimeMs || info.size !== stat.size) {
        let content = '';
        try { if (stat.size <= READ_MAX) content = readBrainFile(root, path); } catch { continue; }
        info = { mtime: stat.mtimeMs, size: stat.size, characters: stat.size <= READ_MAX ? content.length : stat.size, about: aboutOf(name, content) };
        this.#cache.set(path, info);
      }
      found.push({ name, about: info.about, characters: info.characters, path, updatedAt: Math.round(stat.mtimeMs) });
    }
    return found;
  }

  /** A notebook's text, or null when there is none of that name. */
  read(brainPath: string, name: string): string | null {
    const path = join(brainPath, NOTEBOOKS, `${name}.md`);
    try {
      checkBrainPath(this.#root(), path);
      if (lstatSync(path).size > READ_MAX) throw refused(`${path} is too long to read here; read the file itself`, { path, field: 'domain' });
      return readBrainFile(this.#root(), path);
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === 'ENOENT') return null;
      throw error;
    }
  }

  /** `boite mochi memory --domain`: one notebook whole. */
  get(agentId: string, raw: unknown, own: boolean): AgentNotebookText {
    const brainPath = this.#store.resident.brain(agentId).path;
    const name = this.name(raw);
    const text = this.read(brainPath, name);
    const path = join(brainPath, NOTEBOOKS, `${name}.md`);
    if (text === null) throw refused(`no notebook ${name} in ${join(brainPath, NOTEBOOKS)}; boite mochi memory lists yours, boite mochi remember --domain ${name} <fact> starts it`, { field: 'domain', path });
    if (own) this.#touch(agentId, name);
    return { ...this.#entry(brainPath, name, text), text };
  }

  /**
   * `boite mochi remember --domain`: a dated line at the end of the notebook,
   * which it starts when there is none (`# <name>: <about>`), or placed as on
   * MEMORY.md (`placeMemoryNote`). A `section` the notebook lacks is added at
   * its end with the line under it, so a subject keeps one place.
   */
  note(agentId: string, params: Pick<RpcParams<'agents.notebook.note'>, 'name' | 'text' | 'replace' | 'section' | 'about'>, own: boolean): AgentNotebookText & { created: boolean } {
    const brainPath = this.#store.resident.brain(agentId).path;
    const name = this.name(params.name);
    const line = text(params.text, 'text', AGENT_NOTE_MAX).replace(/\s*\n\s*/g, ' ');
    const placement: MemoryPlacement = {
      ...(params.replace === undefined ? {} : { replace: text(params.replace, 'replace', AGENT_NOTE_MAX) }),
      ...(params.section === undefined ? {} : { section: text(params.section, 'section', 200) }),
    };
    const about = params.about === undefined ? '' : text(params.about, 'about', ABOUT_MAX, true).replace(/\s+/g, ' ');
    const root = this.#root();
    const folder = join(brainPath, NOTEBOOKS);
    const path = join(folder, `${name}.md`);
    const file = `${NOTEBOOKS}/${name}.md`;
    const entry = `- ${today()} ${line}`;
    const existing = this.read(brainPath, name);
    if (existing === null && this.list(brainPath).length >= AGENT_NOTEBOOKS_MAX) {
      throw refused(`${folder} holds ${AGENT_NOTEBOOKS_MAX} notebooks, the most a mochi keeps; note this in one of them (boite mochi memory lists them) or merge two`, { field: 'domain', path: folder });
    }
    const base = existing ?? `# ${name}${about ? `: ${about}` : ''}\n`;
    let next: string;
    const sectionTitle = placement.section?.trim().replace(/^#+\s*/, '');
    if (placement.section !== undefined && placement.replace === undefined && sectionTitle && memoryHeading(base.split('\n'), placement.section) < 0) {
      next = `${base.trimEnd()}\n\n## ${sectionTitle}\n${entry}\n`;
    } else if (placement.replace === undefined && placement.section === undefined) {
      next = `${base}${base.length === 0 || base.endsWith('\n') ? '' : '\n'}${existing === null ? '\n' : ''}${entry}\n`;
    } else {
      const placed = placeMemoryNote(base, entry, placement, file, `boite mochi memory --domain ${name}`);
      if ('refused' in placed) throw refused(placed.refused, { field: placed.field, path });
      next = placed.memory;
    }
    if (next.length > AGENT_NOTEBOOK_MAX) {
      throw refused(`${file} would hold ${next.length} of ${AGENT_NOTEBOOK_MAX} characters; rewrite ${path} shorter (merge lines, drop what is finished) or move part of its subject to another notebook`, { field: 'text', path });
    }
    if (existing === null) this.#create(root, folder, path, next);
    else if (placement.replace === undefined && placement.section === undefined) appendBrainFile(root, path, next.slice(existing.length));
    else rewriteBrainFile(root, path, next);
    if (own) this.#touch(agentId, name);
    return { ...this.#entry(brainPath, name, next), text: next, created: existing === null };
  }

  /** A notebook written by a memory pass (`memory-notebooks.ts`): new, or its whole text again. */
  write(brainPath: string, name: string, next: string, created: boolean): void {
    const root = this.#root();
    const folder = join(brainPath, NOTEBOOKS);
    const path = join(folder, `${name}.md`);
    if (created) this.#create(root, folder, path, next);
    else rewriteBrainFile(root, path, next);
  }

  /** The notebooks the mochi read or wrote since the last pass, forgotten as the next one takes them. */
  takeTouched(agentId: string): Set<string> {
    const touched = this.#touched.get(agentId) ?? new Set<string>();
    this.#touched.delete(agentId);
    return touched;
  }

  #touch(agentId: string, name: string): void {
    const touched = this.#touched.get(agentId) ?? new Set<string>();
    touched.add(name);
    this.#touched.set(agentId, touched);
  }

  #create(root: string, folder: string, path: string, content: string): void {
    checkBrainPath(root, folder, true);
    try { mkdirSync(folder); } catch (error) { if ((error as NodeJS.ErrnoException).code !== 'EEXIST') throw error; }
    createBrainFile(root, path, content);
  }

  #entry(brainPath: string, name: string, content: string): AgentNotebook {
    const path = join(brainPath, NOTEBOOKS, `${name}.md`);
    let updatedAt = Date.now();
    try { updatedAt = Math.round(lstatSync(path).mtimeMs); } catch { /* written just now */ }
    return { name, about: aboutOf(name, content), characters: content.length, path, updatedAt };
  }
}

const rounded = (characters: number): string => characters < 1_000 ? 'under 1k characters' : `${Math.round(characters / 1_000)}k characters`;

/**
 * The context block's section of notebooks: one line each, its size rounded
 * to a thousand characters so that a note does not send the section again.
 * Empty while the brain has no folder of notebooks, so the block of a brain
 * that never had one is as before; once there, an empty folder says so.
 */
export function notebooksContext(core: Core, brainPath: string): string {
  let notebooks: AgentNotebook[];
  try { notebooks = core.workforce.memory.notebooks.list(brainPath); } catch (error) { return `Your notebooks cannot be read: ${messageOf(error)}`; }
  const folder = join(brainPath, NOTEBOOKS);
  if (!notebooks.length) return existsSync(folder) ? `Your notebooks go in ${folder}; there is none now.` : '';
  const shown = notebooks.slice(0, AGENT_NOTEBOOKS_MAX);
  const lines = shown.map(n => `- ${n.name}, ${rounded(n.characters)}${n.about ? `: ${n.about}` : ''}`);
  const more = notebooks.length - shown.length;
  return `Your notebooks, in ${folder}, each read only when its subject comes up (boite mochi memory --domain <name>):\n${lines.join('\n')}${more ? `\n${more} more: boite mochi memory` : ''}`;
}

/** The mochi a call names: the owner's `agentId`, or the one whose thread calls, which acts for itself only. */
export function namedMochi(core: Core, params: unknown, method: string): { agent: AgentProfile; own: boolean } {
  object(params, 'params');
  const store = core.workforce;
  if (params.threadId !== undefined) {
    const threadId = text(params.threadId, 'threadId', 160);
    const agent = store.agentOfThread(threadId);
    if (!agent) throw refused(`${method}: ${threadId} is no mochi's thread`, { field: 'threadId', expected: 'the thread of a mochi' });
    if (params.agentId !== undefined && params.agentId !== agent.id) throw refused(`${method}: an agent acts for itself only`, { field: 'agentId' });
    return { agent, own: true };
  }
  return { agent: store.records.get('profile', text(params.agentId, 'agentId', 160)), own: false };
}

export function registerNotebookMethods(core: Core): void {
  const shelf = () => core.workforce.memory.notebooks;
  core.router.register('agents.notebooks.list', params => {
    const { agent } = namedMochi(core, params, 'agents.notebooks.list');
    const brainPath = core.workforce.resident.brain(agent.id).path;
    return { folder: join(brainPath, NOTEBOOKS), notebooks: shelf().list(brainPath) };
  });
  core.router.register('agents.notebook.get', params => {
    const { agent, own } = namedMochi(core, params, 'agents.notebook.get');
    return shelf().get(agent.id, params.name, own);
  });
  core.router.register('agents.notebook.note', params => {
    const { agent, own } = namedMochi(core, params, 'agents.notebook.note');
    return shelf().note(agent.id, params, own);
  });
  core.router.register('agents.memory.recall', (params, { signal }) => {
    const { agent } = namedMochi(core, params, 'agents.memory.recall');
    return recall(core, agent, params, signal);
  });
}
