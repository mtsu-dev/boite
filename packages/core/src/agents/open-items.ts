/**
 * A mochi's open list (`OPEN.md` in its brain, format in `agent-open.ts` of
 * `@boite/contracts`): what it follows, in progress or waiting, one line per
 * item with a short stable id. MEMORY.md stays the map; this list changes
 * every day, and a closed item leaves it for `memories-archive.md`, dated,
 * where `boite mochi recall` finds it.
 *
 * Only the mochi (its own thread), its passes and the owner write it: a
 * thread the mochi started proposes, the mochi writes. The protections of
 * MEMORY.md hold (`brain-files.ts`): no link on the way, a rewrite through a
 * temporary file, and caps in items and characters whose refusal says what to
 * close or merge. Nothing migrates: the list starts with the first item or
 * the first nightly tidy, and a brain without OPEN.md sends the block it sent
 * before.
 */
import { randomBytes } from 'node:crypto';
import { lstatSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import {
  AGENT_OPEN_DUE_REFUSAL, AGENT_OPEN_FIELD_MAX, AGENT_OPEN_FILE, AGENT_OPEN_MAX, AGENT_OPEN_TEXT_MAX, changeOpenItems, isOpenDay, parseOpenItems,
  type AgentOpenChange, type AgentOpenItem, type AgentOpenList, type AgentOpenState, type RpcParams, type RpcResult,
} from '@boite/contracts';
import type { Core } from '../core.ts';
import { messageOf, refused } from '../errors.ts';
import { appendBrainFile, checkBrainPath, createBrainFile, readBrainFile, rewriteBrainFile } from './brain-files.ts';
import { namedMochi } from './notebooks.ts';
import type { AgentStore } from './store.ts';
import { text } from './validation.ts';

/** Where closed items and what a tidy takes out of MEMORY.md go (`MEMORY_ARCHIVE` in `context.ts`). */
export const ARCHIVE = 'memories-archive.md';
/** The heading of an archive Boite starts; an older one keeps its own (`migration.ts`). */
export const ARCHIVE_HEADER = '# Older notes\n\nWhat left this mochi\'s memory and open list, dated. Read it when it matters; nothing here is sent by itself.\n\n';
/** The characters of item lines the context block carries; the rest are counted, read with `boite mochi open`. */
export const OPEN_CONTEXT_MAX = 2_500;
/** OPEN.md past this many bytes is not read: Boite writes one of `AGENT_OPEN_MAX` characters at most. */
const READ_MAX = 4 * AGENT_OPEN_MAX;
/** Letters an id is drawn from: no 0/o, 1/l/i to misread. */
const ID_LETTERS = 'abcdefghjkmnpqrstuvwxyz23456789';
export const today = (): string => new Date().toISOString().slice(0, 10);
/** This machine's calendar day, which a due date is compared with. */
export function localDay(at = Date.now()): string {
  const d = new Date(at);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
}

export class OpenItems {
  readonly #store: AgentStore;
  constructor(store: AgentStore) { this.#store = store; }

  #root(): string { return this.#store.resident.brainRoot().path; }
  path(brainPath: string): string { return join(brainPath, AGENT_OPEN_FILE); }

  /** OPEN.md's text, or null when the brain has none. */
  read(brainPath: string): string | null {
    const path = this.path(brainPath);
    try {
      checkBrainPath(this.#root(), path);
      if (lstatSync(path).size > READ_MAX) throw refused(`${path} is too long to read here; read the file itself and close what is done`, { path, field: 'path' });
      return readBrainFile(this.#root(), path);
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === 'ENOENT') return null;
      throw error;
    }
  }

  /** The list of the brain at `brainPath`; with `waiting`, the items that wait for the user alone. */
  listOf(brainPath: string, waiting = false): AgentOpenList {
    const file = this.read(brainPath);
    const items = file === null ? [] : parseOpenItems(file);
    const forUser = items.filter(item => item.state === 'waits user');
    return { path: this.path(brainPath), exists: file !== null, items: waiting ? forUser : items, count: items.length, waiting: forUser.length };
  }

  /** The list one mochi keeps: the read other parts of Boite use (the morning brief, the mochi's page). */
  list(agentId: string, waiting = false): AgentOpenList {
    return this.listOf(this.#store.resident.brain(agentId).path, waiting);
  }

  /** A new id: not one the list or the archive holds. */
  newId(brainPath: string, taken: Iterable<string> = []): string {
    const used = new Set(taken);
    for (const item of parseOpenItems(this.read(brainPath) ?? '')) used.add(item.id);
    let archive = '';
    try { archive = readBrainFile(this.#root(), join(brainPath, ARCHIVE)); } catch { /* No archive yet, or one too odd to read: the list's ids still differ. */ }
    for (const match of archive.matchAll(/\[([a-z0-9]{3,12})\]/g)) used.add(match[1]!);
    for (;;) {
      const bytes = randomBytes(4);
      const id = Array.from(bytes, byte => ID_LETTERS[byte % ID_LETTERS.length]).join('');
      if (!used.has(id)) return id;
    }
  }

  /** One change, written: OPEN.md whole (started when there is none), then a closed item's line at the end of the archive. */
  change(brainPath: string, change: AgentOpenChange): { item: AgentOpenItem; file: string; archived?: string } {
    const path = this.path(brainPath);
    const before = this.read(brainPath);
    const changed = changeOpenItems(before ?? '', change, today(), path);
    if ('refused' in changed) throw refused(changed.refused, { field: changed.field, path });
    this.write(brainPath, changed.file, before !== null);
    if (changed.archived) this.archive(brainPath, [changed.archived]);
    return changed;
  }

  /** OPEN.md as `next`: new, or whole again through a temporary file. */
  write(brainPath: string, next: string, existed: boolean): void {
    if (existed) rewriteBrainFile(this.#root(), this.path(brainPath), next);
    else createBrainFile(this.#root(), this.path(brainPath), next);
  }

  /** Removes OPEN.md, when undoing the tidy that started it. */
  remove(brainPath: string): void {
    const path = this.path(brainPath);
    checkBrainPath(this.#root(), path);
    rmSync(path, { force: true });
  }

  /** Lines at the end of `memories-archive.md`, which this starts when there is none. */
  archive(brainPath: string, lines: readonly string[]): void {
    if (!lines.length) return;
    const path = join(brainPath, ARCHIVE);
    let current: string | null = null;
    try { current = readBrainFile(this.#root(), path); } catch (error) { if ((error as NodeJS.ErrnoException).code !== 'ENOENT') throw error; }
    const body = `${lines.join('\n')}\n`;
    if (current === null) createBrainFile(this.#root(), path, `${ARCHIVE_HEADER}${body}`);
    else appendBrainFile(this.#root(), path, `${current.length && !current.endsWith('\n') ? '\n' : ''}${body}`);
  }

  /** `agents.open.add`: one item, in progress or waiting for the user or something else. */
  add(agentId: string, params: RpcParams<'agents.open.add'>): RpcResult<'agents.open.add'> {
    const brainPath = this.#store.resident.brain(agentId).path;
    const state = stateOf(params.waits, 'waits');
    const change: AgentOpenChange = {
      kind: 'add', id: this.newId(brainPath), state: state ?? 'doing', text: text(params.text, 'text', AGENT_OPEN_TEXT_MAX),
      ...(params.due === undefined ? {} : { due: dueOf(params.due, false)! }),
      ...(params.blockedBy === undefined ? {} : { blockedBy: text(params.blockedBy, 'blockedBy', AGENT_OPEN_FIELD_MAX) }),
      ...(params.see === undefined ? {} : { see: text(params.see, 'see', AGENT_OPEN_FIELD_MAX) }),
    };
    const { item, file } = this.change(brainPath, change);
    this.#store.changed();
    return { item, path: this.path(brainPath), count: parseOpenItems(file).length };
  }

  /** `agents.open.update`: what it gives replaces, the rest stays. */
  update(agentId: string, params: RpcParams<'agents.open.update'>): RpcResult<'agents.open.update'> {
    const brainPath = this.#store.resident.brain(agentId).path;
    const field = (value: string | null | undefined, name: string) => value === undefined || value === null ? value : text(value, name, AGENT_OPEN_FIELD_MAX);
    const change: AgentOpenChange = {
      kind: 'update', id: text(params.id, 'id', 40),
      ...(params.text === undefined ? {} : { text: text(params.text, 'text', AGENT_OPEN_TEXT_MAX) }),
      ...(params.waits === undefined ? {} : { state: stateOf(params.waits, 'waits') ?? 'doing' }),
      ...(params.due === undefined ? {} : { due: dueOf(params.due, true) }),
      ...(params.blockedBy === undefined ? {} : { blockedBy: field(params.blockedBy, 'blockedBy') }),
      ...(params.see === undefined ? {} : { see: field(params.see, 'see') }),
    };
    if (Object.keys(change).length === 2) throw refused('agents.open.update: give the new text, waits, due, blockedBy or see', { field: 'text' });
    const { item } = this.change(brainPath, change);
    this.#store.changed();
    return { item, path: this.path(brainPath) };
  }

  /** `agents.open.close`: the line leaves for the archive. */
  close(agentId: string, params: RpcParams<'agents.open.close'>): RpcResult<'agents.open.close'> {
    const brainPath = this.#store.resident.brain(agentId).path;
    const reason = params.reason === undefined ? undefined : text(params.reason, 'reason', AGENT_OPEN_FIELD_MAX, true);
    const { item, file } = this.change(brainPath, { kind: 'close', id: text(params.id, 'id', 40), ...(reason ? { reason } : {}) });
    this.#store.changed();
    return { item, archive: join(brainPath, ARCHIVE), count: parseOpenItems(file).length };
  }
}

/** A due day as given: a calendar day, or `null` to clear it on an update. */
function dueOf(due: unknown, clears: boolean): string | null {
  if (due === null && clears) return null;
  if (typeof due !== 'string' || !isOpenDay(due.trim())) throw refused(AGENT_OPEN_DUE_REFUSAL, { field: 'due' });
  return due.trim();
}

function stateOf(waits: unknown, field: string): AgentOpenState | null {
  if (waits === undefined || waits === null) return null;
  if (waits === 'user') return 'waits user';
  if (waits === 'other') return 'waits other';
  throw refused(`${field}: expected user or other`, { field });
}

/**
 * An item as the block shows it, about as long as the follow-up line it
 * replaces in MEMORY.md: its id, its opening date, its state unless it is in
 * progress, and the stale mark the guide tells the mochi to ask about.
 */
function contextLine(item: AgentOpenItem, day: string): string {
  const state = item.state === 'doing' ? '' : `${item.state}: `;
  const due = item.due ? ` | due ${item.due}${item.due < day ? ', overdue' : item.due === day ? ', today' : ''}` : '';
  const blocked = item.blockedBy ? ` | blocked by: ${item.blockedBy}` : '';
  return `- [${item.id}] ${item.opened ? `${item.opened} ` : ''}${state}${item.text}${due}${blocked}${item.see ? ` | see: ${item.see}` : ''}${item.stale ? ' | stale' : ''}`;
}

function priority(item: AgentOpenItem, day: string): number {
  if (item.due && item.due <= day) return 0;
  if (item.state === 'waits user') return 1;
  if (item.blockedBy || item.state === 'waits other') return 2;
  return 3;
}

/** Oldest due date first, then decisions and blockers, preserving file order within each group. */
function openLines(items: readonly AgentOpenItem[], day: string, limit: number, brief: boolean): string {
  const ordered = items.filter(item => !brief || priority(item, day) < 3)
    .sort((a, b) => priority(a, day) - priority(b, day)
      || (priority(a, day) === 0 ? a.due!.localeCompare(b.due!) : 0));
  const lines: string[] = [];
  let size = 0;
  for (const item of ordered) {
    const line = contextLine(item, day);
    if (size + line.length + 1 > limit) break;
    lines.push(line);
    size += line.length + 1;
  }
  const more = ordered.length - lines.length;
  if (more) lines.push(`${more} more: boite mochi open`);
  return lines.join('\n');
}

/** The morning pass needs just the deadlines, decisions and blockers. */
export function openBrief(items: readonly AgentOpenItem[], day: string): string {
  return openLines(items, day, 1_500, true);
}

/**
 * What the open list adds to the memory section of the context block, after MEMORY.md: ''
 * while the brain has no item, so a brain without a list sends the block it
 * sent before. What is overdue or due today comes first, then what waits
 * for the user, then blockers and work in progress, up to `OPEN_CONTEXT_MAX`
 * characters; the rest is counted. It rides with MEMORY.md, so a change goes
 * as the lines added and removed (`memory-change.ts`), not the list again.
 */
export function openContext(core: Core, brainPath: string): string {
  let list: AgentOpenList;
  try { list = core.workforce.memory.open.listOf(brainPath); } catch (error) { return `## Open items\nYour open list cannot be read: ${messageOf(error)}`; }
  if (!list.items.length) return '';
  return `## Open items\n${openLines(list.items, localDay(), OPEN_CONTEXT_MAX, false)}`;
}

export function registerOpenMethods(core: Core): void {
  const open = () => core.workforce.memory.open;
  core.router.register('agents.open.list', params => {
    const { agent } = namedMochi(core, params, 'agents.open.list');
    return open().list(agent.id, params.waiting === true);
  });
  core.router.register('agents.open.add', params => open().add(namedMochi(core, params, 'agents.open.add').agent.id, params));
  core.router.register('agents.open.update', params => open().update(namedMochi(core, params, 'agents.open.update').agent.id, params));
  core.router.register('agents.open.close', params => open().close(namedMochi(core, params, 'agents.open.close').agent.id, params));
}
